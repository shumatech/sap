// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! What a file holds, read from the file for File info (DESIGN.md §3.6c): more than the library
//! keeps.

use std::fmt;
use std::time::SystemTime;

use super::track::Track;

/// A file's format, its tags and its embedded pictures, as read from the file.
#[derive(Debug, Clone, PartialEq)]
pub struct FileInfo {
    /// What the library would read from the file: the fields it keeps, the encoding and the
    /// duration.
    pub track: Track,
    /// The container.
    pub container: Container,
    /// An MP4's major brand as written (`M4A `), `None` for other containers.
    pub brand: Option<String>,
    /// The size in bytes.
    pub size: u64,
    /// When it was last modified, if the file system says.
    pub modified: Option<SystemTime>,
    /// The tags in the file, the one fields are read from first.
    pub tag_formats: Vec<TagFormat>,
    /// The fields the library doesn't keep, each with its values, in [`InfoField`] order; only
    /// those the file has.
    pub fields: Vec<(InfoField, Vec<String>)>,
    /// The embedded pictures, the one shown as the cover first: the front cover if one is
    /// marked, otherwise the first.
    pub pictures: Vec<PictureInfo>,
    /// Every other item in the file's tags, under its key as written, in the order read.
    pub other: Vec<OtherItem>,
}

impl FileInfo {
    /// The values of `field`, empty when the file doesn't have it.
    #[must_use]
    pub fn field(&self, field: InfoField) -> &[String] {
        self.fields
            .iter()
            .find(|(f, _)| *f == field)
            .map_or(&[], |(_, values)| values)
    }
}

/// A file's container, named as `mediainfo` names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Container {
    /// FLAC.
    Flac,
    /// MP3, MP2 or MP1.
    MpegAudio,
    /// MP4 (`.m4a`, `.m4b`).
    Mpeg4,
    /// Raw AAC in ADTS frames.
    Adts,
    /// Ogg (Vorbis, Opus, Speex).
    Ogg,
    /// WAV.
    Wave,
    /// AIFF.
    Aiff,
    /// Monkey's Audio.
    MonkeysAudio,
    /// `WavPack`.
    WavPack,
    /// Musepack.
    Musepack,
    /// Another format, by lofty's name for it.
    Other(String),
}

impl fmt::Display for Container {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Flac => "FLAC",
            Self::MpegAudio => "MPEG Audio",
            Self::Mpeg4 => "MPEG-4",
            Self::Adts => "ADTS",
            Self::Ogg => "Ogg",
            Self::Wave => "Wave",
            Self::Aiff => "AIFF",
            Self::MonkeysAudio => "Monkey's Audio",
            Self::WavPack => "WavPack",
            Self::Musepack => "Musepack",
            Self::Other(name) => name,
        })
    }
}

/// A kind of tag a file can carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagFormat {
    /// ID3v1.
    Id3v1,
    /// ID3v2, with its minor version (2, 3 or 4) when known.
    Id3v2(Option<u8>),
    /// Vorbis comments (FLAC, Ogg).
    VorbisComments,
    /// `APEv2`.
    Ape,
    /// MP4's `ilst` atoms, as iTunes writes them.
    Mp4,
    /// WAV's RIFF `INFO` list.
    RiffInfo,
    /// AIFF's text chunks.
    AiffText,
}

impl fmt::Display for TagFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Id3v1 => f.write_str("ID3v1"),
            Self::Id3v2(Some(minor)) => write!(f, "ID3v2.{minor}"),
            Self::Id3v2(None) => f.write_str("ID3v2"),
            Self::VorbisComments => f.write_str("Vorbis comments"),
            Self::Ape => f.write_str("APEv2"),
            Self::Mp4 => f.write_str("iTunes (MP4)"),
            Self::RiffInfo => f.write_str("RIFF INFO"),
            Self::AiffText => f.write_str("AIFF text"),
        }
    }
}

/// A field File info shows that [`Track`] doesn't keep, in the order shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum InfoField {
    /// The encoder or encoding application.
    Encoder,
    /// The date as written: recording date, or else year.
    Date,
    /// The original release date.
    OriginalDate,
    /// The release date.
    ReleaseDate,
    /// The composer.
    Composer,
    /// A comment.
    Comment,
    /// The label or publisher.
    Publisher,
    /// The copyright.
    Copyright,
    /// The International Standard Recording Code.
    Isrc,
    /// The lyrics.
    Lyrics,
    /// The MusicBrainz artist IDs.
    MusicBrainzArtist,
    /// The MusicBrainz album artist IDs.
    MusicBrainzAlbumArtist,
}

impl InfoField {
    /// Every field, in the order shown.
    pub const ALL: [Self; 12] = [
        Self::Encoder,
        Self::Date,
        Self::OriginalDate,
        Self::ReleaseDate,
        Self::Composer,
        Self::Comment,
        Self::Publisher,
        Self::Copyright,
        Self::Isrc,
        Self::Lyrics,
        Self::MusicBrainzArtist,
        Self::MusicBrainzAlbumArtist,
    ];
}

/// A tag item File info has no row of its own for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherItem {
    /// Its key as written: an ID3v2 frame ID, a `TXXX` frame's description, a Vorbis comment's
    /// name, an MP4 atom's name.
    pub key: String,
    /// What it holds.
    pub value: OtherValue,
}

/// What a tag item holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OtherValue {
    /// Text, each value as written.
    Text(Vec<String>),
    /// Something else, with its size in bytes when known.
    Binary(Option<usize>),
}

/// An embedded picture, described without decoding it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PictureInfo {
    /// What it shows.
    pub kind: PictureKind,
    /// The image format from its contents (`JPEG`, `PNG`), or else its MIME type as written.
    pub format: Option<String>,
    /// The width and height in pixels, when its header says.
    pub dimensions: Option<(u32, u32)>,
    /// Its size in bytes.
    pub bytes: usize,
}

/// What an embedded picture shows: ID3v2's picture types, which FLAC and APE use too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureKind {
    /// Other.
    Other,
    /// A 32×32 PNG file icon.
    Icon,
    /// Another file icon.
    OtherIcon,
    /// The front cover.
    FrontCover,
    /// The back cover.
    BackCover,
    /// A leaflet page.
    Leaflet,
    /// The medium, such as the CD's label side.
    Media,
    /// The lead artist or performer.
    LeadArtist,
    /// An artist or performer.
    Artist,
    /// The conductor.
    Conductor,
    /// The band or orchestra.
    Band,
    /// The composer.
    Composer,
    /// The lyricist.
    Lyricist,
    /// The recording location.
    RecordingLocation,
    /// During recording.
    DuringRecording,
    /// During performance.
    DuringPerformance,
    /// A movie or video screen capture.
    ScreenCapture,
    /// A bright colored fish.
    BrightFish,
    /// An illustration.
    Illustration,
    /// The band's or artist's logo.
    BandLogo,
    /// The publisher's or studio's logo.
    PublisherLogo,
    /// A type number the standard doesn't define.
    Undefined(u8),
}

impl PictureKind {
    /// The kind for an ID3v2 picture type number.
    #[must_use]
    pub const fn from_id3(number: u8) -> Self {
        match number {
            0 => Self::Other,
            1 => Self::Icon,
            2 => Self::OtherIcon,
            3 => Self::FrontCover,
            4 => Self::BackCover,
            5 => Self::Leaflet,
            6 => Self::Media,
            7 => Self::LeadArtist,
            8 => Self::Artist,
            9 => Self::Conductor,
            10 => Self::Band,
            11 => Self::Composer,
            12 => Self::Lyricist,
            13 => Self::RecordingLocation,
            14 => Self::DuringRecording,
            15 => Self::DuringPerformance,
            16 => Self::ScreenCapture,
            17 => Self::BrightFish,
            18 => Self::Illustration,
            19 => Self::BandLogo,
            20 => Self::PublisherLogo,
            other => Self::Undefined(other),
        }
    }
}

impl fmt::Display for PictureKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Other => "Other",
            Self::Icon => "File icon",
            Self::OtherIcon => "Other file icon",
            Self::FrontCover => "Front cover",
            Self::BackCover => "Back cover",
            Self::Leaflet => "Leaflet",
            Self::Media => "Media",
            Self::LeadArtist => "Lead artist",
            Self::Artist => "Artist",
            Self::Conductor => "Conductor",
            Self::Band => "Band",
            Self::Composer => "Composer",
            Self::Lyricist => "Lyricist",
            Self::RecordingLocation => "Recording location",
            Self::DuringRecording => "During recording",
            Self::DuringPerformance => "During performance",
            Self::ScreenCapture => "Screen capture",
            Self::BrightFish => "Bright colored fish",
            Self::Illustration => "Illustration",
            Self::BandLogo => "Band logo",
            Self::PublisherLogo => "Publisher logo",
            Self::Undefined(number) => return write!(f, "Picture type {number}"),
        };
        f.write_str(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AudioProperties, Codec, Locator};

    #[test]
    fn containers_are_named_as_mediainfo_names_them() {
        assert_eq!(Container::MpegAudio.to_string(), "MPEG Audio");
        assert_eq!(Container::Mpeg4.to_string(), "MPEG-4");
        assert_eq!(Container::Wave.to_string(), "Wave");
        assert_eq!(Container::Other("Dsf".to_owned()).to_string(), "Dsf");
    }

    #[test]
    fn tag_formats_say_their_version() {
        assert_eq!(TagFormat::Id3v2(Some(3)).to_string(), "ID3v2.3");
        assert_eq!(TagFormat::Id3v2(None).to_string(), "ID3v2");
        assert_eq!(TagFormat::Mp4.to_string(), "iTunes (MP4)");
        assert_eq!(TagFormat::VorbisComments.to_string(), "Vorbis comments");
    }

    #[test]
    fn picture_kinds_follow_id3_numbers() {
        assert_eq!(PictureKind::from_id3(3), PictureKind::FrontCover);
        assert_eq!(PictureKind::from_id3(3).to_string(), "Front cover");
        assert_eq!(PictureKind::from_id3(20), PictureKind::PublisherLogo);
        assert_eq!(PictureKind::from_id3(21).to_string(), "Picture type 21");
    }

    #[test]
    fn a_missing_field_has_no_values() {
        let info = FileInfo {
            track: Track::untagged(
                Locator::File("/a.flac".into()),
                AudioProperties::new(Codec::Flac),
            ),
            container: Container::Flac,
            brand: None,
            size: 0,
            modified: None,
            tag_formats: Vec::new(),
            fields: vec![(InfoField::Composer, vec!["Bach".to_owned()])],
            pictures: Vec::new(),
            other: Vec::new(),
        };
        assert_eq!(info.field(InfoField::Composer), ["Bach"]);
        assert_eq!(info.field(InfoField::Comment), [] as [String; 0]);
    }
}
