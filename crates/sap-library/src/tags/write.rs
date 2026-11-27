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
//!
//! The tag is written where it was when it fits, with only its changed bytes, so editing a file
//! on a network mount doesn't send all of it there and back (DESIGN.md §4.11). One that doesn't
//! fit is written to a copy beside the file, built from the file's bytes around the tag, and the
//! copy is renamed over the file. The formats lofty rewrites whole (Ogg, WAV, AIFF, and an MP3
//! with an APE tag) are always written through a copy.

use std::error::Error as _;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};

use lofty::aac::AacFile;
use lofty::config::{ParseOptions, ParsingMode, WriteOptions};
use lofty::error::{FileEncodingError, FileParseError, WouldShiftError};
use lofty::file::{AudioFile, FileType};
use lofty::flac::FlacFile;
use lofty::id3::v2::Id3v2Version;
use lofty::iff::aiff::AiffFile;
use lofty::iff::wav::WavFile;
use lofty::mp4::Mp4File;
use lofty::mpeg::MpegFile;
use lofty::ogg::{OpusFile, VorbisFile};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, TagType};
use sap_core::model::{TagChange, TagEdit, TagField};

use self::native::{Key, NativeTag, Numbers, Pair};

mod native;

/// Why a file's tags couldn't be written. The file is as it was, unless writing its tag in place
/// failed partway.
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

/// Writes [`TagEdit`]s to audio files: in place when the tag fits, otherwise through a copy
/// beside the file renamed over it. Either way the audio isn't touched, so a track that's playing
/// keeps playing.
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
    /// place for a field. The file is left as it was (unless the write in place failed partway),
    /// and the copy is removed.
    pub fn write(&self, path: &Path, edits: &[TagEdit]) -> Result<(), TagWriteError> {
        if edits.is_empty() {
            return Ok(());
        }
        let io_error = io_error(path);
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(io_error)?;
        let length = file.metadata().map_err(io_error)?.len();
        let edited = edit_file(path, &mut file, edits)?;
        let options = edited.options.preferred_padding(padding(length));
        let copy = copy_path(path);
        let result = if edited.in_place {
            write_in_place(path, &mut file, &copy, &*edited.audio, options)
        } else {
            drop(file);
            write_copy(path, &copy, &*edited.audio, options)
        };
        if result.is_err() {
            let _ = fs::remove_file(&copy);
        }
        result
    }
}

/// The padding a tag gets when it's rewritten: 1 KiB plus 0.1% of the file, as Mutagen (Picard's
/// tagging library) does, so the next edits fit where it is without wasting much. A tag that fits
/// keeps the padding it has, however much that is.
fn padding(length: u64) -> u32 {
    u32::try_from(1024 + length / 1000).unwrap_or(u32::MAX)
}

/// Where the copy goes: beside the file, hidden (`.<name>.sap-tmp`), so the rename that replaces
/// the file stays on its filesystem.
fn copy_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    path.with_file_name(format!(".{name}.sap-tmp"))
}

/// Saves `audio` to `file` (`path`, open) without moving anything after its tags. A tag that
/// doesn't fit is spliced into a copy of the file, `copy`, which the save is finished on and which
/// replaces `path`.
fn write_in_place(
    path: &Path,
    file: &mut File,
    copy: &Path,
    audio: &dyn Save,
    options: WriteOptions,
) -> Result<(), TagWriteError> {
    let io_error = io_error(path);
    let encode_error = |source| TagWriteError::Encode {
        path: path.to_owned(),
        source,
    };
    file.rewind().map_err(io_error)?;
    let mut refusing = options;
    // Not synced: unlike a copy about to replace the file, nothing depends on it reaching the
    // disk first, and on a network mount the sync is another round trip.
    let error = match audio.save(file, refusing.shift_data(false)) {
        Ok(()) => return Ok(()),
        Err(error) => error,
    };
    let Some(shift) = would_shift(&error) else {
        return Err(encode_error(error));
    };
    let mut spliced = splice_copy(file, copy, shift).map_err(io_error)?;
    // The tags saved before the one that didn't fit are in the copy as they are in the file, and
    // the one that didn't is now spliced in: saving again writes only those after it. Any of
    // those that doesn't fit either is moved into place in the copy.
    spliced.rewind().map_err(io_error)?;
    audio.save(&mut spliced, options).map_err(encode_error)?;
    replace(path, copy, spliced)
}

/// The refused write in `error`, if that's why it failed.
fn would_shift(error: &FileEncodingError) -> Option<&WouldShiftError> {
    let mut source = error.source();
    while let Some(error) = source {
        if let Some(shift) = error.downcast_ref::<WouldShiftError>() {
            return Some(shift);
        }
        source = error.source();
    }
    None
}

/// `file` with `shift`'s splice made, written to `copy` with `file`'s permissions. The bytes
/// around the splice are copied as the kernel can (`copy_file_range`, on the server for a
/// filesystem that supports it), not read in and written out.
fn splice_copy(file: &mut File, copy: &Path, shift: &WouldShiftError) -> io::Result<File> {
    let range = shift.range();
    let mut spliced = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(copy)?;
    file.rewind()?;
    let before = io::copy(&mut (&*file).take(range.start), &mut spliced)?;
    if before != range.start {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    spliced.write_all(shift.replacement())?;
    file.seek(SeekFrom::Start(range.end))?;
    io::copy(file, &mut spliced)?;
    spliced.set_permissions(file.metadata()?.permissions())?;
    Ok(spliced)
}

/// Copies `path` (with its permissions) to `copy`, saves `audio` to the copy and renames it over
/// `path`: for the formats lofty rewrites whole.
fn write_copy(
    path: &Path,
    copy: &Path,
    audio: &dyn Save,
    options: WriteOptions,
) -> Result<(), TagWriteError> {
    let io_error = io_error(path);
    fs::copy(path, copy).map_err(io_error)?;
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(copy)
        .map_err(io_error)?;
    audio
        .save(&mut file, options)
        .map_err(|source| TagWriteError::Encode {
            path: path.to_owned(),
            source,
        })?;
    replace(path, copy, file)
}

/// Syncs `file`, open on `copy`, and renames it over `path`.
fn replace(path: &Path, copy: &Path, file: File) -> Result<(), TagWriteError> {
    let io_error = io_error(path);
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

/// A file read and edited, ready to save.
struct Edited {
    audio: Box<dyn Save>,
    /// How its tags are written.
    options: WriteOptions,
    /// Whether lofty writes its tags where they are (rather than rewriting the whole file).
    in_place: bool,
}

/// Reads `file` (`path`) as its own format and edits its main tag.
fn edit_file(path: &Path, file: &mut File, edits: &[TagEdit]) -> Result<Edited, TagWriteError> {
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
    // The main tag gets the edits, created if the file has none; the tags beside it get those of
    // their fields they already hold.
    macro_rules! others {
        ($audio:ident, $($other:ident),*) => {
            $(if let Some(tag) = $audio.$other() {
                edit(path, tag, edits, Tag::Other)?;
            })*
        };
    }
    // What the tags beside the main one hold of each pair, for the half of a pair the main tag
    // lacks: the reader falls back to them, so an edited total keeps the number they give.
    macro_rules! beside {
        ($audio:ident $(, $other:ident)*) => {{
            #[allow(unused_mut)]
            let mut beside = Beside::default();
            $(if let Some(tag) = $audio.$other() {
                beside.add(&*tag);
            })*
            beside
        }};
    }
    macro_rules! id3v2_file {
        ($kind:ty $(, $other:ident)*) => {{
            let mut audio = <$kind>::read_from(&mut reader, options).map_err(parse_error)?;
            let beside = beside!(audio $(, $other)*);
            let mut tag = audio.remove_id3v2().unwrap_or_default();
            let version = tag.original_version();
            if version == Id3v2Version::V2 {
                return Err(TagWriteError::Unsupported {
                    path: path.to_owned(),
                });
            }
            edit(path, &mut tag, edits, Tag::Main(beside))?;
            audio.set_id3v2(tag);
            others!(audio $(, $other)*);
            (Box::new(audio) as Box<dyn Save>, id3v2_options(version))
        }};
    }
    macro_rules! vorbis_file {
        ($kind:ty) => {{
            let mut audio = <$kind>::read_from(&mut reader, options).map_err(parse_error)?;
            edit(
                path,
                audio.vorbis_comments_mut(),
                edits,
                Tag::Main(Beside::default()),
            )?;
            (Box::new(audio) as Box<dyn Save>, WriteOptions::default())
        }};
    }
    let (audio, write_options): (Box<dyn Save>, WriteOptions) = match file_type {
        Some(FileType::Mpeg) => id3v2_file!(MpegFile, id3v1_mut, ape_mut),
        Some(FileType::Aac) => id3v2_file!(AacFile, id3v1_mut),
        Some(FileType::Wav) => id3v2_file!(WavFile, riff_info_mut),
        Some(FileType::Aiff) => id3v2_file!(AiffFile, text_chunks_mut),
        Some(FileType::Flac) => {
            let mut audio = FlacFile::read_from(&mut reader, options).map_err(parse_error)?;
            let beside = beside!(audio, id3v2_mut);
            let mut tag = audio.remove_vorbis_comments().unwrap_or_default();
            edit(path, &mut tag, edits, Tag::Main(beside))?;
            audio.set_vorbis_comments(tag);
            others!(audio, id3v2_mut);
            (Box::new(audio), WriteOptions::default())
        }
        Some(FileType::Opus) => vorbis_file!(OpusFile),
        Some(FileType::Vorbis) => vorbis_file!(VorbisFile),
        Some(FileType::Mp4) => {
            let mut audio = Mp4File::read_from(&mut reader, options).map_err(parse_error)?;
            let mut tag = audio.remove_ilst().unwrap_or_default();
            edit(path, &mut tag, edits, Tag::Main(Beside::default()))?;
            audio.set_ilst(tag);
            (Box::new(audio), WriteOptions::default())
        }
        _ => {
            return Err(TagWriteError::Unsupported {
                path: path.to_owned(),
            });
        }
    };
    // lofty writes an APE tag by rewriting the file.
    let in_place = match file_type {
        Some(FileType::Flac | FileType::Mp4 | FileType::Aac) => true,
        Some(FileType::Mpeg) => !audio.contains(TagType::Ape),
        _ => false,
    };
    Ok(Edited {
        audio,
        options: write_options,
        in_place,
    })
}

/// Saving any of the formats, behind one type.
trait Save {
    fn save(&self, file: &mut File, options: WriteOptions) -> Result<(), FileEncodingError>;

    /// Whether it has a tag of `tag_type`.
    fn contains(&self, tag_type: TagType) -> bool;
}

impl<T: AudioFile> Save for T {
    fn save(&self, file: &mut File, options: WriteOptions) -> Result<(), FileEncodingError> {
        self.save_to(file, options)
    }

    fn contains(&self, tag_type: TagType) -> bool {
        self.contains_tag_type(tag_type)
    }
}

/// An ID3v2 tag is written in the version it was read in: lofty would otherwise write 2.4, which
/// some players and car stereos don't read. A new tag is 2.4.
fn id3v2_options(version: Id3v2Version) -> WriteOptions {
    WriteOptions::new().use_id3v23(version == Id3v2Version::V3)
}

/// Which tag of a file is being edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tag {
    /// The main one: it gets every edit. With what the tags beside it hold of each pair.
    Main(Beside),
    /// One beside it (ID3v1, APE, RIFF INFO, AIFF text chunks, a FLAC file's ID3v2): it gets
    /// the edits of fields it already holds, so a player that reads only it sees them too.
    Other,
}

/// The numbers the tags beside the main one hold, each half from the first that has it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Beside {
    track: Numbers,
    disc: Numbers,
}

impl Beside {
    fn add(&mut self, tag: &dyn NativeTag) {
        for (pair, held) in [(Pair::Track, &mut self.track), (Pair::Disc, &mut self.disc)] {
            let (number, total) = tag.numbers(pair);
            held.0 = held.0.or(number);
            held.1 = held.1.or(total);
        }
    }

    /// The pair's numbers, which are then gone.
    fn take(&mut self, pair: Pair) -> Numbers {
        let held = match pair {
            Pair::Track => &mut self.track,
            Pair::Disc => &mut self.disc,
        };
        std::mem::take(held)
    }
}

/// Applies `edits` to `tag`.
fn edit<T: NativeTag>(
    path: &Path,
    tag: &mut T,
    edits: &[TagEdit],
    which: Tag,
) -> Result<(), TagWriteError> {
    apply(tag, edits, which).map_err(|error| match error {
        Refused::NoField(field) => TagWriteError::NoField {
            path: path.to_owned(),
            field,
        },
        Refused::NotANumber(field, value) => TagWriteError::NotANumber {
            path: path.to_owned(),
            field,
            value,
        },
    })
}

/// Why an edit couldn't be made.
enum Refused {
    NoField(TagField),
    NotANumber(TagField, String),
}

/// Applies `edits` to a file's tag. An Artist edit also changes a credited-artists tag
/// (`ARTISTS`) that held the same values as the old artist, unless the edits change it
/// themselves (DESIGN.md §4.11, *Credited artists*). A number or total is written with its
/// partner, as the format keeps them, and only when one of the two is edited. Another tag than
/// the main one only gets the edits of fields it holds.
fn apply<T: NativeTag>(tag: &mut T, edits: &[TagEdit], mut which: Tag) -> Result<(), Refused> {
    let main = matches!(which, Tag::Main(_));
    let credits = tag.values(ItemKey::TrackArtists.into());
    let in_step = !credits.is_empty()
        && credits == tag.values(ItemKey::TrackArtist.into())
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
        if edit.field == TagField::Year {
            set_year(tag, number(edit.field, &values, MAX_YEAR)?, which);
            continue;
        }
        if let Some((pair, is_total)) = numbers_of(edit.field) {
            let value = number(edit.field, &values, u32::MAX)?;
            let (mut number, mut total) = tag.numbers(pair);
            match &mut which {
                // Once, for the pair's first edit: then the main tag holds both halves.
                Tag::Main(beside) => {
                    let (held_number, held_total) = beside.take(pair);
                    number = number.or(held_number);
                    total = total.or(held_total);
                }
                Tag::Other if number.is_none() && total.is_none() => continue,
                Tag::Other => {}
            }
            if is_total {
                total = value;
            } else {
                number = value;
            }
            tag.set_numbers(pair, (number, total));
            continue;
        }
        let key = key(edit.field);
        if !main && tag.values(key).is_empty() {
            continue;
        }
        if !tag.replace(key, &values) && main {
            return Err(Refused::NoField(edit.field));
        }
        if edit.field == TagField::Artist && in_step {
            tag.replace(ItemKey::TrackArtists.into(), &values);
        }
    }
    Ok(())
}

/// The latest year a Year field takes.
const MAX_YEAR: u32 = 9999;

/// A number field's value: none, or a whole number from 1 to `max`.
fn number(field: TagField, values: &[String], max: u32) -> Result<Option<u32>, Refused> {
    let Some(value) = values.first() else {
        return Ok(None);
    };
    super::normalize::number_of(value)
        .filter(|&number| number <= max)
        .map(Some)
        .ok_or_else(|| Refused::NotANumber(field, value.clone()))
}

/// The dates the reader takes the year from, in its order (DESIGN.md §4.11, *Year*).
const DATES: [ItemKey; 4] = [
    ItemKey::OriginalReleaseDate,
    ItemKey::RecordingDate,
    ItemKey::Year,
    ItemKey::ReleaseDate,
];

/// Writes `year` to the date this tag's year is read from: the first of [`DATES`] whose first
/// value has a year, as the reader takes it. The tag's other dates may well be right (a reissue's
/// original release date beside its recording date), so they stay. A date already of that year
/// stays as it is (a full date keeps its month and day); otherwise its first value becomes just
/// the year. A main tag with no date gets the recording date. No year removes every date, or the
/// reader would take the year from the next one.
fn set_year<T: NativeTag>(tag: &mut T, year: Option<u32>, which: Tag) {
    let Some(year) = year else {
        for key in DATES {
            if !tag.values(key.into()).is_empty() {
                tag.replace(key.into(), &[]);
            }
        }
        return;
    };
    let read = DATES.into_iter().find_map(|key| {
        let values = tag.values(key.into());
        let first = values
            .iter()
            .position(|value| super::normalize::clean(value).is_some())?;
        let old = super::normalize::year_of(&values[first])?;
        Some((key, values, first, old))
    });
    match read {
        Some((_, _, _, old)) if u32::try_from(old).ok() == Some(year) => {}
        Some((key, mut values, first, _)) => {
            values[first] = year.to_string();
            tag.replace(key.into(), &values);
        }
        None if matches!(which, Tag::Main(_)) => {
            let year = [year.to_string()];
            let _ = tag.replace(ItemKey::RecordingDate.into(), &year)
                || tag.replace(ItemKey::Year.into(), &year);
        }
        None => {}
    }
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

/// The key for a field, the one [`super::TagReader`] reads it from.
const fn key(field: TagField) -> Key {
    let key = match field {
        TagField::Edition => return Key::Edition,
        TagField::Title => ItemKey::TrackTitle,
        TagField::Artist => ItemKey::TrackArtist,
        TagField::Artists => ItemKey::TrackArtists,
        TagField::AlbumArtist => ItemKey::AlbumArtist,
        TagField::Album => ItemKey::AlbumTitle,
        TagField::Genre => ItemKey::Genre,
        TagField::Year => ItemKey::RecordingDate,
        TagField::TrackNumber => ItemKey::TrackNumber,
        TagField::TrackTotal => ItemKey::TrackTotal,
        TagField::DiscNumber => ItemKey::DiscNumber,
        TagField::DiscTotal => ItemKey::DiscTotal,
    };
    Key::Item(key)
}

#[cfg(test)]
mod tests;
