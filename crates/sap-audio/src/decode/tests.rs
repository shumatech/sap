// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::sync::Mutex;

use sap_fixtures::{AudioFixture, Codec, Manifest};

use super::*;

/// Bytes in memory as a [`MediaStream`], seekable or not.
struct Memory {
    data: Cursor<Vec<u8>>,
    seekable: bool,
}

impl Read for Memory {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.data.read(buf)
    }
}

impl Seek for Memory {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        if self.seekable {
            self.data.seek(pos)
        } else {
            Err(io::Error::new(io::ErrorKind::Unsupported, "not seekable"))
        }
    }
}

impl MediaStream for Memory {
    fn is_seekable(&self) -> bool {
        self.seekable
    }

    fn byte_len(&self) -> Option<u64> {
        self.seekable.then(|| self.data.get_ref().len() as u64)
    }
}

/// Opens files from the fixtures directory, recording what was asked for.
#[derive(Default)]
struct Fixtures {
    opened: Mutex<Vec<Locator>>,
}

impl StreamOpener for Fixtures {
    fn open(&self, locator: &Locator) -> Result<Box<dyn MediaStream>, SourceError> {
        self.opened.lock().unwrap().push(locator.clone());
        let path = locator.as_path().unwrap();
        let data = fs::read(path).map_err(|error| SourceError::Item {
            location: locator.to_string(),
            source: Box::new(error),
        })?;
        Ok(Box::new(Memory {
            data: Cursor::new(data),
            seekable: true,
        }))
    }
}

/// The fixtures this build can decode.
fn fixtures() -> Vec<AudioFixture> {
    Manifest::load()
        .unwrap()
        .audio
        .into_iter()
        .filter(|fixture| cfg!(feature = "opus") || fixture.codec != Codec::Opus)
        .collect()
}

fn extension(path: &str) -> Option<&str> {
    Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
}

fn decoder(bytes: Vec<u8>, path: &str, seekable: bool) -> Result<TrackDecoder, DecodeError> {
    let stream = Memory {
        data: Cursor::new(bytes),
        seekable,
    };
    TrackDecoder::from_stream(Box::new(stream), extension(path))
}

fn open(fixture: &AudioFixture) -> TrackDecoder {
    let bytes = fs::read(sap_fixtures::path(&fixture.path)).unwrap();
    decoder(bytes, &fixture.path, true).unwrap()
}

/// Every remaining sample, checking that the blocks follow on from each other.
fn decode_rest(decoder: &mut TrackDecoder) -> Vec<f32> {
    let mut samples = Vec::new();
    let mut next = decoder.position();
    let mut format = decoder.format();
    while let Some(block) = decoder.next_block().unwrap() {
        assert_eq!(block.start, next, "blocks are contiguous");
        next += block.frames() as u64;
        format = block.format;
        samples.extend_from_slice(block.samples);
    }
    assert_eq!(decoder.position(), next);
    assert_eq!(decoder.format(), format);
    assert!(
        decoder.next_block().unwrap().is_none(),
        "the end stays the end"
    );
    samples
}

/// The encoder delay of the AAC fixtures, which their edit lists record (one packet from ffmpeg's
/// encoder).
const AAC_DELAY: u64 = 1024;

/// The largest packet in frames among the fixtures' lossy codecs (an MP3 frame).
const PACKET: u64 = 1152;

#[test]
fn every_fixture_decodes_to_its_length() {
    for fixture in fixtures() {
        let path = &fixture.path;
        let mut decoder = open(&fixture);
        assert_eq!(
            decoder.format(),
            AudioFormat {
                sample_rate: fixture.sample_rate,
                channels: fixture.channels
            },
            "{path}"
        );
        let samples = decode_rest(&mut decoder);
        let frames = (samples.len() / usize::from(fixture.channels)) as u64;
        if let Some(exact) = fixture.frames {
            assert_eq!(frames, exact, "{path}: lossless is exact");
        } else {
            let expected = fixture.duration_ms * u64::from(fixture.sample_rate) / 1000;
            if fixture.codec == Codec::Aac {
                assert_eq!(
                    frames, expected,
                    "{path}: the delay and padding are trimmed"
                );
            } else {
                assert!(
                    frames.abs_diff(expected) <= PACKET,
                    "{path}: {frames} frames, expected about {expected}"
                );
            }
        }
        assert_eq!(
            decoder.frames(),
            Some(frames),
            "{path}: the recorded length"
        );
        assert!(
            samples.iter().any(|sample| sample.abs() > 0.05),
            "{path}: there's sound"
        );
        assert!(samples.iter().all(|sample| sample.abs() <= 1.0), "{path}");
    }
}

/// The AAC fixture: 44,100 frames of stereo, with ffmpeg's 1,024-frame delay in its edit list.
const AAC: &str = "audio/same-song-aac.m4a";

/// Where the (only) box of `kind` starts in an MP4 file.
fn find_box(bytes: &[u8], kind: &[u8]) -> usize {
    bytes.windows(4).position(|window| window == kind).unwrap() - 4
}

fn box_size(bytes: &[u8], at: usize) -> usize {
    u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

/// The MP4 file with its edit list starting at 0, as a remuxed file's does.
fn without_delay(mut bytes: Vec<u8>) -> Vec<u8> {
    let media_time = find_box(&bytes, b"elst") + 20;
    assert_eq!(bytes[media_time..media_time + 4], 1024u32.to_be_bytes());
    bytes[media_time..media_time + 4].copy_from_slice(&[0; 4]);
    bytes
}

/// The MP4 file with an `iTunSMPB` tag of `value` added to its `ilst`. Its `moov` is last, so no
/// chunk offsets move: only the sizes of the boxes that hold the tag change.
fn with_itunsmpb(mut bytes: Vec<u8>, value: &str) -> Vec<u8> {
    let full = |kind: &[u8], body: &[u8]| {
        let size = u32::try_from(12 + body.len()).unwrap();
        [&size.to_be_bytes()[..], kind, &[0; 4], body].concat()
    };
    let mut data = full(b"data", &[&[0, 0, 0, 0][..], value.as_bytes()].concat());
    // `data`'s flags are its type: 1, UTF-8.
    data[11] = 1;
    let children = [
        full(b"mean", b"com.apple.iTunes"),
        full(b"name", b"iTunSMPB"),
        data,
    ]
    .concat();
    let size = u32::try_from(8 + children.len()).unwrap();
    let tag = [&size.to_be_bytes()[..], b"----", &children].concat();

    let moov = find_box(&bytes, b"moov");
    assert_eq!(moov + box_size(&bytes, moov), bytes.len(), "moov is last");
    let ilst = find_box(&bytes, b"ilst");
    let end = ilst + box_size(&bytes, ilst);
    bytes.splice(end..end, tag.iter().copied());
    for kind in [b"moov", b"udta", b"meta", b"ilst"] {
        let at = find_box(&bytes, kind);
        let size = u32::try_from(box_size(&bytes, at) + tag.len()).unwrap();
        bytes[at..at + 4].copy_from_slice(&size.to_be_bytes());
    }
    bytes
}

/// Every frame of `bytes`, an AAC file, and the length the decoder gives it.
fn decode_aac(bytes: Vec<u8>) -> (Vec<f32>, Option<u64>) {
    let mut decoder = decoder(bytes, AAC, true).unwrap();
    let frames = decoder.frames();
    (decode_rest(&mut decoder), frames)
}

#[test]
fn aac_starts_after_its_encoder_delay() {
    let bytes = fs::read(sap_fixtures::path(AAC)).unwrap();
    let (trimmed, frames) = decode_aac(bytes.clone());
    assert_eq!(frames, Some(44_100));
    assert_eq!(trimmed.len(), 2 * 44_100);

    let (whole, frames) = decode_aac(without_delay(bytes));
    assert_eq!(
        frames,
        Some(44_100 + AAC_DELAY),
        "a file that records no delay plays it"
    );
    assert_eq!(whole.len(), 2 * (44_100 + 1024));
    assert_eq!(
        trimmed[..],
        whole[2 * 1024..],
        "what's dropped is the delay"
    );
}

#[test]
fn itunsmpb_records_the_delay_when_the_edit_list_doesnt() {
    let bytes = fs::read(sap_fixtures::path(AAC)).unwrap();
    let (trimmed, _) = decode_aac(bytes.clone());
    // 1,024 frames of delay, 956 of padding, 44,100 of audio.
    let tagged = with_itunsmpb(
        without_delay(bytes.clone()),
        " 00000000 00000400 000003BC 000000000000AC44 00000000 00000000",
    );
    assert_eq!(decode_aac(tagged), (trimmed.clone(), Some(44_100)));

    // Its length is where decoding stops.
    let shorter = with_itunsmpb(
        without_delay(bytes.clone()),
        " 00000000 00000400 000003BC 0000000000009C40",
    );
    assert_eq!(
        decode_aac(shorter),
        (trimmed[..2 * 40_000].to_vec(), Some(40_000))
    );

    // An edit list that records the delay is what counts.
    let both = with_itunsmpb(bytes, " 00000000 00000840 00000000 000000000000AC44");
    assert_eq!(decode_aac(both), (trimmed, Some(44_100)));
}

#[test]
fn seeking_lands_on_the_frame_asked_for() {
    for fixture in fixtures() {
        let path = &fixture.path;
        let channels = usize::from(fixture.channels);
        let mut straight = open(&fixture);
        let whole = decode_rest(&mut straight);
        let total = straight
            .frames()
            .unwrap()
            .min((whole.len() / channels) as u64);
        for target in [0, 1000, total / 2 + 37, total - 100] {
            let mut decoder = open(&fixture);
            assert_eq!(decoder.seek(target).unwrap(), target, "{path} to {target}");
            assert_eq!(decoder.position(), target);
            let samples = decode_rest(&mut decoder);
            let start = usize::try_from(target).unwrap() * channels;
            let expected = &whole[start..];
            assert_eq!(samples.len(), expected.len(), "{path} from {target}");
            // Lossless decoding after a seek is identical. A lossy decoder's state differs
            // slightly after a reset, even after the preroll.
            let tolerance = if fixture.codec.is_lossless() {
                0.0
            } else {
                0.01
            };
            let worst = samples
                .iter()
                .zip(expected)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(worst <= tolerance, "{path} from {target}: off by {worst}");
        }
    }
}

#[test]
fn seeking_back_after_the_end() {
    for fixture in fixtures() {
        let path = &fixture.path;
        let mut decoder = open(&fixture);
        let whole = decode_rest(&mut decoder);
        // The engine decodes ahead, so the decoder is often at the end of a track that's still
        // playing when a seek comes.
        assert_eq!(decoder.seek(1000).unwrap(), 1000, "{path}");
        let channels = usize::from(fixture.channels);
        assert_eq!(
            decode_rest(&mut decoder).len(),
            whole.len() - 1000 * channels
        );
        assert_eq!(decoder.seek(0).unwrap(), 0, "{path}");
        let again = decode_rest(&mut decoder);
        assert_eq!(again.len(), whole.len(), "{path}");
        if fixture.codec.is_lossless() {
            assert_eq!(again, whole, "{path}");
        }
    }
}

#[test]
fn seeking_past_the_end_ends_the_track() {
    let manifest = Manifest::load().unwrap();
    let fixture = manifest.audio("audio/same-song-128.mp3").unwrap();
    let mut decoder = open(fixture);
    assert_eq!(decoder.seek(1_000_000).unwrap(), 44_100);
    assert_eq!(decoder.position(), 44_100);
    assert!(decoder.next_block().unwrap().is_none());
}

#[test]
fn a_stream_that_cant_seek_plays_but_doesnt_seek() {
    for path in [
        "audio/same-song.flac",
        "audio/same-song-128.mp3",
        "audio/same-song.ogg",
    ] {
        let bytes = fs::read(sap_fixtures::path(path)).unwrap();
        let mut decoder = decoder(bytes, path, false).unwrap();
        assert!(!decoder.is_seekable());
        assert!(matches!(decoder.seek(100), Err(DecodeError::NotSeekable)));
        let frames = decode_rest(&mut decoder).len() / 2;
        assert_eq!(frames, 44_100, "{path}");
    }
}

#[test]
fn tracks_are_opened_through_the_stream_opener() {
    let opener = Fixtures::default();
    // The content decides the format, not the extension: this is FLAC.
    let misnamed = Locator::File(sap_fixtures::path("audio/misnamed.mp3"));
    let mut decoder = TrackDecoder::open(&opener, &misnamed).unwrap();
    assert_eq!(decode_rest(&mut decoder).len(), 44_100 * 2);
    assert_eq!(*opener.opened.lock().unwrap(), [misnamed]);

    let gone = Locator::File(sap_fixtures::path("audio/gone.flac"));
    assert!(matches!(
        TrackDecoder::open(&opener, &gone),
        Err(DecodeError::Open(SourceError::Item { .. }))
    ));
}

#[test]
fn what_isnt_audio_is_refused() {
    for (bytes, path) in [
        (Vec::new(), "empty.flac"),
        (b"not audio at all, just some text".repeat(100), "text.mp3"),
        (
            fs::read(sap_fixtures::path("images/cover.jpg")).unwrap(),
            "cover.jpg",
        ),
    ] {
        let result = decoder(bytes, path, true);
        assert!(
            matches!(
                result,
                Err(DecodeError::Unsupported(_) | DecodeError::NoAudio)
            ),
            "{path}: {result:?}"
        );
    }
}

#[test]
fn a_truncated_file_plays_what_it_has_or_is_refused() {
    for fixture in fixtures() {
        let path = &fixture.path;
        let mut bytes = fs::read(sap_fixtures::path(path)).unwrap();
        // Cut into the audio, past any leading tags and art.
        bytes.truncate(bytes.len() * 3 / 4);
        // Formats made of small independent frames play up to the cut. The others may be
        // refused: MP4 keeps its index at the end, symphonia's AIFF reader walks every chunk
        // first, and these short Ogg files are a single page.
        let plays = matches!(fixture.codec, Codec::Flac | Codec::Mp3 | Codec::Wav);
        let mut decoder = match decoder(bytes, path, true) {
            Ok(decoder) => decoder,
            Err(error) => {
                assert!(!plays, "{path}: {error:?}");
                continue;
            }
        };
        let mut frames = 0;
        loop {
            match decoder.next_block() {
                Ok(Some(block)) => frames += block.frames(),
                Ok(None) => break,
                Err(error) => panic!("{path}: {error:?}"),
            }
        }
        assert!(frames > 0 || !plays, "{path}");
    }
}

/// A fixed sequence of noise bytes (a linear congruential generator), so failures repeat.
fn noise(seed: u32, len: usize) -> Vec<u8> {
    let mut state = seed;
    (0..len)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            state.to_be_bytes()[0]
        })
        .collect()
}

#[test]
fn damaged_audio_is_an_error_or_a_dropout_never_a_panic() {
    for fixture in fixtures() {
        let path = &fixture.path;
        let original = fs::read(sap_fixtures::path(path)).unwrap();
        for seed in 0..8 {
            let mut bytes = original.clone();
            // Overwrite a stretch of the second half, where the audio is.
            let len = bytes.len() / 10;
            let start = bytes.len() / 2 + (seed as usize) * len / 8;
            let end = (start + len).min(bytes.len());
            bytes[start..end].copy_from_slice(&noise(seed, end - start));
            let Ok(mut decoder) = decoder(bytes, path, true) else {
                continue;
            };
            let _ = decoder.seek(100);
            while let Ok(Some(block)) = decoder.next_block() {
                assert!(
                    block.samples.iter().all(|sample| sample.is_finite()),
                    "{path}"
                );
            }
        }
    }
}

#[test]
fn timelines_convert_frames_and_timestamps() {
    let samples = Timeline {
        time_base: TimeBase::try_from_recip(44_100),
        sample_rate: 44_100,
        skew: 0,
    };
    assert_eq!(samples.timestamp(1000, 0), Some(Timestamp::new(1000)));
    assert_eq!(samples.frame(Timestamp::new(-1105)), -1105);

    // Milliseconds, as Matroska counts.
    let millis = Timeline {
        time_base: TimeBase::try_new(1, 1000),
        sample_rate: 48_000,
        skew: 0,
    };
    assert_eq!(millis.timestamp(48_000, 0), Some(Timestamp::new(1000)));
    assert_eq!(millis.frame(Timestamp::new(500)), 24_000);

    // Opus timestamps count the pre-skip.
    let opus = Timeline {
        time_base: TimeBase::try_from_recip(48_000),
        sample_rate: 48_000,
        skew: 312,
    };
    assert_eq!(opus.timestamp(0, 0), Some(Timestamp::new(312)));
    assert_eq!(
        opus.timestamp(0, 100),
        Some(Timestamp::new(212)),
        "a preroll reaches into the pre-skip"
    );
    assert_eq!(
        opus.timestamp(50, 1000),
        Some(Timestamp::new(0)),
        "but not before it"
    );
    assert_eq!(opus.frame(Timestamp::new(0)), -312);
    assert_eq!(opus.timestamp(u64::MAX, 0), None);
}

/// The audio files under `dir`, sorted.
fn audio_files(dir: &Path, files: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            audio_files(&path, files);
        } else if sap_fixtures::is_audio_file(&path) {
            files.push(path);
        }
    }
    files.sort();
}

#[test]
#[ignore = "needs the sample library (cargo xtask sample-library)"]
fn the_sample_library_decodes_and_seeks() {
    let testdata = sap_fixtures::testdata_dir();
    let mut files = Vec::new();
    // `scale` is thousands of copies of the same few files.
    for tree in ["music", "formats", "tags", "overlap", "art"] {
        audio_files(&testdata.join(tree), &mut files);
    }
    assert_ne!(files.len(), 0);
    let opener = Fixtures::default();
    for path in files {
        let locator = Locator::File(path.clone());
        let name = path.display();
        let mut decoder = TrackDecoder::open(&opener, &locator)
            .unwrap_or_else(|error| panic!("{name}: {error:?}"));
        let frames = decode_rest(&mut decoder).len() / usize::from(decoder.format().channels);
        assert!(frames > 0, "{name}");
        assert_eq!(decoder.frames(), Some(frames as u64), "{name}");
        let middle = frames as u64 / 2;
        assert_eq!(decoder.seek(middle).unwrap(), middle, "{name}");
        let rest = decode_rest(&mut decoder).len() / usize::from(decoder.format().channels);
        assert_eq!(rest as u64, frames as u64 - middle, "{name}");
    }
}
