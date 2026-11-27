// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::time::Duration;

use sap_fixtures::{AudioFixture, Manifest};

use sap_core::model::OtherValue;

use super::*;

/// The fields a fixture's manifest entry describes, as the reader should report them.
#[derive(Debug, PartialEq)]
struct Seen {
    codec: Codec,
    sample_rate: Option<u32>,
    channels: Option<u8>,
    bit_depth: Option<u8>,
    bitrate_mode: BitrateMode,
    title: Option<String>,
    artists: Vec<String>,
    album: Option<String>,
    album_artist: Option<String>,
    track: (Option<u32>, Option<u32>),
    disc: (Option<u32>, Option<u32>),
    year: Option<i32>,
    genres: Vec<String>,
    compilation: bool,
    sort: (Option<String>, Option<String>),
}

impl Seen {
    fn read(track: &Track) -> Self {
        Self {
            codec: track.audio.codec.clone(),
            sample_rate: track.audio.sample_rate,
            channels: track.audio.channels.map(Channels::count),
            bit_depth: track.audio.bit_depth,
            bitrate_mode: track.audio.bitrate_mode,
            title: track.title.clone(),
            artists: track.artists.clone(),
            album: track.album.clone(),
            album_artist: track.album_artist.clone(),
            track: (track.track_no, track.track_total),
            disc: (track.disc_no, track.disc_total),
            year: track.year,
            genres: track.genres.clone(),
            compilation: track.compilation,
            sort: (track.sort_artist.clone(), track.sort_album_artist.clone()),
        }
    }

    fn expected(fixture: &AudioFixture) -> Self {
        use sap_fixtures::{BitrateMode as Mode, Codec as Fixture};
        let codec = match fixture.codec {
            Fixture::Flac => Codec::Flac,
            Fixture::Alac => Codec::Alac,
            Fixture::Wav => Codec::Wav,
            Fixture::Aiff => Codec::Aiff,
            Fixture::Mp3 => Codec::Mp3,
            Fixture::Aac => Codec::Aac(AacProfile::Lc),
            Fixture::Vorbis => Codec::Vorbis,
            Fixture::Opus => Codec::Opus,
        };
        let bitrate_mode = match (fixture.bitrate_mode, &codec) {
            (Some(Mode::Cbr), _) => BitrateMode::Constant,
            (Some(Mode::Vbr), _) | (None, Codec::Vorbis) => BitrateMode::Variable,
            (None, _) => BitrateMode::Unknown,
        };
        let tags = &fixture.tags;
        Self {
            sample_rate: Some(fixture.sample_rate),
            channels: u8::try_from(fixture.channels).ok(),
            bit_depth: fixture
                .bits_per_sample
                .and_then(|bits| u8::try_from(bits).ok()),
            bitrate_mode,
            codec,
            title: tags.title.clone(),
            artists: tags.artists.clone(),
            album: tags.album.clone(),
            album_artist: tags.album_artist.clone(),
            track: (tags.track, tags.track_total),
            disc: (tags.disc, tags.disc_total),
            year: tags.year,
            genres: tags.genres.clone(),
            compilation: tags.compilation,
            sort: (tags.artist_sort.clone(), tags.album_artist_sort.clone()),
        }
    }
}

fn read(relative: &str) -> Track {
    let path = sap_fixtures::path(relative);
    TagReader::new()
        .read(&path)
        .unwrap_or_else(|error| panic!("{relative}: {error:?}"))
}

#[test]
fn every_fixture_matches_the_manifest() {
    let manifest = Manifest::load().unwrap();
    assert!(manifest.audio.len() > 10);
    for fixture in &manifest.audio {
        let track = read(&fixture.path);
        assert_eq!(
            Seen::read(&track),
            Seen::expected(fixture),
            "{}",
            fixture.path
        );
        assert_eq!(
            track.locator,
            Locator::File(sap_fixtures::path(&fixture.path))
        );
        assert_eq!(track.id, None);

        let duration = track.duration.unwrap_or_default();
        let expected = Duration::from_millis(fixture.duration_ms);
        assert!(
            duration.abs_diff(expected) <= Duration::from_millis(100),
            "{}: {duration:?}, not {expected:?}",
            fixture.path
        );
        if let Some(target) = fixture.bitrate_kbps {
            // One-second clips miss their targets by up to a quarter, and container overhead
            // counts for a lot. Constant bitrate MP3s are exact.
            let kbps = track.audio.bitrate_kbps.unwrap_or_default();
            let tolerance = if track.audio.bitrate_mode == BitrateMode::Constant {
                0
            } else {
                target / 4
            };
            assert!(
                kbps.abs_diff(target) <= tolerance,
                "{}: {kbps} kbps, not about {target}",
                fixture.path
            );
        }
    }
}

#[test]
fn display_artist_and_credited_artists() {
    let duet = read("audio/multi-value.flac");
    assert_eq!(duet.artist.as_deref(), Some("Artist One; Artist Two"));
    assert_eq!(duet.artists, ["Artist One", "Artist Two"]);
    let single = read("audio/same-song.flac");
    assert_eq!(single.artist.as_deref(), Some("Fixture Artist"));
    assert_eq!(single.artists, ["Fixture Artist"]);
}

/// A copy of `fixture` in `dir` whose genre tag holds `genres`, written by lofty.
fn with_genres(dir: &tempfile::TempDir, fixture: &str, genres: &[&str]) -> PathBuf {
    use lofty::config::WriteOptions;
    use lofty::tag::{ItemValue, TagItem};

    let path = dir.path().join(fixture.rsplit('/').next().unwrap());
    std::fs::copy(sap_fixtures::path(fixture), &path).unwrap();
    let mut file = lofty::read_from_path(&path).unwrap();
    let tag = file.primary_tag_mut().unwrap();
    tag.remove_key(ItemKey::Genre);
    for &genre in genres {
        tag.push(TagItem::new(
            ItemKey::Genre,
            ItemValue::Text(genre.to_owned()),
        ));
    }
    file.save_to_path(&path, WriteOptions::default()).unwrap();
    path
}

/// An MP3 of `no-tags.mp3`'s audio with an ID3v2 tag of `version` holding only a `TCON` frame of
/// `text` (ISO-8859-1), as written, with no conversion by lofty.
fn mp3_with_genre(dir: &tempfile::TempDir, version: u8, text: &str) -> PathBuf {
    let size = |size: usize, synchsafe: bool| -> [u8; 4] {
        let size = u32::try_from(size).unwrap();
        if synchsafe {
            [21, 14, 7, 0].map(|shift| u8::try_from((size >> shift) & 0x7F).unwrap())
        } else {
            size.to_be_bytes()
        }
    };
    let mut frame = b"TCON".to_vec();
    frame.extend(size(text.len() + 1, version == 4));
    frame.extend([0, 0, 0]);
    frame.extend(text.as_bytes());
    let mut bytes = vec![b'I', b'D', b'3', version, 0, 0];
    bytes.extend(size(frame.len(), true));
    bytes.extend(frame);
    bytes.extend(std::fs::read(sap_fixtures::path("audio/no-tags.mp3")).unwrap());
    let path = dir.path().join(format!("v2.{version} {}.mp3", text.len()));
    std::fs::write(&path, bytes).unwrap();
    path
}

fn genres_of(path: &Path) -> Vec<String> {
    TagReader::new()
        .read(path)
        .unwrap_or_else(|error| panic!("{}: {error:?}", path.display()))
        .genres
}

#[test]
fn several_genres_are_read_from_each_format() {
    let dir = tempfile::tempdir().unwrap();
    for fixture in [
        "audio/same-song.flac",
        "audio/same-song.ogg",
        "audio/same-song-aac.m4a",
        "audio/same-song-128.mp3",
    ] {
        let path = with_genres(&dir, fixture, &["Rock; Blues", "Jazz", "rock"]);
        assert_eq!(
            genres_of(&path),
            ["Rock", "Blues", "Jazz"],
            "{fixture}: separate values, one joined, a repeat"
        );
    }
    // A slash is part of the name outside ID3v2.
    for fixture in ["audio/same-song.flac", "audio/same-song-aac.m4a"] {
        let path = with_genres(&dir, fixture, &["Rock/Pop", "Hip-Hop/Rap"]);
        assert_eq!(genres_of(&path), ["Rock/Pop", "Hip-Hop/Rap"], "{fixture}");
    }
}

#[test]
fn id3v2_genres_split_on_slashes_nulls_and_numbers() {
    let dir = tempfile::tempdir().unwrap();
    let read = |version, text| genres_of(&mp3_with_genre(&dir, version, text));
    assert_eq!(read(3, "Rock/Blues"), ["Rock", "Blues"]);
    assert_eq!(read(3, "Rock; Blues"), ["Rock", "Blues"]);
    assert_eq!(read(3, "Rock/Hip-Hop/Rap"), ["Rock", "Hip-Hop/Rap"]);
    assert_eq!(read(3, "(17)(24)"), ["Rock", "Soundtrack"], "ID3v1 numbers");
    assert_eq!(read(4, "Rock\0Blues/Jazz"), ["Rock", "Blues", "Jazz"]);
    assert_eq!(read(4, "Singer/Songwriter"), ["Singer/Songwriter"]);
}

#[test]
fn untagged_files_have_only_their_audio_properties() {
    for path in ["audio/no-tags.flac", "audio/no-tags.mp3"] {
        let track = read(path);
        let mut expected =
            Track::untagged(Locator::File(sap_fixtures::path(path)), track.audio.clone());
        expected.duration = track.duration;
        assert_eq!(track, expected, "{path}");
    }
}

#[test]
fn the_format_comes_from_the_contents() {
    let misnamed = read("audio/misnamed.mp3");
    assert_eq!(misnamed.audio.codec, Codec::Flac);
    assert_eq!(misnamed.title.as_deref(), Some("Misnamed"));
}

#[test]
fn mp3_channel_modes_are_kept() {
    assert_eq!(read("audio/mono.mp3").audio.channels, Some(Channels::Mono));
    let stereo = read("audio/same-song-320.mp3").audio.channels;
    assert!(
        matches!(stereo, Some(Channels::Stereo | Channels::JointStereo)),
        "{stereo:?}"
    );
}

#[test]
fn files_that_cant_be_read() {
    let reader = TagReader::default();
    let missing = sap_fixtures::path("audio/gone.flac");
    assert!(matches!(
        reader.read(&missing),
        Err(TagError::Io { path, .. }) if path == missing
    ));
    let text = sap_fixtures::path("images/not-an-image.jpg");
    assert!(matches!(
        reader.read(&text),
        Err(TagError::Unsupported { path }) if path == text
    ));
    // A JPEG's first bytes look like an MPEG frame sync, so it fails as a broken MP3.
    let image = sap_fixtures::path("images/cover.jpg");
    assert!(matches!(reader.read(&image), Err(TagError::Parse { .. })));
}

#[test]
fn a_truncated_file_is_a_parse_error() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = std::fs::read(sap_fixtures::path("audio/same-song.flac")).unwrap();
    let path = dir.path().join("cut.flac");
    std::fs::write(&path, &bytes[..20]).unwrap();
    let error = TagReader::new().read(&path).unwrap_err();
    assert!(matches!(error, TagError::Parse { .. }), "{error:?}");
    assert!(error.to_string().contains("cut.flac"));
}

/// Counts the distinct bytes read through it: what a network mount transfers, since re-reads
/// after a seek come from the page cache.
struct DistinctBytes {
    file: std::fs::File,
    position: u64,
    ranges: Vec<(u64, u64)>,
}

impl std::io::Read for DistinctBytes {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.file.read(buf)?;
        let end = self.position + read as u64;
        self.ranges.push((self.position, end));
        self.position = end;
        Ok(read)
    }
}

impl std::io::Seek for DistinctBytes {
    fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
        self.position = self.file.seek(pos)?;
        Ok(self.position)
    }
}

impl DistinctBytes {
    fn total(mut self) -> u64 {
        self.ranges.sort_unstable();
        let (mut total, mut covered) = (0, 0);
        for (start, end) in self.ranges {
            let start = start.max(covered);
            if end > start {
                total += end - start;
                covered = end;
            }
        }
        total
    }
}

/// Reading tags skips embedded covers instead of reading them, which matters on network mounts.
/// This relies on the lofty fork (`[patch.crates-io]` in the workspace manifest): with upstream
/// lofty 0.25.5 only FLAC passes.
#[test]
fn covers_are_skipped_not_read() {
    use lofty::config::WriteOptions;
    use lofty::file::{AudioFile as _, TaggedFileExt as _};
    use lofty::picture::{MimeType, Picture, PictureType};
    use lofty::tag::Tag;

    const COVER: usize = 256 * 1024;
    let dir = tempfile::tempdir().unwrap();
    for fixture in [
        "audio/same-song-aac.m4a",
        "audio/same-song-320.mp3",
        "audio/id3-chunk.wav",
        "audio/same-song.aiff",
        "audio/same-song.flac",
    ] {
        let path = dir.path().join(fixture.rsplit('/').next().unwrap());
        std::fs::copy(sap_fixtures::path(fixture), &path).unwrap();
        let mut file = lofty::read_from_path(&path).unwrap();
        let tag_type = file.primary_tag_type();
        if file.tag(tag_type).is_none() {
            file.insert_tag(Tag::new(tag_type));
        }
        let picture = Picture::unchecked(vec![0xAB; COVER])
            .pic_type(PictureType::CoverFront)
            .mime_type(MimeType::Jpeg)
            .build();
        file.tag_mut(tag_type).unwrap().push_picture(picture);
        file.save_to_path(&path, WriteOptions::default()).unwrap();
        let written = lofty::read_from_path(&path).unwrap();
        assert!(
            written
                .tag(tag_type)
                .is_some_and(|tag| tag.pictures().iter().any(|p| p.data().len() == COVER)),
            "{fixture}: the cover was written"
        );

        let mut reader = std::io::BufReader::new(DistinctBytes {
            file: std::fs::File::open(&path).unwrap(),
            position: 0,
            ranges: Vec::new(),
        });
        lofty::probe::Probe::new(&mut reader)
            .options(TagReader::new().options)
            .guess_file_type()
            .unwrap()
            .read()
            .unwrap();
        let read = reader.into_inner().total();
        assert!(
            read < COVER as u64 / 4,
            "{fixture}: read {read} bytes with a {COVER}-byte cover"
        );
        assert!(
            TagReader::new().read(&path).unwrap().title.is_some(),
            "{fixture}"
        );
    }
}

/// Tests over the local sample library (`cargo xtask sample-library`).
mod sample {
    use std::path::{Path, PathBuf};

    use sap_fixtures::{is_audio_file, testdata_dir};

    use super::*;

    /// Every audio file under a sample tree, read.
    fn tracks(tree: &str) -> Vec<Track> {
        fn walk(dir: &Path, files: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, files);
                } else if is_audio_file(&path) {
                    files.push(path);
                }
            }
        }
        let mut files = Vec::new();
        walk(&testdata_dir().join(tree), &mut files);
        files.sort();
        assert!(!files.is_empty(), "no audio files in {tree}");
        let reader = TagReader::new();
        files
            .iter()
            .map(|path| {
                reader
                    .read(path)
                    .unwrap_or_else(|error| panic!("{}: {error:?}", path.display()))
            })
            .collect()
    }

    #[test]
    #[ignore = "needs the sample library (cargo xtask sample-library)"]
    fn the_real_library_reads_as_tagged_aac() {
        for track in tracks("music") {
            let name = track.locator.to_string();
            assert_eq!(track.audio.codec, Codec::Aac(AacProfile::Lc), "{name}");
            assert!(track.duration.is_some_and(|d| d.as_secs() > 10), "{name}");
            assert!(track.audio.sample_rate.is_some(), "{name}");
            assert!(track.audio.bitrate_kbps.is_some(), "{name}");
            assert_eq!(track.audio.bit_depth, None, "{name}");
            assert!(track.title.is_some(), "{name}");
            assert!(!track.artists.is_empty(), "{name}");
            assert!(track.album.is_some(), "{name}");
            assert!(track.year.is_some(), "{name}");
            assert!(track.track_no.is_some(), "{name}");
        }
    }

    #[test]
    #[ignore = "needs the sample library (cargo xtask sample-library)"]
    fn every_transcode_has_its_format() {
        let cases = [
            ("formats/flac", Codec::Flac, BitrateMode::Unknown),
            ("formats/flac-24-96", Codec::Flac, BitrateMode::Unknown),
            ("formats/alac", Codec::Alac, BitrateMode::Unknown),
            ("formats/mp3-320", Codec::Mp3, BitrateMode::Constant),
            ("formats/mp3-v0", Codec::Mp3, BitrateMode::Variable),
            ("formats/opus", Codec::Opus, BitrateMode::Unknown),
            ("formats/vorbis", Codec::Vorbis, BitrateMode::Variable),
        ];
        for (tree, codec, mode) in cases {
            for track in tracks(tree) {
                let name = track.locator.to_string();
                assert_eq!(track.audio.codec, codec, "{name}");
                assert_eq!(track.audio.bitrate_mode, mode, "{name}");
                assert_eq!(track.album_artist.as_deref(), Some("Iron Maiden"), "{name}");
                assert!(track.track_no.is_some(), "{name}");
                if tree == "formats/flac-24-96" {
                    assert_eq!(track.audio.bit_depth, Some(24), "{name}");
                    assert_eq!(track.audio.sample_rate, Some(96_000), "{name}");
                }
                if tree == "formats/mp3-320" {
                    assert_eq!(track.audio.bitrate_kbps, Some(320), "{name}");
                }
            }
        }
    }

    #[test]
    #[ignore = "needs the sample library (cargo xtask sample-library)"]
    fn edited_tags_read_back() {
        for track in tracks("tags/multi-value") {
            assert_eq!(track.artists.len(), 2, "{}", track.locator);
            assert_eq!(track.artists[1], "Guest Artist", "{}", track.locator);
        }
        for track in tracks("tags/sort") {
            assert!(track.sort_artist.is_some(), "{}", track.locator);
            assert!(track.sort_album_artist.is_some(), "{}", track.locator);
        }
        for (tree, flag) in [
            ("tags/compilation-flag", true),
            ("tags/compilation-no-flag", false),
        ] {
            for track in tracks(tree) {
                assert_eq!(track.compilation, flag, "{}", track.locator);
                assert_eq!(track.album_artist, None, "{}", track.locator);
            }
        }
        for track in tracks("tags/no-album-artist") {
            assert_eq!(track.album_artist, None, "{}", track.locator);
            assert!(track.artist.is_some(), "{}", track.locator);
        }
        for track in tracks("tags/none") {
            assert_eq!(track.title, None, "{}", track.locator);
            assert!(track.artists.is_empty(), "{}", track.locator);
            assert!(track.duration.is_some(), "{}", track.locator);
        }
    }
}

/// Copies `fixture` to `dir` with `items` written to its main tag, and reads it.
fn read_with(dir: &Path, fixture: &str, items: &[(ItemKey, &str)]) -> Track {
    use lofty::config::WriteOptions;
    use lofty::file::{AudioFile as _, TaggedFileExt as _};
    use lofty::tag::Tag;

    let path = dir.join(fixture.rsplit('/').next().unwrap());
    std::fs::copy(sap_fixtures::path(fixture), &path).unwrap();
    let mut file = lofty::read_from_path(&path).unwrap();
    let tag_type = file.primary_tag_type();
    if file.tag(tag_type).is_none() {
        file.insert_tag(Tag::new(tag_type));
    }
    let tag = file.tag_mut(tag_type).unwrap();
    for (key, value) in items {
        assert!(
            tag.insert_text(*key, (*value).to_owned()),
            "{fixture}: {key:?} written"
        );
    }
    file.save_to_path(&path, WriteOptions::default()).unwrap();
    TagReader::new()
        .read(&path)
        .unwrap_or_else(|error| panic!("{fixture}: {error:?}"))
}

#[test]
fn replaygain_gains_and_peaks_are_read_in_every_tag_format() {
    let dir = tempfile::tempdir().unwrap();
    let items = [
        (ItemKey::ReplayGainTrackGain, "-6.50 dB"),
        (ItemKey::ReplayGainTrackPeak, "0.988525"),
        (ItemKey::ReplayGainAlbumGain, "-7.25 dB"),
        (ItemKey::ReplayGainAlbumPeak, "1.044"),
    ];
    // ID3v2 (`TXXX`), Vorbis comments in FLAC and Ogg, MP4 freeform atoms.
    for fixture in [
        "audio/same-song-320.mp3",
        "audio/same-song.flac",
        "audio/same-song.ogg",
        "audio/same-song-aac.m4a",
    ] {
        let track = read_with(dir.path(), fixture, &items);
        assert_eq!(
            track.replay_gain,
            ReplayGain {
                track: Some(-6.5),
                album: Some(-7.25),
                track_peak: Some(0.988_525),
                album_peak: Some(1.044),
            },
            "{fixture}"
        );
    }
}

#[test]
fn opus_r128_gains_have_no_peaks_and_bad_peaks_are_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let track = read_with(
        dir.path(),
        "audio/same-song.opus",
        &[
            (ItemKey::R128TrackGain, "-2560"),
            (ItemKey::R128AlbumGain, "0"),
        ],
    );
    assert_eq!(
        track.replay_gain,
        ReplayGain {
            track: Some(-5.0),
            album: Some(5.0),
            track_peak: None,
            album_peak: None,
        }
    );
    let track = read_with(
        dir.path(),
        "audio/same-song.flac",
        &[
            (ItemKey::ReplayGainTrackGain, "+1.20 dB"),
            (ItemKey::ReplayGainTrackPeak, "loud"),
            (ItemKey::ReplayGainAlbumPeak, "-0.5"),
        ],
    );
    assert_eq!(
        track.replay_gain,
        ReplayGain {
            track: Some(1.2),
            ..ReplayGain::default()
        }
    );
}

fn inspect(path: &Path) -> FileInfo {
    TagReader::new()
        .inspect(path)
        .unwrap_or_else(|error| panic!("{}: {error:?}", path.display()))
}

#[test]
fn every_fixture_is_inspected_as_it_is_read() {
    let manifest = Manifest::load().unwrap();
    for fixture in &manifest.audio {
        let path = sap_fixtures::path(&fixture.path);
        let info = inspect(&path);
        assert_eq!(info.track, read(&fixture.path), "{}", fixture.path);
        let metadata = std::fs::metadata(&path).unwrap();
        assert_eq!(info.size, metadata.len(), "{}", fixture.path);
        assert_eq!(info.modified, metadata.modified().ok(), "{}", fixture.path);
        let expected = {
            use sap_fixtures::Codec as Fixture;
            match fixture.codec {
                Fixture::Flac => Container::Flac,
                Fixture::Mp3 => Container::MpegAudio,
                Fixture::Alac | Fixture::Aac => Container::Mpeg4,
                Fixture::Vorbis | Fixture::Opus => Container::Ogg,
                Fixture::Wav => Container::Wave,
                Fixture::Aiff => Container::Aiff,
            }
        };
        assert_eq!(info.container, expected, "{}", fixture.path);
    }
}

#[test]
fn the_container_tags_and_pictures_are_named() {
    let m4a = inspect(&sap_fixtures::path("audio/same-song-aac.m4a"));
    assert_eq!(m4a.brand.as_deref(), Some("M4A "));
    assert_eq!(m4a.tag_formats, [TagFormat::Mp4]);
    assert_eq!(
        m4a.pictures,
        [PictureInfo {
            kind: PictureKind::Other,
            format: Some("JPEG".to_owned()),
            dimensions: Some((300, 300)),
            bytes: 11_222,
        }]
    );
    let flac = inspect(&sap_fixtures::path("audio/same-song.flac"));
    assert_eq!(flac.brand, None);
    assert_eq!(flac.tag_formats, [TagFormat::VorbisComments]);
    assert_eq!(flac.field(InfoField::Encoder), ["ffmpeg"]);
    assert_eq!(flac.field(InfoField::Date), ["2024"]);
    assert_eq!(
        inspect(&sap_fixtures::path("audio/id3-chunk.wav")).tag_formats,
        [TagFormat::Id3v2(Some(3))]
    );
    assert_eq!(
        inspect(&sap_fixtures::path("audio/same-song.aiff")).tag_formats,
        [TagFormat::Id3v2(Some(4)), TagFormat::AiffText],
        "the tag fields are read from first, first"
    );
    let untagged = inspect(&sap_fixtures::path("audio/no-tags.mp3"));
    assert_eq!(untagged.tag_formats, []);
    assert_eq!(untagged.fields, []);
    assert_eq!(untagged.pictures, []);
}

/// A copy of `fixture` in `dir` with `items` written to its main tag.
fn with_items(dir: &Path, fixture: &str, items: &[(ItemKey, &str)]) -> PathBuf {
    use lofty::config::WriteOptions;
    use lofty::file::{AudioFile as _, TaggedFileExt as _};

    let path = dir.join(fixture.rsplit('/').next().unwrap());
    std::fs::copy(sap_fixtures::path(fixture), &path).unwrap();
    let mut file = lofty::read_from_path(&path).unwrap();
    let tag_type = file.primary_tag_type();
    if file.tag(tag_type).is_none() {
        file.insert_tag(Tag::new(tag_type));
    }
    let tag = file.tag_mut(tag_type).unwrap();
    for (key, value) in items {
        tag.remove_key(*key);
        assert!(
            tag.insert_text(*key, (*value).to_owned()),
            "{fixture}: {key:?} written"
        );
    }
    file.save_to_path(&path, WriteOptions::default()).unwrap();
    path
}

#[test]
fn the_fields_the_library_doesnt_keep_are_read_in_every_tag_format() {
    let dir = tempfile::tempdir().unwrap();
    let items = [
        (ItemKey::EncoderSoftware, "LAME 3.100"),
        (ItemKey::RecordingDate, "1987-03-02"),
        (ItemKey::OriginalReleaseDate, "1985-11-01"),
        (ItemKey::ReleaseDate, "1987-03-02"),
        (ItemKey::Composer, "Danny Elfman"),
        (ItemKey::Comment, "Remastered"),
        (ItemKey::Label, "MCA"),
        (ItemKey::CopyrightMessage, "℗ 1987 MCA Records"),
        (ItemKey::Isrc, "USMC18700001"),
        (
            ItemKey::MusicBrainzArtistId,
            "166bc1cb-a2b7-412d-bcd5-5f439d2cf5f1",
        ),
        (
            ItemKey::MusicBrainzReleaseArtistId,
            "166bc1cb-a2b7-412d-bcd5-5f439d2cf5f1",
        ),
    ];
    for fixture in [
        "audio/same-song.flac",
        "audio/same-song.ogg",
        "audio/same-song-aac.m4a",
        "audio/same-song-128.mp3",
    ] {
        let info = inspect(&with_items(dir.path(), fixture, &items));
        let fields: Vec<InfoField> = info.fields.iter().map(|(field, _)| *field).collect();
        assert_eq!(
            fields,
            [
                InfoField::Encoder,
                InfoField::Date,
                InfoField::OriginalDate,
                InfoField::ReleaseDate,
                InfoField::Composer,
                InfoField::Comment,
                InfoField::Publisher,
                InfoField::Copyright,
                InfoField::Isrc,
                InfoField::MusicBrainzArtist,
                InfoField::MusicBrainzAlbumArtist,
            ],
            "{fixture}: in order"
        );
        assert_eq!(info.field(InfoField::Encoder), ["LAME 3.100"], "{fixture}");
        assert_eq!(info.field(InfoField::Date), ["1987-03-02"], "{fixture}");
        assert_eq!(info.field(InfoField::Publisher), ["MCA"], "{fixture}");
        assert_eq!(
            info.field(InfoField::Copyright),
            ["℗ 1987 MCA Records"],
            "{fixture}"
        );
        assert_eq!(info.track.year, Some(1985), "{fixture}: the year read");
    }
}

#[test]
fn lyrics_are_read_whole() {
    let dir = tempfile::tempdir().unwrap();
    let lyrics = "Line one\nLine two\nLine three";
    for fixture in ["audio/same-song.flac", "audio/same-song-aac.m4a"] {
        let path = with_items(dir.path(), fixture, &[(ItemKey::Lyrics, lyrics)]);
        assert_eq!(
            inspect(&path).field(InfoField::Lyrics),
            [lyrics],
            "{fixture}"
        );
    }
}

#[test]
fn without_an_encoder_tag_the_vorbis_vendor_names_it() {
    use lofty::config::WriteOptions;
    use lofty::file::{AudioFile as _, TaggedFileExt as _};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("same-song.flac");
    std::fs::copy(sap_fixtures::path("audio/same-song.flac"), &path).unwrap();
    let mut file = lofty::read_from_path(&path).unwrap();
    file.primary_tag_mut()
        .unwrap()
        .remove_key(ItemKey::EncoderSoftware);
    file.save_to_path(&path, WriteOptions::default()).unwrap();
    let vendor = lofty::flac::FlacFile::read_from(
        &mut std::fs::File::open(&path).unwrap(),
        ParseOptions::new(),
    )
    .unwrap()
    .vorbis_comments()
    .unwrap()
    .vendor()
    .to_owned();
    assert_ne!(vendor, "");
    assert_eq!(inspect(&path).field(InfoField::Encoder), [vendor]);
}

#[test]
fn the_front_cover_comes_first_and_every_picture_is_described() {
    use lofty::config::WriteOptions;
    use lofty::file::{AudioFile as _, TaggedFileExt as _};
    use lofty::picture::{MimeType, Picture};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("same-song-128.mp3");
    std::fs::copy(sap_fixtures::path("audio/same-song-128.mp3"), &path).unwrap();
    let image = |name: &str| std::fs::read(sap_fixtures::path(&format!("images/{name}"))).unwrap();
    let mut file = lofty::read_from_path(&path).unwrap();
    let tag = file.primary_tag_mut().unwrap();
    for (data, kind, mime) in [
        (image("wide.jpg"), PictureType::CoverBack, MimeType::Jpeg),
        (image("cover.png"), PictureType::CoverFront, MimeType::Png),
        (b"not an image".to_vec(), PictureType::Artist, MimeType::Gif),
    ] {
        tag.push_picture(
            Picture::unchecked(data)
                .pic_type(kind)
                .mime_type(mime)
                .build(),
        );
    }
    file.save_to_path(&path, WriteOptions::default()).unwrap();

    let pictures = inspect(&path).pictures;
    let kinds: Vec<PictureKind> = pictures.iter().map(|picture| picture.kind).collect();
    assert_eq!(
        kinds,
        [
            PictureKind::FrontCover,
            PictureKind::BackCover,
            PictureKind::Artist
        ]
    );
    assert_eq!(pictures[0].format.as_deref(), Some("PNG"));
    assert_eq!(pictures[0].bytes, image("cover.png").len());
    assert!(pictures[0].dimensions.is_some());
    assert_eq!(pictures[1].format.as_deref(), Some("JPEG"));
    let (width, height) = pictures[1].dimensions.unwrap();
    assert!(width > height, "wide.jpg: {width}x{height}");
    assert_eq!(
        (pictures[2].format.as_deref(), pictures[2].dimensions),
        (Some("image/gif"), None),
        "not an image: the MIME type as written, no size"
    );
}

#[test]
fn files_that_cant_be_inspected() {
    let reader = TagReader::new();
    assert!(matches!(
        reader.inspect(Path::new("/nonexistent/song.flac")),
        Err(TagError::Io { .. })
    ));
    assert!(matches!(
        reader.inspect(&sap_fixtures::path("images/not-an-image.jpg")),
        Err(TagError::Unsupported { .. })
    ));
    let error =
        Inspector::inspect(&reader, &Locator::File("/nonexistent/song.flac".into())).unwrap_err();
    assert!(
        error
            .0
            .starts_with("couldn't read /nonexistent/song.flac: "),
        "the cause is said too: {error}"
    );
}

/// A copy of `fixture` in `dir`.
fn copy_of(dir: &Path, fixture: &str) -> PathBuf {
    let path = dir.join(fixture.rsplit('/').next().unwrap());
    std::fs::copy(sap_fixtures::path(fixture), &path).unwrap();
    path
}

/// The other items' keys and values: text joined with ` | `, binary as `<n bytes>`.
fn others(info: &FileInfo) -> Vec<(String, String)> {
    info.other
        .iter()
        .map(|item| {
            let value = match &item.value {
                OtherValue::Text(values) => values.join(" | "),
                OtherValue::Binary(Some(bytes)) => format!("<{bytes} bytes>"),
                OtherValue::Binary(None) => "<binary>".to_owned(),
            };
            (item.key.clone(), value)
        })
        .collect()
}

fn pair(key: &str, value: &str) -> (String, String) {
    (key.to_owned(), value.to_owned())
}

#[test]
fn other_id3v2_frames_are_listed_under_their_ids_or_descriptions() {
    use lofty::TextEncoding;
    use lofty::config::WriteOptions;
    use lofty::id3::v2::{
        CommentFrame, ExtendedTextFrame, Frame, FrameId, PrivateFrame, TextInformationFrame,
    };
    use lofty::tag::TagExt as _;

    let dir = tempfile::tempdir().unwrap();
    let path = copy_of(dir.path(), "audio/same-song-128.mp3");
    let mut file = MpegFile::read_from(
        &mut std::fs::File::open(&path).unwrap(),
        ParseOptions::new(),
    )
    .unwrap();
    let tag = file.id3v2_mut().unwrap();
    let utf8 = TextEncoding::UTF8;
    for frame in [
        Frame::UserText(ExtendedTextFrame::new(utf8, "CATALOG", "MCA-5811")),
        Frame::UserText(ExtendedTextFrame::new(utf8, "MusicBrainz Album Id", "ac37")),
        Frame::Comment(CommentFrame::new(utf8, *b"eng", "", "Remastered")),
        Frame::Comment(CommentFrame::new(utf8, *b"eng", "iTunNORM", " 00000A2B")),
        Frame::Text(TextInformationFrame::new(
            FrameId::Valid("TBPM".into()),
            utf8,
            "120",
        )),
        Frame::Private(PrivateFrame::new("com.example", vec![1, 2, 3])),
    ] {
        tag.insert(frame);
    }
    tag.save_to_path(&path, WriteOptions::default()).unwrap();

    let info = inspect(&path);
    assert_eq!(
        info.field(InfoField::Comment),
        ["Remastered"],
        "a described comment isn't the comment"
    );
    let others = others(&info);
    for expected in [
        pair("CATALOG", "MCA-5811"),
        pair("iTunNORM", "00000A2B"),
        pair("TBPM", "120"),
        pair("PRIV:com.example", "<3 bytes>"),
    ] {
        assert!(others.contains(&expected), "{expected:?} in {others:?}");
    }
    assert!(
        !others
            .iter()
            .any(|(key, _)| key == "MusicBrainz Album Id" || key == "COMM"),
        "what a row shows isn't repeated: {others:?}"
    );
}

#[test]
fn other_vorbis_comments_are_listed_by_name_with_every_value() {
    use lofty::config::WriteOptions;
    use lofty::file::AudioFile as _;

    let dir = tempfile::tempdir().unwrap();
    let path = copy_of(dir.path(), "audio/same-song.flac");
    let mut file = lofty::flac::FlacFile::read_from(
        &mut std::fs::File::open(&path).unwrap(),
        ParseOptions::new(),
    )
    .unwrap();
    let comments = file.vorbis_comments_mut().unwrap();
    comments.push("CATALOGNUMBER".to_owned(), "MCA-5811".to_owned());
    comments.push("MOOD".to_owned(), "Upbeat".to_owned());
    comments.push("MOOD".to_owned(), "Quirky".to_owned());
    comments.push("COMPOSER".to_owned(), "Danny Elfman".to_owned());
    file.save_to(
        &mut std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap(),
        WriteOptions::default(),
    )
    .unwrap();

    let info = inspect(&path);
    assert_eq!(
        others(&info),
        [
            pair("CATALOGNUMBER", "MCA-5811"),
            pair("MOOD", "Upbeat | Quirky")
        ],
        "in order, a key once, the composer a row of its own"
    );
    assert_eq!(info.field(InfoField::Composer), ["Danny Elfman"]);
}

#[test]
fn other_mp4_atoms_are_listed_by_name() {
    use lofty::config::WriteOptions;
    use lofty::file::AudioFile as _;
    use lofty::mp4::{Atom, AtomData, AtomIdent, DataType};

    let dir = tempfile::tempdir().unwrap();
    let path = copy_of(dir.path(), "audio/same-song-aac.m4a");
    let mut file = Mp4File::read_from(
        &mut std::fs::File::open(&path).unwrap(),
        ParseOptions::new(),
    )
    .unwrap();
    let ilst = file.ilst_mut().unwrap();
    let freeform = |name: &str| AtomIdent::Freeform {
        mean: "com.apple.iTunes".into(),
        name: name.to_owned().into(),
    };
    ilst.insert(Atom::new(
        freeform("iTunSMPB"),
        AtomData::UTF8(" 00000000 00000840".to_owned()),
    ));
    ilst.insert(Atom::new(
        freeform("MusicBrainz Album Id"),
        AtomData::UTF8("ac37".to_owned()),
    ));
    ilst.insert(Atom::new(
        AtomIdent::Fourcc(*b"tmpo"),
        AtomData::UnsignedInteger(120),
    ));
    ilst.insert(Atom::new(
        AtomIdent::Fourcc(*b"xtra"),
        AtomData::Unknown {
            code: DataType::Reserved,
            data: vec![0; 12],
        },
    ));
    file.save_to(
        &mut std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap(),
        WriteOptions::default(),
    )
    .unwrap();

    let others = others(&inspect(&path));
    for expected in [
        pair("iTunSMPB", "00000000 00000840"),
        pair("tmpo", "120"),
        pair("xtra", "<12 bytes>"),
    ] {
        assert!(others.contains(&expected), "{expected:?} in {others:?}");
    }
    assert!(
        !others.iter().any(|(key, _)| key.starts_with("MusicBrainz")),
        "{others:?}"
    );
}

#[test]
fn other_ape_items_are_listed_after_the_id3v2_ones() {
    use lofty::ape::{ApeItem, ApeTag};
    use lofty::config::WriteOptions;
    use lofty::tag::{ItemValue, TagExt as _};

    let dir = tempfile::tempdir().unwrap();
    let path = copy_of(dir.path(), "audio/same-song-128.mp3");
    let mut ape = ApeTag::new();
    for (key, value) in [
        ("Catalog", ItemValue::Text("MCA-5811".to_owned())),
        ("Blob", ItemValue::Binary(vec![0; 10])),
        ("Title", ItemValue::Text("Same Song".to_owned())),
    ] {
        ape.insert(ApeItem::new(key.to_owned(), value).unwrap());
    }
    ape.save_to_path(&path, WriteOptions::default()).unwrap();

    let info = inspect(&path);
    assert_eq!(
        info.tag_formats,
        [TagFormat::Id3v2(Some(4)), TagFormat::Ape]
    );
    assert_eq!(
        others(&info),
        [pair("Catalog", "MCA-5811"), pair("Blob", "<10 bytes>")]
    );
}

/// A copy of `fixture` in `dir` named `name`, changed by `edit` as its lofty type `F` and saved
/// with `options`.
fn edited<F: lofty::file::AudioFile>(
    dir: &Path,
    fixture: &str,
    name: &str,
    edit: impl FnOnce(&mut F),
    options: lofty::config::WriteOptions,
) -> PathBuf {
    let path = dir.join(name);
    std::fs::copy(sap_fixtures::path(fixture), &path).unwrap();
    let mut file = F::read_from(&mut File::open(&path).unwrap(), ParseOptions::new()).unwrap();
    edit(&mut file);
    file.save_to(
        &mut std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap(),
        options,
    )
    .unwrap();
    path
}

/// An ID3v2 `TXXX` frame.
fn user_text(description: &str, content: &str) -> lofty::id3::v2::Frame<'static> {
    use lofty::id3::v2::{ExtendedTextFrame, Frame};
    Frame::UserText(ExtendedTextFrame::new(
        lofty::TextEncoding::UTF8,
        description.to_owned(),
        content.to_owned(),
    ))
}

/// The paths of copies of the fixtures with `edition` in each format's edition tag, named after
/// what they test.
fn with_edition(dir: &Path, edition: &str) -> Vec<PathBuf> {
    use lofty::config::WriteOptions;
    use lofty::mp4::{Atom, AtomData, AtomIdent};
    use lofty::ogg::{OpusFile, VorbisFile};

    let default = WriteOptions::default;
    let id3v2 = |file: &mut MpegFile| {
        file.id3v2_mut()
            .unwrap()
            .insert(user_text("EDITION", edition));
    };
    vec![
        edited(
            dir,
            "audio/same-song.flac",
            "vorbis.flac",
            |file: &mut FlacFile| {
                let comments = file.vorbis_comments_mut().unwrap();
                comments.push("EDITION".to_owned(), edition.to_owned());
            },
            default(),
        ),
        edited(
            dir,
            "audio/same-song.ogg",
            "lowercase.ogg",
            |file: &mut VorbisFile| {
                let comments = file.vorbis_comments_mut();
                comments.push("edition".to_owned(), format!("  {edition} "));
            },
            default(),
        ),
        edited(
            dir,
            "audio/same-song.opus",
            "opus.opus",
            |file: &mut OpusFile| {
                let comments = file.vorbis_comments_mut();
                comments.push("Edition".to_owned(), edition.to_owned());
            },
            default(),
        ),
        edited(
            dir,
            "audio/same-song-aac.m4a",
            "freeform.m4a",
            |file: &mut Mp4File| {
                file.ilst_mut().unwrap().insert(Atom::new(
                    AtomIdent::Freeform {
                        mean: "com.apple.iTunes".into(),
                        name: "EDITION".into(),
                    },
                    AtomData::UTF8(edition.to_owned()),
                ));
            },
            default(),
        ),
        edited(
            dir,
            "audio/same-song-128.mp3",
            "id3v24.mp3",
            id3v2,
            default(),
        ),
        edited(
            dir,
            "audio/same-song-128.mp3",
            "id3v23.mp3",
            id3v2,
            default().use_id3v23(true),
        ),
    ]
}

#[test]
fn the_edition_is_read_from_each_format() {
    let dir = tempfile::tempdir().unwrap();
    let paths = with_edition(dir.path(), "2015 Remaster");
    assert_eq!(
        inspect(paths.last().unwrap()).tag_formats[0],
        TagFormat::Id3v2(Some(3)),
        "the last copy's tag stayed ID3v2.3"
    );
    for path in paths {
        assert_eq!(
            read(path.to_str().unwrap()).edition.as_deref(),
            Some("2015 Remaster"),
            "{}",
            path.display()
        );
    }
    assert_eq!(read("audio/same-song.flac").edition, None);
    assert_eq!(read("audio/no-tags.mp3").edition, None);
}

#[test]
fn the_edition_is_the_first_value_of_the_first_tag_with_one() {
    use lofty::ape::{ApeItem, ApeTag};
    use lofty::config::WriteOptions;
    use lofty::tag::{ItemValue, TagExt as _};

    let dir = tempfile::tempdir().unwrap();
    let edition_of = |path: &Path| read(path.to_str().unwrap()).edition;
    let id3v2 = |name: &str, content: &'static str| {
        edited(
            dir.path(),
            "audio/same-song-128.mp3",
            name,
            |file: &mut MpegFile| {
                file.id3v2_mut()
                    .unwrap()
                    .insert(user_text("EDITION", content));
            },
            WriteOptions::default(),
        )
    };
    let with_ape = |path: &Path, edition: &str| {
        let mut ape = ApeTag::new();
        ape.insert(
            ApeItem::new("Edition".to_owned(), ItemValue::Text(edition.to_owned())).unwrap(),
        );
        ape.save_to_path(path, WriteOptions::default()).unwrap();
    };

    let several = id3v2("several.mp3", "Deluxe Edition\0Expanded Edition");
    assert_eq!(edition_of(&several).as_deref(), Some("Deluxe Edition"));

    let both = id3v2("both.mp3", "2015 Remaster");
    with_ape(&both, "Deluxe Edition");
    assert_eq!(
        edition_of(&both).as_deref(),
        Some("2015 Remaster"),
        "the ID3v2 tag is read first"
    );

    let blank = id3v2("blank.mp3", "  ");
    assert_eq!(edition_of(&blank), None, "a blank edition is none");
    with_ape(&blank, "Deluxe Edition");
    assert_eq!(
        edition_of(&blank).as_deref(),
        Some("Deluxe Edition"),
        "a blank one leaves it to the next tag"
    );
}

#[test]
fn file_info_shows_the_edition_in_its_own_row() {
    let dir = tempfile::tempdir().unwrap();
    for path in with_edition(dir.path(), "Deluxe Edition") {
        let info = inspect(&path);
        assert_eq!(
            info.track.edition.as_deref(),
            Some("Deluxe Edition"),
            "{}",
            path.display()
        );
        let others = others(&info);
        assert!(
            !others
                .iter()
                .any(|(key, _)| key.eq_ignore_ascii_case("EDITION")),
            "{}: not among the other tags: {others:?}",
            path.display()
        );
    }
}
