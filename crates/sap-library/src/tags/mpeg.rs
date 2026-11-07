// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Whether an MP3 is constant or variable bitrate, from the header in its first frame. lofty reads
//! that header for the duration but doesn't say which kind it found.

use std::io::{self, Read, Seek, SeekFrom};

use sap_core::model::BitrateMode;

/// How far past the ID3v2 tags to look for the first frame.
const SCAN_LIMIT: usize = 64 * 1024;

/// How much is read at a time while looking for it: the first frame normally starts right after
/// the tags, and reading less matters on a network mount.
const CHUNK: u64 = 4 * 1024;

/// Bytes needed from the start of a frame to see its Xing, Info or VBRI header.
const HEADER_BYTES: usize = 4 + 32 + 4;

/// What the first frame says about the bitrate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Bitrate {
    /// `Xing` or `VBRI` is variable, and `Info` (LAME's header for constant bitrate) or no header
    /// at all is constant. [`BitrateMode::Unknown`] when no frame is found.
    pub(super) mode: BitrateMode,
    /// For constant bitrate Layer III, the frame's bitrate: exact, where an average over the file
    /// size is a few kbps off.
    pub(super) constant_kbps: Option<u32>,
}

/// The bitrate from the first frame. Reads from the start of `reader` and leaves it at an
/// unspecified position.
pub(super) fn bitrate(reader: &mut (impl Read + Seek)) -> io::Result<Bitrate> {
    let mut start = 0;
    loop {
        reader.seek(SeekFrom::Start(start))?;
        let mut header = [0; 10];
        if !read_exactly(reader, &mut header)? || &header[..3] != b"ID3" {
            break;
        }
        let size = header[6..]
            .iter()
            .fold(0_u64, |size, &byte| (size << 7) | u64::from(byte & 0x7F));
        let footer = if header[5] & 0x10 == 0 { 0 } else { 10 };
        start += 10 + size + footer;
    }
    reader.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    loop {
        let before = bytes.len();
        reader.by_ref().take(CHUNK).read_to_end(&mut bytes)?;
        let found =
            first_frame(&bytes).is_some_and(|frame| bytes.len() >= frame.offset + HEADER_BYTES);
        if found || bytes.len() == before || bytes.len() >= SCAN_LIMIT {
            break;
        }
    }
    Ok(bitrate_in(&bytes))
}

/// Fills `buffer`, or returns `false` at the end of the file.
fn read_exactly(reader: &mut impl Read, buffer: &mut [u8]) -> io::Result<bool> {
    match reader.read_exact(buffer) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(error),
    }
}

/// Layer III bitrates in kbit/s by the header's index, for MPEG-1 and for MPEG-2 and 2.5. Index 0
/// is free format.
const LAYER3_KBPS: [[u32; 15]; 2] = [
    [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ],
    [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
];

/// The bitrate of the first frame in `bytes`.
fn bitrate_in(bytes: &[u8]) -> Bitrate {
    let Some(frame) = first_frame(bytes) else {
        return Bitrate {
            mode: BitrateMode::Unknown,
            constant_kbps: None,
        };
    };
    // The Xing or Info header follows the Layer III side information, whose size depends on the
    // MPEG version and whether the frame is mono. VBRI is always 32 bytes in.
    let side_info = match (frame.mpeg1, frame.mono) {
        (true, false) => 32,
        (true, true) | (false, false) => 17,
        (false, true) => 9,
    };
    let id_at = |offset: usize| bytes.get(frame.offset + 4 + offset..frame.offset + 8 + offset);
    let mode = match (id_at(side_info), id_at(32)) {
        (Some(b"Xing"), _) | (_, Some(b"VBRI")) => BitrateMode::Variable,
        _ => BitrateMode::Constant,
    };
    let kbps = LAYER3_KBPS[usize::from(!frame.mpeg1)][usize::from(frame.bitrate_index)];
    Bitrate {
        mode,
        constant_kbps: (mode == BitrateMode::Constant && frame.layer3 && kbps > 0).then_some(kbps),
    }
}

/// Where a frame starts, and the header fields that matter here.
struct Frame {
    offset: usize,
    mpeg1: bool,
    layer3: bool,
    bitrate_index: u8,
    mono: bool,
}

/// The first valid frame header in `bytes`: an 11-bit sync, then a version, layer, bitrate and
/// sample rate that aren't reserved values.
fn first_frame(bytes: &[u8]) -> Option<Frame> {
    bytes.windows(4).enumerate().find_map(|(offset, header)| {
        let sync = header[0] == 0xFF && header[1] & 0xE0 == 0xE0;
        let version = (header[1] >> 3) & 0b11;
        let layer = (header[1] >> 1) & 0b11;
        let bitrate = header[2] >> 4;
        let sample_rate = (header[2] >> 2) & 0b11;
        let valid = sync && version != 0b01 && layer != 0 && bitrate != 0xF && sample_rate != 0b11;
        valid.then(|| Frame {
            offset,
            mpeg1: version == 0b11,
            layer3: layer == 0b01,
            bitrate_index: bitrate,
            mono: header[3] >> 6 == 0b11,
        })
    })
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    /// MPEG-1 Layer III, 128 kbps, 44.1 kHz, stereo.
    const STEREO: [u8; 4] = [0xFF, 0xFB, 0x90, 0x00];
    /// The same, mono.
    const MONO: [u8; 4] = [0xFF, 0xFB, 0x90, 0xC0];
    /// MPEG-2 Layer III, 64 kbps, 22.05 kHz, stereo.
    const MPEG2: [u8; 4] = [0xFF, 0xF3, 0x80, 0x00];

    /// A frame header followed by `id` at `offset` bytes past it.
    fn frame(header: [u8; 4], offset: usize, id: &[u8]) -> Vec<u8> {
        let mut bytes = header.to_vec();
        bytes.resize(4 + offset, 0);
        bytes.extend_from_slice(id);
        bytes.resize(bytes.len() + 100, 0);
        bytes
    }

    fn mode(bytes: Vec<u8>) -> BitrateMode {
        bitrate(&mut Cursor::new(bytes)).unwrap().mode
    }

    fn kbps(bytes: Vec<u8>) -> Option<u32> {
        bitrate(&mut Cursor::new(bytes)).unwrap().constant_kbps
    }

    #[test]
    fn headers_decide_the_mode() {
        assert_eq!(mode(frame(STEREO, 32, b"Xing")), BitrateMode::Variable);
        assert_eq!(mode(frame(STEREO, 32, b"Info")), BitrateMode::Constant);
        assert_eq!(mode(frame(STEREO, 32, b"VBRI")), BitrateMode::Variable);
        assert_eq!(mode(frame(MONO, 17, b"Xing")), BitrateMode::Variable);
        assert_eq!(mode(frame(MPEG2, 17, b"Xing")), BitrateMode::Variable);
        assert_eq!(mode(frame(STEREO, 17, b"Xing")), BitrateMode::Constant);
        assert_eq!(mode(frame(STEREO, 0, b"")), BitrateMode::Constant);
    }

    #[test]
    fn constant_bitrates_come_from_the_frame_header() {
        assert_eq!(kbps(frame(STEREO, 32, b"Info")), Some(128));
        assert_eq!(kbps(frame(MPEG2, 17, b"")), Some(64));
        assert_eq!(
            kbps(frame([0xFF, 0xFB, 0xE0, 0x00], 32, b"Info")),
            Some(320)
        );
        assert_eq!(kbps(frame(STEREO, 32, b"Xing")), None, "variable");
        assert_eq!(
            kbps(frame([0xFF, 0xFB, 0x00, 0x00], 0, b"")),
            None,
            "free format"
        );
        assert_eq!(
            kbps(frame([0xFF, 0xFD, 0x90, 0x00], 0, b"")),
            None,
            "layer II"
        );
    }

    #[test]
    fn id3v2_tags_and_junk_are_skipped() {
        // A tag whose syncsafe size (0x0101 = 129 bytes) hides a fake frame with a Xing header.
        let mut bytes = b"ID3\x04\x00\x00\x00\x00\x01\x01".to_vec();
        let mut body = frame(STEREO, 32, b"Xing");
        body.resize(129, 0);
        bytes.extend_from_slice(&body);
        bytes.extend_from_slice(b"junk");
        bytes.extend_from_slice(&frame(STEREO, 32, b"Info"));
        assert_eq!(mode(bytes), BitrateMode::Constant);
    }

    #[test]
    fn frames_after_more_than_one_chunk_of_junk_are_found() {
        let mut bytes = vec![0; 10_000];
        bytes.extend_from_slice(&frame(STEREO, 32, b"Xing"));
        assert_eq!(mode(bytes), BitrateMode::Variable);
        let mut beyond = vec![0; SCAN_LIMIT + 10];
        beyond.extend_from_slice(&frame(STEREO, 32, b"Xing"));
        assert_eq!(mode(beyond), BitrateMode::Unknown, "past the limit");
    }

    #[test]
    fn no_frame_is_unknown() {
        assert_eq!(mode(Vec::new()), BitrateMode::Unknown);
        assert_eq!(mode(b"not an mp3 at all".to_vec()), BitrateMode::Unknown);
        assert_eq!(mode(vec![0xFF, 0xFF, 0xFF, 0xFF]), BitrateMode::Unknown);
    }
}
