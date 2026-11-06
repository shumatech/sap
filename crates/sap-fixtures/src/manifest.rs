// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The `MANIFEST.toml` schema.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{Error, MANIFEST_FILE, fixtures_dir};

/// Every committed fixture and what a reader should find in it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Audio files, in `[[audio]]` tables.
    #[serde(default, rename = "audio", skip_serializing_if = "Vec::is_empty")]
    pub audio: Vec<AudioFixture>,
    /// Image files, in `[[image]]` tables.
    #[serde(default, rename = "image", skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageFixture>,
    /// Playlist files, in `[[playlist]]` tables.
    #[serde(default, rename = "playlist", skip_serializing_if = "Vec::is_empty")]
    pub playlists: Vec<PlaylistFixture>,
}

/// One audio file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioFixture {
    /// Path relative to the fixtures directory, with `/` separators.
    pub path: String,
    /// SHA-256 of the file as lowercase hex.
    pub sha256: String,
    /// What the fixture is for.
    pub description: String,
    /// The audio codec, which may not match the file extension.
    pub codec: Codec,
    /// Sample rate in Hz.
    pub sample_rate: u32,
    /// Number of channels.
    pub channels: u16,
    /// Bits per sample, for lossless codecs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bits_per_sample: Option<u16>,
    /// Exact length in frames, for lossless codecs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frames: Option<u64>,
    /// Length in milliseconds as ffprobe reports it, rounded to the nearest millisecond.
    pub duration_ms: u64,
    /// Target bitrate in kbit/s, for lossy codecs encoded at a fixed rate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitrate_kbps: Option<u32>,
    /// Constant or variable bitrate, for MP3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitrate_mode: Option<BitrateMode>,
    /// The image fixture embedded as cover art, such as `images/cover.jpg`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedded_art: Option<String>,
    /// The tags written to the file.
    #[serde(default)]
    pub tags: Tags,
}

/// The tags written to an audio fixture.
///
/// These are the values a tag reader should report after normalizing, so a track written as
/// `3/12` appears as `track = 3` and `track_total = 12`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tags {
    /// Track title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Track artists, one entry per tag value.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub artists: Vec<String>,
    /// Album title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    /// Album artist.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album_artist: Option<String>,
    /// Track number.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track: Option<u32>,
    /// Number of tracks on the disc.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_total: Option<u32>,
    /// Disc number.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disc: Option<u32>,
    /// Number of discs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disc_total: Option<u32>,
    /// Release year.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    /// The full release date as written, when it's more than a year.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    /// Genres, one entry per tag value.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<String>,
    /// The compilation flag.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub compilation: bool,
    /// Artist sort name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist_sort: Option<String>,
    /// Album artist sort name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album_artist_sort: Option<String>,
}

/// An audio codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    /// FLAC.
    Flac,
    /// Apple Lossless in an MP4 container.
    Alac,
    /// PCM in a WAV container.
    Wav,
    /// PCM in an AIFF container.
    Aiff,
    /// MPEG-1 Layer III.
    Mp3,
    /// AAC-LC in an MP4 container.
    Aac,
    /// Vorbis in an Ogg container.
    Vorbis,
    /// Opus in an Ogg container.
    Opus,
}

impl Codec {
    /// Whether the codec is lossless.
    #[must_use]
    pub const fn is_lossless(self) -> bool {
        matches!(self, Self::Flac | Self::Alac | Self::Wav | Self::Aiff)
    }
}

/// Constant or variable bitrate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BitrateMode {
    /// Constant bitrate.
    Cbr,
    /// Variable bitrate.
    Vbr,
}

/// One image file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageFixture {
    /// Path relative to the fixtures directory, with `/` separators.
    pub path: String,
    /// SHA-256 of the file as lowercase hex.
    pub sha256: String,
    /// What the fixture is for.
    pub description: String,
    /// The image format, or `None` when the bytes aren't an image at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<ImageFormat>,
    /// Whether the image decodes. A truncated file has a format but doesn't decode.
    pub decodable: bool,
    /// Width in pixels, for decodable images.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// Height in pixels, for decodable images.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

/// An image format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFormat {
    /// JPEG.
    Jpeg,
    /// PNG.
    Png,
    /// WebP.
    Webp,
}

/// One playlist file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaylistFixture {
    /// Path relative to the fixtures directory, with `/` separators.
    pub path: String,
    /// SHA-256 of the file as lowercase hex.
    pub sha256: String,
    /// What the fixture is for.
    pub description: String,
    /// The entries in order, resolved against the playlist's directory and given as paths
    /// relative to the fixtures directory with `/` separators.
    pub entries: Vec<String>,
    /// The entries that deliberately don't exist.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
}

/// A file listed in the manifest: its path and checksum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry<'a> {
    /// Path relative to the fixtures directory, with `/` separators.
    pub path: &'a str,
    /// SHA-256 of the file as lowercase hex.
    pub sha256: &'a str,
}

impl Manifest {
    /// Loads the manifest of the committed fixtures.
    ///
    /// # Errors
    ///
    /// Returns an error when the manifest can't be read or parsed.
    pub fn load() -> Result<Self, Error> {
        Self::read(&fixtures_dir())
    }

    /// Loads the manifest from a fixtures directory.
    ///
    /// # Errors
    ///
    /// Returns an error when the manifest can't be read or parsed.
    pub fn read(dir: &Path) -> Result<Self, Error> {
        let path = dir.join(MANIFEST_FILE);
        let text = std::fs::read_to_string(&path).map_err(|source| Error::Io {
            path: path.clone(),
            source,
        })?;
        toml::from_str(&text).map_err(|source| Error::Parse {
            path,
            source: Box::new(source),
        })
    }

    /// The manifest as TOML.
    ///
    /// # Errors
    ///
    /// Returns an error when a value can't be represented in TOML.
    pub fn to_toml(&self) -> Result<String, Error> {
        Ok(toml::to_string(self)?)
    }

    /// Finds an audio fixture by its manifest path.
    #[must_use]
    pub fn audio(&self, path: &str) -> Option<&AudioFixture> {
        self.audio.iter().find(|fixture| fixture.path == path)
    }

    /// Finds an image fixture by its manifest path.
    #[must_use]
    pub fn image(&self, path: &str) -> Option<&ImageFixture> {
        self.images.iter().find(|fixture| fixture.path == path)
    }

    /// Finds a playlist fixture by its manifest path.
    #[must_use]
    pub fn playlist(&self, path: &str) -> Option<&PlaylistFixture> {
        self.playlists.iter().find(|fixture| fixture.path == path)
    }

    /// Every listed file, audio first, then images, then playlists.
    pub fn entries(&self) -> impl Iterator<Item = Entry<'_>> {
        let audio = self.audio.iter().map(|f| Entry {
            path: &f.path,
            sha256: &f.sha256,
        });
        let images = self.images.iter().map(|f| Entry {
            path: &f.path,
            sha256: &f.sha256,
        });
        let playlists = self.playlists.iter().map(|f| Entry {
            path: &f.path,
            sha256: &f.sha256,
        });
        audio.chain(images).chain(playlists)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
[[audio]]
path = "audio/a.flac"
sha256 = "00"
description = "A tagged FLAC file."
codec = "flac"
sample_rate = 44100
channels = 2
bits_per_sample = 16
frames = 44100
duration_ms = 1000
embedded_art = "images/cover.jpg"

[audio.tags]
title = "Song"
artists = ["One", "Two"]
track = 3
track_total = 12
compilation = true

[[audio]]
path = "audio/b.mp3"
sha256 = "01"
description = "An untagged MP3 file."
codec = "mp3"
sample_rate = 22050
channels = 1
duration_ms = 1000
bitrate_kbps = 64
bitrate_mode = "cbr"

[[image]]
path = "images/cover.jpg"
sha256 = "02"
description = "A cover."
format = "jpeg"
decodable = true
width = 300
height = 300

[[image]]
path = "images/not-an-image.jpg"
sha256 = "03"
description = "Text with an image extension."
decodable = false

[[playlist]]
path = "playlists/simple.m3u"
sha256 = "04"
description = "Relative paths."
entries = ["audio/a.flac", "audio/gone.flac"]
missing = ["audio/gone.flac"]
"#;

    fn sample() -> Manifest {
        toml::from_str(SAMPLE).unwrap()
    }

    #[test]
    fn parses_every_section() {
        let manifest = sample();
        assert_eq!(manifest.audio.len(), 2);
        assert_eq!(manifest.images.len(), 2);
        assert_eq!(manifest.playlists.len(), 1);
    }

    #[test]
    fn parses_audio_properties_and_tags() {
        let manifest = sample();
        let flac = manifest.audio("audio/a.flac").unwrap();
        assert_eq!(flac.codec, Codec::Flac);
        assert_eq!(flac.bits_per_sample, Some(16));
        assert_eq!(flac.frames, Some(44_100));
        assert_eq!(flac.embedded_art.as_deref(), Some("images/cover.jpg"));
        assert_eq!(flac.tags.title.as_deref(), Some("Song"));
        assert_eq!(flac.tags.artists, ["One", "Two"]);
        assert_eq!(
            (flac.tags.track, flac.tags.track_total),
            (Some(3), Some(12))
        );
        assert!(flac.tags.compilation);
    }

    #[test]
    fn missing_optional_fields_take_their_defaults() {
        let manifest = sample();
        let mp3 = manifest.audio("audio/b.mp3").unwrap();
        assert_eq!(mp3.bits_per_sample, None);
        assert_eq!(mp3.embedded_art, None);
        assert_eq!(mp3.tags, Tags::default());
        assert_eq!(mp3.bitrate_mode, Some(BitrateMode::Cbr));

        let text = manifest.image("images/not-an-image.jpg").unwrap();
        assert_eq!((text.format, text.width), (None, None));
        assert!(!text.decodable);
    }

    #[test]
    fn round_trips_through_toml() {
        let manifest = sample();
        let text = manifest.to_toml().unwrap();
        assert_eq!(toml::from_str::<Manifest>(&text).unwrap(), manifest);
    }

    #[test]
    fn serializing_omits_defaults() {
        let text = sample().to_toml().unwrap();
        assert!(!text.contains("compilation = false"));
        assert!(!text.contains("artists = []"));
    }

    #[test]
    fn rejects_unknown_fields() {
        let error = toml::from_str::<Manifest>(
            "[[audio]]\npath = \"a\"\nsha256 = \"0\"\ndescription = \"\"\ncodec = \"flac\"\n\
             sample_rate = 1\nchannels = 1\nduration_ms = 1\nloudness = 3\n",
        )
        .unwrap_err();
        assert!(error.to_string().contains("loudness"), "{error}");
    }

    #[test]
    fn rejects_unknown_codecs() {
        let error = toml::from_str::<Manifest>(
            "[[audio]]\npath = \"a\"\nsha256 = \"0\"\ndescription = \"\"\ncodec = \"wma\"\n\
             sample_rate = 1\nchannels = 1\nduration_ms = 1\n",
        )
        .unwrap_err();
        assert!(error.to_string().contains("wma"), "{error}");
    }

    #[test]
    fn looks_up_fixtures_by_path() {
        let manifest = sample();
        assert!(manifest.audio("audio/b.mp3").is_some());
        assert!(manifest.audio("images/cover.jpg").is_none());
        assert!(manifest.image("images/cover.jpg").is_some());
        assert!(manifest.playlist("playlists/simple.m3u").is_some());
        assert!(manifest.playlist("nope").is_none());
    }

    #[test]
    fn entries_list_every_file_in_section_order() {
        let manifest = sample();
        let paths: Vec<_> = manifest.entries().map(|entry| entry.path).collect();
        assert_eq!(
            paths,
            [
                "audio/a.flac",
                "audio/b.mp3",
                "images/cover.jpg",
                "images/not-an-image.jpg",
                "playlists/simple.m3u",
            ]
        );
    }

    #[test]
    fn codec_losslessness() {
        assert!(Codec::Flac.is_lossless());
        assert!(Codec::Aiff.is_lossless());
        assert!(!Codec::Opus.is_lossless());
        assert!(!Codec::Mp3.is_lossless());
    }

    #[test]
    fn read_reports_missing_and_malformed_manifests() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(Manifest::read(dir.path()), Err(Error::Io { .. })));
        std::fs::write(dir.path().join(MANIFEST_FILE), "[[audio]\n").unwrap();
        assert!(matches!(
            Manifest::read(dir.path()),
            Err(Error::Parse { .. })
        ));
    }
}
