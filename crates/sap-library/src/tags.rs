// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Reading a file's tags and audio properties into a [`Track`], with lofty.

mod mpeg;
mod normalize;
mod other;
mod write;

use std::fs::File;
use std::io::{self, BufReader, Seek as _};
use std::path::{Path, PathBuf};
use std::ptr;

use lofty::aac::AacFile;
use lofty::ape::ApeFile;
use lofty::config::ParseOptions;
use lofty::error::FileParseError;
use lofty::file::{AudioFile as _, FileType, TaggedFile, TaggedFileExt as _};
use lofty::flac::FlacFile;
use lofty::id3::v2::Id3v2Version;
use lofty::iff::aiff::AiffFile;
use lofty::iff::wav::WavFile;
use lofty::mp4::{AudioObjectType, Mp4Codec, Mp4File};
use lofty::mpeg::{ChannelMode, Layer, MpegFile};
use lofty::musepack::MpcFile;
use lofty::ogg::{OpusFile, SpeexFile, VorbisFile};
use lofty::picture::{Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, Tag, TagType};
use lofty::wavpack::WavPackFile;
use sap_core::model::{
    AacProfile, AudioProperties, BitrateMode, Channels, Codec, Container, FileInfo, InfoField,
    Locator, MusicBrainzIds, PictureInfo, PictureKind, ReplayGain, TagFormat, Track,
};
use sap_core::ports::{InspectError, Inspector};

use normalize::{clean, joined};
use other::OwnTags;
pub use write::{TagWriteError, TagWriter};

/// The read buffer. lofty seeks between many small atoms and frames, and each seek refills the
/// buffer, so a small one reads far less from a network mount: over sshfs, 1 KB transfers about
/// 21 KB per `.m4a` against 44 KB with the usual 8 KB, and scans twice as fast. Local scans are
/// the same speed either way.
const READ_BUFFER: usize = 1024;

/// Why a file's tags couldn't be read.
#[derive(Debug, thiserror::Error)]
pub enum TagError {
    /// The file couldn't be opened or read.
    #[error("couldn't read {}", path.display())]
    Io {
        /// The file.
        path: PathBuf,
        /// The underlying error.
        source: io::Error,
    },
    /// The file isn't in an audio format lofty recognizes.
    #[error("{} isn't a supported audio file", path.display())]
    Unsupported {
        /// The file.
        path: PathBuf,
    },
    /// The file looks like audio but couldn't be parsed.
    #[error("couldn't parse {}", path.display())]
    Parse {
        /// The file.
        path: PathBuf,
        /// The underlying error.
        source: FileParseError,
    },
}

/// Reads a file's tags and audio properties into a [`Track`]: for scanning, and for files outside
/// the library such as CLI paths and playlist entries.
///
/// The format comes from the file's contents, not its extension. Tags are normalized: `3/12`
/// track and disc numbers are split, years are taken from full dates, several values of one tag
/// are joined with `; ` (artists also stay separate in [`Track::artists`]), and empty values are
/// dropped. Cover art isn't read: the art resolver reads it when it's needed.
#[derive(Debug, Clone, Copy)]
pub struct TagReader {
    options: ParseOptions,
}

impl Default for TagReader {
    fn default() -> Self {
        Self::new()
    }
}

impl TagReader {
    /// A reader that skips cover art.
    #[must_use]
    pub fn new() -> Self {
        Self {
            options: ParseOptions::new().read_cover_art(false),
        }
    }

    /// Reads `path`. The track has no id: it isn't in the library yet.
    ///
    /// # Errors
    ///
    /// The file can't be read, isn't a supported audio format, or can't be parsed.
    pub fn read(&self, path: &Path) -> Result<Track, TagError> {
        let parsed = parse(path, self.options)?;
        Ok(track(path, &parsed.file, parsed.format, &parsed.own))
    }

    /// Everything `path` holds, for File info (DESIGN.md §3.6c): what [`TagReader::read`] gives,
    /// the container, every tag in the file, the fields the library doesn't keep, the embedded
    /// pictures, described without decoding them, and every other item in the tags.
    ///
    /// # Errors
    ///
    /// The file can't be read, isn't a supported audio format, or can't be parsed.
    pub fn inspect(&self, path: &Path) -> Result<FileInfo, TagError> {
        let metadata = std::fs::metadata(path).map_err(|source| TagError::Io {
            path: path.to_owned(),
            source,
        })?;
        let mut options = self.options;
        let Parsed {
            file,
            format,
            container,
            brand,
            own,
        } = parse(path, options.read_cover_art(true))?;
        let tags = Tags::of(&file);
        let order = tags.types();
        let tag_formats = order
            .iter()
            .filter_map(|&tag_type| tag_format(tag_type, own.id3v2_version()))
            .collect();
        let fields = info_fields(&tags, own.vendor());
        Ok(FileInfo {
            track: track(path, &file, format, &own),
            container,
            brand,
            size: metadata.len(),
            modified: metadata.modified().ok(),
            tag_formats,
            fields,
            pictures: pictures(&file),
            other: own.items(&order, is_shown),
        })
    }
}

impl Inspector for TagReader {
    fn inspect(&self, locator: &Locator) -> Result<FileInfo, InspectError> {
        let Some(path) = locator.as_path() else {
            return Err(InspectError(format!("{locator} isn't a file")));
        };
        Self::inspect(self, path).map_err(|error| InspectError(crate::scanner::chain(&error)))
    }
}

/// A parsed file: lofty's tags and properties, and what the format adds to them.
struct Parsed {
    file: TaggedFile,
    format: Format,
    container: Container,
    /// An MP4's major brand.
    brand: Option<String>,
    /// The format's own tags, for what lofty's generic tags drop.
    own: OwnTags,
}

/// Parses `path` with `options`. The format comes from the contents, not the extension.
fn parse(path: &Path, options: ParseOptions) -> Result<Parsed, TagError> {
    let io_error = |source| TagError::Io {
        path: path.to_owned(),
        source,
    };
    let file = File::open(path).map_err(io_error)?;
    advise_random(&file);
    let probe = Probe::new(BufReader::with_capacity(READ_BUFFER, file))
        .options(options)
        .guess_file_type()
        .map_err(io_error)?;
    let Some(file_type) = probe.file_type() else {
        return Err(TagError::Unsupported {
            path: path.to_owned(),
        });
    };
    read_as(path, file_type, probe.into_inner(), options)
}

/// Reads a file of `file_type` from `reader` through its concrete lofty type, for what that
/// type tells: the format's details and its own tags.
fn read_as(
    path: &Path,
    file_type: FileType,
    mut reader: BufReader<File>,
    options: ParseOptions,
) -> Result<Parsed, TagError> {
    let io_error = |source| TagError::Io {
        path: path.to_owned(),
        source,
    };
    let parse_error = |source| TagError::Parse {
        path: path.to_owned(),
        source,
    };
    let parsed = |file: TaggedFile, format: Format, own: OwnTags| Parsed {
        file,
        format,
        container: container(file_type),
        brand: None,
        own,
    };
    // A file type whose format details lofty's common properties give.
    macro_rules! concrete {
        ($type:ty, |$file:ident| $own:expr) => {{
            let $file = <$type>::read_from(&mut reader, options).map_err(parse_error)?;
            let own = $own;
            parsed($file.into(), Format::other(file_type), own)
        }};
    }
    Ok(match file_type {
        FileType::Mpeg => {
            let bitrate = mpeg::bitrate(&mut reader).map_err(io_error)?;
            reader.rewind().map_err(io_error)?;
            let file = MpegFile::read_from(&mut reader, options).map_err(parse_error)?;
            let format = Format::mpeg(*file.properties().layer(), bitrate)
                .with_channels(*file.properties().channel_mode());
            let own = OwnTags {
                id3v2: file.id3v2().cloned(),
                ape: file.ape().cloned(),
                ..OwnTags::default()
            };
            parsed(file.into(), format, own)
        }
        FileType::Mp4 => {
            let file = Mp4File::read_from(&mut reader, options).map_err(parse_error)?;
            let properties = file.properties();
            let format = Format::mp4(properties.codec(), properties.audio_object_type());
            let brand = Some(file.ftyp().to_owned());
            let own = OwnTags {
                ilst: file.ilst().cloned(),
                ..OwnTags::default()
            };
            Parsed {
                brand,
                ..parsed(file.into(), format, own)
            }
        }
        FileType::Aac => {
            let file = AacFile::read_from(&mut reader, options).map_err(parse_error)?;
            let profile = aac_profile(Some(file.properties().audio_object_type()));
            let own = OwnTags {
                id3v2: file.id3v2().cloned(),
                ..OwnTags::default()
            };
            parsed(file.into(), Format::new(Codec::Aac(profile)), own)
        }
        FileType::Flac => concrete!(FlacFile, |file| OwnTags {
            id3v2: file.id3v2().cloned(),
            vorbis: file.vorbis_comments().cloned(),
            ..OwnTags::default()
        }),
        FileType::Opus => concrete!(OpusFile, |file| OwnTags::vorbis(file.vorbis_comments())),
        FileType::Vorbis => concrete!(VorbisFile, |file| OwnTags::vorbis(file.vorbis_comments())),
        FileType::Speex => concrete!(SpeexFile, |file| OwnTags::vorbis(file.vorbis_comments())),
        FileType::Wav => concrete!(WavFile, |file| OwnTags {
            id3v2: file.id3v2().cloned(),
            riff: file.riff_info().cloned(),
            ..OwnTags::default()
        }),
        FileType::Aiff => concrete!(AiffFile, |file| OwnTags {
            id3v2: file.id3v2().cloned(),
            ..OwnTags::default()
        }),
        FileType::Ape => concrete!(ApeFile, |file| OwnTags {
            id3v2: file.id3v2().cloned(),
            ape: file.ape().cloned(),
            ..OwnTags::default()
        }),
        FileType::WavPack => concrete!(WavPackFile, |file| OwnTags {
            ape: file.ape().cloned(),
            ..OwnTags::default()
        }),
        FileType::Mpc => concrete!(MpcFile, |file| OwnTags {
            id3v2: file.id3v2().cloned(),
            ape: file.ape().cloned(),
            ..OwnTags::default()
        }),
        other => {
            let file = Probe::with_file_type(reader, other)
                .options(options)
                .read()
                .map_err(parse_error)?;
            parsed(file, Format::other(other), OwnTags::default())
        }
    })
}

/// The container a file type is in.
fn container(file_type: FileType) -> Container {
    match file_type {
        FileType::Flac => Container::Flac,
        FileType::Mpeg => Container::MpegAudio,
        FileType::Mp4 => Container::Mpeg4,
        FileType::Aac => Container::Adts,
        FileType::Opus | FileType::Vorbis | FileType::Speex => Container::Ogg,
        FileType::Wav => Container::Wave,
        FileType::Aiff => Container::Aiff,
        FileType::Ape => Container::MonkeysAudio,
        FileType::WavPack => Container::WavPack,
        FileType::Mpc => Container::Musepack,
        other => Container::Other(format!("{other:?}")),
    }
}

/// The tag format for a tag of `tag_type`, with the file's ID3v2 version for an ID3v2 tag.
fn tag_format(tag_type: TagType, id3v2: Option<Id3v2Version>) -> Option<TagFormat> {
    Some(match tag_type {
        TagType::Id3v1 => TagFormat::Id3v1,
        TagType::Id3v2 => TagFormat::Id3v2(id3v2.map(|version| match version {
            Id3v2Version::V2 => 2,
            Id3v2Version::V3 => 3,
            Id3v2Version::V4 => 4,
        })),
        TagType::VorbisComments => TagFormat::VorbisComments,
        TagType::Ape => TagFormat::Ape,
        TagType::Mp4Ilst => TagFormat::Mp4,
        TagType::RiffInfo => TagFormat::RiffInfo,
        TagType::AiffText => TagFormat::AiffText,
        _ => return None,
    })
}

/// The keys an [`InfoField`] is read from, the first a tag has winning.
const fn info_keys(field: InfoField) -> &'static [ItemKey] {
    match field {
        InfoField::Encoder => &[ItemKey::EncoderSoftware, ItemKey::EncoderSettings],
        InfoField::Date => &[ItemKey::RecordingDate, ItemKey::Year],
        InfoField::OriginalDate => &[ItemKey::OriginalReleaseDate],
        InfoField::ReleaseDate => &[ItemKey::ReleaseDate],
        InfoField::Composer => &[ItemKey::Composer],
        InfoField::Comment => &[ItemKey::Comment],
        InfoField::Publisher => &[ItemKey::Label, ItemKey::Publisher],
        InfoField::Copyright => &[ItemKey::CopyrightMessage],
        InfoField::Isrc => &[ItemKey::Isrc],
        InfoField::Lyrics => &[ItemKey::UnsyncLyrics, ItemKey::Lyrics],
        InfoField::MusicBrainzArtist => &[ItemKey::MusicBrainzArtistId],
        InfoField::MusicBrainzAlbumArtist => &[ItemKey::MusicBrainzReleaseArtistId],
    }
}

/// The keys the [`Track`] is read from.
const TRACK_KEYS: [ItemKey; 28] = [
    ItemKey::TrackTitle,
    ItemKey::TrackArtist,
    ItemKey::TrackArtists,
    ItemKey::AlbumArtist,
    ItemKey::AlbumTitle,
    ItemKey::Genre,
    ItemKey::OriginalReleaseDate,
    ItemKey::RecordingDate,
    ItemKey::Year,
    ItemKey::ReleaseDate,
    ItemKey::TrackNumber,
    ItemKey::TrackTotal,
    ItemKey::DiscNumber,
    ItemKey::DiscTotal,
    ItemKey::FlagCompilation,
    ItemKey::TrackArtistSortOrder,
    ItemKey::AlbumArtistSortOrder,
    ItemKey::AlbumTitleSortOrder,
    ItemKey::TrackTitleSortOrder,
    ItemKey::ReplayGainTrackGain,
    ItemKey::ReplayGainAlbumGain,
    ItemKey::ReplayGainTrackPeak,
    ItemKey::ReplayGainAlbumPeak,
    ItemKey::R128TrackGain,
    ItemKey::R128AlbumGain,
    ItemKey::MusicBrainzRecordingId,
    ItemKey::MusicBrainzReleaseId,
    ItemKey::MusicBrainzReleaseGroupId,
];

/// Whether File info shows `key` in a row of its own: a track field or an [`InfoField`].
fn is_shown(key: ItemKey) -> bool {
    TRACK_KEYS.contains(&key)
        || InfoField::ALL
            .into_iter()
            .any(|field| info_keys(field).contains(&key))
}

/// The fields File info shows beyond the track's, each from the first tag that has it. A file
/// with no encoder named has its Vorbis comments' vendor instead, as `mediainfo` shows it.
fn info_fields(tags: &Tags<'_>, vendor: Option<&str>) -> Vec<(InfoField, Vec<String>)> {
    InfoField::ALL
        .into_iter()
        .filter_map(|field| {
            let mut values = if field == InfoField::Comment {
                // A comment with a description (ID3v2's `iTunNORM`) is shown among the others.
                tags.undescribed(ItemKey::Comment)
            } else {
                info_keys(field)
                    .iter()
                    .map(|&key| tags.values(key))
                    .find(|values| !values.is_empty())
                    .unwrap_or_default()
            };
            if field == InfoField::Encoder && values.is_empty() {
                values.extend(vendor.map(str::to_owned));
            }
            (!values.is_empty()).then_some((field, values))
        })
        .collect()
}

/// The file's embedded pictures, the one shown as its cover first, as
/// [`TagReader::read_cover`] chooses it.
fn pictures(file: &TaggedFile) -> Vec<PictureInfo> {
    let mut pictures: Vec<&Picture> = file.tags().iter().flat_map(Tag::pictures).collect();
    if let Some(front) = pictures
        .iter()
        .position(|picture| picture.pic_type() == PictureType::CoverFront)
    {
        let cover = pictures.remove(front);
        pictures.insert(0, cover);
    }
    pictures.into_iter().map(picture_info).collect()
}

/// A picture described from its header: its format and size, nothing decoded.
fn picture_info(picture: &Picture) -> PictureInfo {
    let data = picture.data();
    let format = image::guess_format(data)
        .ok()
        .map(image_format_name)
        .or_else(|| picture.mime_type().map(|mime| mime.as_str().to_owned()));
    let dimensions = image::ImageReader::new(io::Cursor::new(data))
        .with_guessed_format()
        .ok()
        .and_then(|reader| reader.into_dimensions().ok());
    PictureInfo {
        kind: PictureKind::from_id3(picture.pic_type().as_u8()),
        format,
        dimensions,
        bytes: data.len(),
    }
}

/// An image format as `mediainfo` names it.
fn image_format_name(format: image::ImageFormat) -> String {
    match format {
        image::ImageFormat::Jpeg => "JPEG".to_owned(),
        image::ImageFormat::Png => "PNG".to_owned(),
        image::ImageFormat::Gif => "GIF".to_owned(),
        image::ImageFormat::WebP => "WebP".to_owned(),
        image::ImageFormat::Bmp => "BMP".to_owned(),
        image::ImageFormat::Tiff => "TIFF".to_owned(),
        other => format!("{other:?}"),
    }
}

/// Tells the kernel not to read ahead. lofty seeks over most of a file (the audio, and cover art
/// with the patched lofty), and read-ahead would fetch those parts anyway, which costs on a network
/// mount: about 60 KB per `.m4a` over sshfs. Advice only, so a failure changes nothing.
#[cfg(target_os = "linux")]
fn advise_random(file: &File) {
    let _ = rustix::fs::fadvise(file, 0, None, rustix::fs::Advice::Random);
}

/// Read-ahead advice is Linux-only.
#[cfg(not(target_os = "linux"))]
fn advise_random(_: &File) {}

impl TagReader {
    /// The file's embedded cover: the front cover if it's marked, otherwise the first picture.
    /// `None` when it has no pictures. Reads the pictures, unlike [`TagReader::read`].
    ///
    /// # Errors
    ///
    /// The file can't be read, isn't a supported audio format, or can't be parsed.
    pub fn read_cover(&self, path: &Path) -> Result<Option<Vec<u8>>, TagError> {
        let file = File::open(path).map_err(|source| TagError::Io {
            path: path.to_owned(),
            source,
        })?;
        let options = ParseOptions::new().read_properties(false);
        let probe = Probe::new(BufReader::with_capacity(READ_BUFFER, file))
            .options(options)
            .guess_file_type()
            .map_err(|source| TagError::Io {
                path: path.to_owned(),
                source,
            })?;
        if probe.file_type().is_none() {
            return Err(TagError::Unsupported {
                path: path.to_owned(),
            });
        }
        let file = probe.read().map_err(|source| TagError::Parse {
            path: path.to_owned(),
            source,
        })?;
        let pictures = || file.tags().iter().flat_map(Tag::pictures);
        let cover = pictures()
            .find(|picture| picture.pic_type() == PictureType::CoverFront)
            .or_else(|| pictures().next());
        Ok(cover.map(|picture| picture.data().to_vec()))
    }
}

/// What the format-specific properties add to lofty's common ones.
struct Format {
    codec: Codec,
    bitrate_mode: BitrateMode,
    /// A bitrate known exactly, which wins over lofty's average.
    kbps: Option<u32>,
    channels: Option<Channels>,
}

impl Format {
    fn new(codec: Codec) -> Self {
        Self {
            codec,
            bitrate_mode: BitrateMode::Unknown,
            kbps: None,
            channels: None,
        }
    }

    fn mpeg(layer: Layer, bitrate: mpeg::Bitrate) -> Self {
        let codec = match layer {
            Layer::Layer3 => Codec::Mp3,
            Layer::Layer2 => Codec::Other("MP2".to_owned()),
            Layer::Layer1 => Codec::Other("MP1".to_owned()),
        };
        Self {
            bitrate_mode: bitrate.mode,
            kbps: bitrate.constant_kbps,
            ..Self::new(codec)
        }
    }

    fn with_channels(self, mode: ChannelMode) -> Self {
        let channels = match mode {
            ChannelMode::Stereo => Channels::Stereo,
            ChannelMode::JointStereo => Channels::JointStereo,
            ChannelMode::DualChannel => Channels::DualChannel,
            ChannelMode::SingleChannel => Channels::Mono,
        };
        Self {
            channels: Some(channels),
            ..self
        }
    }

    fn mp4(codec: Option<Mp4Codec>, object_type: Option<AudioObjectType>) -> Self {
        Self::new(match codec {
            Some(Mp4Codec::AAC) => Codec::Aac(aac_profile(object_type)),
            Some(Mp4Codec::ALAC) => Codec::Alac,
            Some(Mp4Codec::MP3) => Codec::Mp3,
            Some(Mp4Codec::FLAC) => Codec::Flac,
            _ => Codec::Other("MP4".to_owned()),
        })
    }

    fn other(file_type: FileType) -> Self {
        let codec = match file_type {
            FileType::Flac => Codec::Flac,
            FileType::Opus => Codec::Opus,
            FileType::Vorbis => Codec::Vorbis,
            FileType::Wav => Codec::Wav,
            FileType::Aiff => Codec::Aiff,
            FileType::Ape => Codec::Other("APE".to_owned()),
            FileType::Mpc => Codec::Other("Musepack".to_owned()),
            FileType::Speex => Codec::Other("Speex".to_owned()),
            FileType::WavPack => Codec::Other("WavPack".to_owned()),
            other => Codec::Other(format!("{other:?}")),
        };
        // Vorbis is variable bitrate in practice; its bitrate is the nominal one.
        let bitrate_mode = if codec == Codec::Vorbis {
            BitrateMode::Variable
        } else {
            BitrateMode::Unknown
        };
        Self {
            bitrate_mode,
            ..Self::new(codec)
        }
    }
}

/// The AAC profile for an MPEG-4 audio object type. HE-AAC signaled implicitly reads as LC.
fn aac_profile(object_type: Option<AudioObjectType>) -> AacProfile {
    match object_type {
        Some(AudioObjectType::AacLowComplexity) => AacProfile::Lc,
        Some(AudioObjectType::SpectralBandReplication) => AacProfile::He,
        Some(AudioObjectType::ParametricStereo) => AacProfile::HeV2,
        _ => AacProfile::Unknown,
    }
}

/// The track for a parsed file, with `own`, its format's own tags.
fn track(path: &Path, file: &TaggedFile, format: Format, own: &OwnTags) -> Track {
    let properties = file.properties();
    let audio = AudioProperties {
        bitrate_kbps: format
            .kbps
            .or(properties.audio_bitrate())
            .or(properties.overall_bitrate())
            .filter(|&kbps| kbps > 0),
        bitrate_mode: format.bitrate_mode,
        sample_rate: properties.sample_rate().filter(|&rate| rate > 0),
        // Only lossless codecs have a meaningful bit depth.
        bit_depth: properties
            .bit_depth()
            .filter(|&bits| bits > 0 && format.codec.is_lossless()),
        channels: format
            .channels
            .or_else(|| properties.channels().map(Channels::from_count)),
        codec: format.codec,
    };
    let mut track = Track::untagged(Locator::File(path.to_owned()), audio);
    let duration = properties.duration();
    track.duration = (!duration.is_zero()).then_some(duration);

    let tags = Tags::of(file);
    let artist = tags.values(ItemKey::TrackArtist);
    let credited = tags.values(ItemKey::TrackArtists);
    track.title = tags.text(ItemKey::TrackTitle);
    track.artist = joined(&artist).or_else(|| joined(&credited));
    track.artists = if credited.is_empty() {
        artist
    } else {
        credited
    };
    track.album_artist = tags.text(ItemKey::AlbumArtist);
    track.album = tags.text(ItemKey::AlbumTitle);
    track.edition = own.edition(&tags.types());
    track.genres = tags.genres();
    track.year = [
        ItemKey::OriginalReleaseDate,
        ItemKey::RecordingDate,
        ItemKey::Year,
        ItemKey::ReleaseDate,
    ]
    .into_iter()
    .find_map(|key| tags.first(key).as_deref().and_then(normalize::year_of));
    (track.track_no, track.track_total) = tags.pair(ItemKey::TrackNumber, ItemKey::TrackTotal);
    (track.disc_no, track.disc_total) = tags.pair(ItemKey::DiscNumber, ItemKey::DiscTotal);
    track.compilation = tags
        .first(ItemKey::FlagCompilation)
        .is_some_and(|value| normalize::flag(&value));
    track.sort_artist = tags.text(ItemKey::TrackArtistSortOrder);
    track.sort_album_artist = tags.text(ItemKey::AlbumArtistSortOrder);
    track.sort_album = tags.text(ItemKey::AlbumTitleSortOrder);
    track.sort_title = tags.text(ItemKey::TrackTitleSortOrder);
    track.replay_gain = ReplayGain {
        track: tags.gain(ItemKey::ReplayGainTrackGain, ItemKey::R128TrackGain),
        album: tags.gain(ItemKey::ReplayGainAlbumGain, ItemKey::R128AlbumGain),
        track_peak: tags.peak(ItemKey::ReplayGainTrackPeak),
        album_peak: tags.peak(ItemKey::ReplayGainAlbumPeak),
    };
    track.musicbrainz = MusicBrainzIds {
        recording: tags.first(ItemKey::MusicBrainzRecordingId),
        release: tags.first(ItemKey::MusicBrainzReleaseId),
        release_group: tags.first(ItemKey::MusicBrainzReleaseGroupId),
    };
    track
}

/// A file's tags, the primary one first. Each field comes from the first tag that has it, so an
/// ID3v1 tag only fills in what the ID3v2 tag lacks.
struct Tags<'a>(Vec<&'a Tag>);

impl<'a> Tags<'a> {
    fn of(file: &'a TaggedFile) -> Self {
        let primary = file.primary_tag();
        let others = file
            .tags()
            .iter()
            .filter(|tag| !primary.is_some_and(|primary| ptr::eq(*tag, primary)));
        Self(primary.into_iter().chain(others).collect())
    }

    /// The tags' types, in the order fields are read.
    fn types(&self) -> Vec<TagType> {
        self.0.iter().map(|tag| tag.tag_type()).collect()
    }

    /// Every non-empty value of `key`, from the first tag that has one.
    fn values(&self, key: ItemKey) -> Vec<String> {
        self.0
            .iter()
            .map(|tag| tag.get_strings(key).filter_map(clean).collect::<Vec<_>>())
            .find(|values| !values.is_empty())
            .unwrap_or_default()
    }

    /// Every non-empty value of `key` without a description, from the first tag that has one.
    fn undescribed(&self, key: ItemKey) -> Vec<String> {
        self.0
            .iter()
            .map(|tag| {
                tag.items()
                    .filter(|item| item.key() == key && item.description().is_empty())
                    .filter_map(|item| item.value().text().and_then(clean))
                    .collect::<Vec<_>>()
            })
            .find(|values| !values.is_empty())
            .unwrap_or_default()
    }

    /// The genres, from the first tag that has any (DESIGN.md §3.6, *Genres*). How they're split
    /// depends on that tag's type.
    fn genres(&self) -> Vec<String> {
        self.0
            .iter()
            .find_map(|tag| {
                let values: Vec<String> =
                    tag.get_strings(ItemKey::Genre).filter_map(clean).collect();
                (!values.is_empty())
                    .then(|| normalize::genres(&values, tag.tag_type() == TagType::Id3v2))
            })
            .unwrap_or_default()
    }

    /// The first value of `key`.
    fn first(&self, key: ItemKey) -> Option<String> {
        self.values(key).into_iter().next()
    }

    /// Every value of `key`, joined.
    fn text(&self, key: ItemKey) -> Option<String> {
        joined(&self.values(key))
    }

    /// A number and its total, from `3/12` or from separate tags. A separate total wins.
    fn pair(&self, number: ItemKey, total: ItemKey) -> (Option<u32>, Option<u32>) {
        let (number, written_total) = self
            .first(number)
            .map_or((None, None), |value| normalize::number_pair(&value));
        let total = self
            .first(total)
            .and_then(|value| normalize::number_of(&value))
            .or(written_total);
        (number, total)
    }

    /// A ReplayGain tag, or else the Opus R128 one.
    fn gain(&self, replay_gain: ItemKey, r128: ItemKey) -> Option<f32> {
        self.first(replay_gain)
            .and_then(|value| normalize::gain(&value))
            .or_else(|| {
                self.first(r128)
                    .and_then(|value| normalize::r128_gain(&value))
            })
    }

    /// A ReplayGain peak. Opus's R128 tags have none.
    fn peak(&self, key: ItemKey) -> Option<f32> {
        self.first(key).and_then(|value| normalize::peak(&value))
    }
}

#[cfg(test)]
mod tests;
