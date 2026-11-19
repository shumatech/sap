// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Writing tag edits to a file (DESIGN.md §4.11).
//!
//! lofty reads the file as its own format, and each edit changes only the items of its field in
//! the file's own tag type ([`native`]): Vorbis comments by name, ID3v2 frames, MP4 atoms. Every
//! other item, the pictures and everything outside the tag are written back as lofty read them.
//! lofty's generic tag isn't used: going through it rewrites every field, turning `TRCK=01/12`
//! into `1/12` and dropping a Vorbis `ENCODER` comment.
//!
//! The file is read strictly: one lofty can only read by skipping what it doesn't understand is
//! refused, since writing it back would leave out what was skipped. And it's read as written:
//! lofty's implicit conversions (`TRACKNUMBER=3/12` split in two, ID3v2.3 frames upgraded to
//! 2.4's, MP4's numbered `gnre` genre made a `©gen`) are off, so they don't reach the file.
//! ID3v2.2 can't be written back as itself, so it's refused too.
//!
//! lofty's FLAC writer puts the comment block and the pictures after the file's other metadata
//! blocks, keeping theirs in order, and writes no comment block when no comments are left.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Seek as _};
use std::path::{Path, PathBuf};

use lofty::aac::AacFile;
use lofty::config::{ParseOptions, ParsingMode, WriteOptions};
use lofty::error::{FileEncodingError, FileParseError};
use lofty::file::{AudioFile, FileType};
use lofty::flac::FlacFile;
use lofty::id3::v2::Id3v2Version;
use lofty::iff::aiff::AiffFile;
use lofty::iff::wav::WavFile;
use lofty::mp4::Mp4File;
use lofty::mpeg::MpegFile;
use lofty::ogg::{OpusFile, VorbisFile};
use lofty::probe::Probe;
use lofty::tag::ItemKey;
use sap_core::model::{TagChange, TagEdit, TagField};

use self::native::{NativeTag, Pair};

mod native;

/// Why a file's tags couldn't be written. The file is as it was.
#[derive(Debug, thiserror::Error)]
pub enum TagWriteError {
    /// The file, or its copy beside it, couldn't be read or written.
    #[error("couldn't write {}", path.display())]
    Io {
        /// The file.
        path: PathBuf,
        /// The underlying error.
        source: io::Error,
    },
    /// sap doesn't write this format's tags (or an ID3v2.2 tag).
    #[error("sap can't write the tags of {}", path.display())]
    Unsupported {
        /// The file.
        path: PathBuf,
    },
    /// The file couldn't be parsed.
    #[error("couldn't parse {}", path.display())]
    Parse {
        /// The file.
        path: PathBuf,
        /// The underlying error.
        source: FileParseError,
    },
    /// The tags couldn't be encoded into the file.
    #[error("couldn't write the tags of {}", path.display())]
    Encode {
        /// The file.
        path: PathBuf,
        /// The underlying error.
        source: FileEncodingError,
    },
    /// A number field's value isn't a whole number from 1.
    #[error("{value:?} isn't a {field} for {}", path.display())]
    NotANumber {
        /// The file.
        path: PathBuf,
        /// The field.
        field: TagField,
        /// The value.
        value: String,
    },
    /// The file's tag format has no place for the field.
    #[error("{} has no place for the {field}", path.display())]
    NoField {
        /// The file.
        path: PathBuf,
        /// The field.
        field: TagField,
    },
}

/// Writes [`TagEdit`]s to audio files, through a copy beside the file renamed over it, so a
/// failure leaves the file as it was and a track that's playing keeps playing.
#[derive(Debug, Clone, Copy, Default)]
pub struct TagWriter;

impl TagWriter {
    /// A writer.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }

    /// Applies `edits` to `path`'s main tag (creating it if the file has none) and saves it.
    /// Nothing is written when there are no edits.
    ///
    /// # Errors
    ///
    /// The file can't be read, parsed or written, isn't a format sap writes, or its tag has no
    /// place for a field. The file is left as it was, and the copy is removed.
    pub fn write(&self, path: &Path, edits: &[TagEdit]) -> Result<(), TagWriteError> {
        if edits.is_empty() {
            return Ok(());
        }
        let copy = copy_path(path);
        let result = write_copy(path, &copy, edits);
        if result.is_err() {
            let _ = fs::remove_file(&copy);
        }
        result
    }
}

/// Where the copy goes: beside the file, hidden (`.<name>.sap-tmp`), so the rename that replaces
/// the file stays on its filesystem.
fn copy_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    path.with_file_name(format!(".{name}.sap-tmp"))
}

/// Copies `path` (with its permissions) to `copy`, writes the edits to the copy, syncs it and
/// renames it over `path`.
fn write_copy(path: &Path, copy: &Path, edits: &[TagEdit]) -> Result<(), TagWriteError> {
    let io_error = io_error(path);
    fs::copy(path, copy).map_err(io_error)?;
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(copy)
        .map_err(io_error)?;
    edit_file(path, &mut file, edits)?;
    file.sync_all().map_err(io_error)?;
    drop(file);
    fs::rename(copy, path).map_err(io_error)?;
    // The rename lasts once the directory is synced; a failure here loses nothing written.
    if let Some(directory) = path.parent()
        && let Ok(directory) = File::open(directory)
    {
        let _ = directory.sync_all();
    }
    Ok(())
}

/// An I/O error about `path`.
fn io_error(path: &Path) -> impl Fn(io::Error) -> TagWriteError + Copy + '_ {
    move |source| TagWriteError::Io {
        path: path.to_owned(),
        source,
    }
}

/// Reads `file` (a copy of `path`) as its own format, edits its main tag and saves it in place.
fn edit_file(path: &Path, file: &mut File, edits: &[TagEdit]) -> Result<(), TagWriteError> {
    let io_error = io_error(path);
    let parse_error = |source| TagWriteError::Parse {
        path: path.to_owned(),
        source,
    };
    let file_type = Probe::new(BufReader::new(&mut *file))
        .guess_file_type()
        .map_err(io_error)?
        .file_type();
    file.rewind().map_err(io_error)?;
    // Pictures are read: they're part of the tag that's written back.
    let options = ParseOptions::new()
        .parsing_mode(ParsingMode::Strict)
        .implicit_conversions(false);
    let mut reader = BufReader::new(&mut *file);
    macro_rules! id3v2_file {
        ($kind:ty) => {{
            let mut audio = <$kind>::read_from(&mut reader, options).map_err(parse_error)?;
            let tag = audio.remove_id3v2().unwrap_or_default();
            let version = tag.original_version();
            if version == Id3v2Version::V2 {
                return Err(TagWriteError::Unsupported {
                    path: path.to_owned(),
                });
            }
            audio.set_id3v2(edited(path, tag, edits)?);
            (Box::new(audio) as Box<dyn Save>, id3v2_options(version))
        }};
    }
    let (audio, write_options): (Box<dyn Save>, WriteOptions) = match file_type {
        Some(FileType::Mpeg) => id3v2_file!(MpegFile),
        Some(FileType::Aac) => id3v2_file!(AacFile),
        Some(FileType::Wav) => id3v2_file!(WavFile),
        Some(FileType::Aiff) => id3v2_file!(AiffFile),
        Some(FileType::Flac) => {
            let mut audio = FlacFile::read_from(&mut reader, options).map_err(parse_error)?;
            let tag = audio.remove_vorbis_comments().unwrap_or_default();
            audio.set_vorbis_comments(edited(path, tag, edits)?);
            (Box::new(audio), WriteOptions::default())
        }
        Some(FileType::Opus) => {
            let mut audio = OpusFile::read_from(&mut reader, options).map_err(parse_error)?;
            let tag = audio.remove_vorbis_comments();
            audio.set_vorbis_comments(edited(path, tag, edits)?);
            (Box::new(audio), WriteOptions::default())
        }
        Some(FileType::Vorbis) => {
            let mut audio = VorbisFile::read_from(&mut reader, options).map_err(parse_error)?;
            let tag = audio.remove_vorbis_comments();
            audio.set_vorbis_comments(edited(path, tag, edits)?);
            (Box::new(audio), WriteOptions::default())
        }
        Some(FileType::Mp4) => {
            let mut audio = Mp4File::read_from(&mut reader, options).map_err(parse_error)?;
            let tag = audio.remove_ilst().unwrap_or_default();
            audio.set_ilst(edited(path, tag, edits)?);
            (Box::new(audio), WriteOptions::default())
        }
        _ => {
            return Err(TagWriteError::Unsupported {
                path: path.to_owned(),
            });
        }
    };
    drop(reader);
    file.rewind().map_err(io_error)?;
    audio
        .save(file, write_options)
        .map_err(|source| TagWriteError::Encode {
            path: path.to_owned(),
            source,
        })
}

/// Saving any of the formats, behind one type.
trait Save {
    fn save(&self, file: &mut File, options: WriteOptions) -> Result<(), FileEncodingError>;
}

impl<T: AudioFile> Save for T {
    fn save(&self, file: &mut File, options: WriteOptions) -> Result<(), FileEncodingError> {
        self.save_to(file, options)
    }
}

/// An ID3v2 tag is written in the version it was read in: lofty would otherwise write 2.4, which
/// some players and car stereos don't read. A new tag is 2.4.
fn id3v2_options(version: Id3v2Version) -> WriteOptions {
    WriteOptions::new().use_id3v23(version == Id3v2Version::V3)
}

/// `tag` with `edits` applied.
fn edited<T: NativeTag>(path: &Path, mut tag: T, edits: &[TagEdit]) -> Result<T, TagWriteError> {
    apply(&mut tag, edits).map_err(|error| match error {
        Refused::NoField(field) => TagWriteError::NoField {
            path: path.to_owned(),
            field,
        },
        Refused::NotANumber(field, value) => TagWriteError::NotANumber {
            path: path.to_owned(),
            field,
            value,
        },
    })?;
    Ok(tag)
}

/// Why an edit couldn't be made.
enum Refused {
    NoField(TagField),
    NotANumber(TagField, String),
}

/// Applies `edits` to a file's tag. An Artist edit also changes a credited-artists tag
/// (`ARTISTS`) that held the same values as the old artist, unless the edits change it
/// themselves (DESIGN.md §4.11, *Credited artists*). A number or total is written with its
/// partner, as the format keeps them, and only when one of the two is edited.
fn apply<T: NativeTag>(tag: &mut T, edits: &[TagEdit]) -> Result<(), Refused> {
    let credits = tag.values(ItemKey::TrackArtists);
    let in_step = !credits.is_empty()
        && credits == tag.values(ItemKey::TrackArtist)
        && !edits.iter().any(|edit| edit.field == TagField::Artists);
    for edit in edits {
        let values: Vec<String> = match &edit.change {
            TagChange::Set(values) => values
                .iter()
                .filter(|value| !value.is_empty())
                .cloned()
                .collect(),
            TagChange::Remove => Vec::new(),
        };
        if let Some((pair, is_total)) = numbers_of(edit.field) {
            let value = match values.first() {
                None => None,
                Some(value) => Some(
                    super::normalize::number_of(value)
                        .ok_or_else(|| Refused::NotANumber(edit.field, value.clone()))?,
                ),
            };
            let (mut number, mut total) = tag.numbers(pair);
            if is_total {
                total = value;
            } else {
                number = value;
            }
            tag.set_numbers(pair, (number, total));
            continue;
        }
        if !tag.replace(key(edit.field), &values) {
            return Err(Refused::NoField(edit.field));
        }
        if edit.field == TagField::Artist && in_step {
            tag.replace(ItemKey::TrackArtists, &values);
        }
    }
    Ok(())
}

/// The pair a number field is in, and whether it's the total.
const fn numbers_of(field: TagField) -> Option<(Pair, bool)> {
    match field {
        TagField::TrackNumber => Some((Pair::Track, false)),
        TagField::TrackTotal => Some((Pair::Track, true)),
        TagField::DiscNumber => Some((Pair::Disc, false)),
        TagField::DiscTotal => Some((Pair::Disc, true)),
        _ => None,
    }
}

/// The lofty key for a field, the one [`super::TagReader`] reads it from.
const fn key(field: TagField) -> ItemKey {
    match field {
        TagField::Title => ItemKey::TrackTitle,
        TagField::Artist => ItemKey::TrackArtist,
        TagField::Artists => ItemKey::TrackArtists,
        TagField::AlbumArtist => ItemKey::AlbumArtist,
        TagField::Album => ItemKey::AlbumTitle,
        TagField::Genre => ItemKey::Genre,
        TagField::TrackNumber => ItemKey::TrackNumber,
        TagField::TrackTotal => ItemKey::TrackTotal,
        TagField::DiscNumber => ItemKey::DiscNumber,
        TagField::DiscTotal => ItemKey::DiscTotal,
    }
}

#[cfg(test)]
mod tests;
