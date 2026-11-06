// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! A minimal ID3v2.4 writer, so thousands of tiny tagged MP3 files can be made without running
//! ffmpeg thousands of times.

use anyhow::{Result, ensure};

/// ID3 sizes are 28-bit "syncsafe" integers: seven bits per byte, high bit clear.
const MAX_SIZE: usize = (1 << 28) - 1;

/// Builds an ID3v2.4 tag holding UTF-8 text frames, such as `("TIT2", "Title")`.
pub(crate) fn tag(frames: &[(&str, &str)]) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    for (id, text) in frames {
        ensure!(
            id.len() == 4
                && id
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()),
            "invalid frame ID {id:?}"
        );
        body.extend_from_slice(id.as_bytes());
        // One byte for the text encoding, then the text.
        body.extend_from_slice(&syncsafe(1 + text.len())?);
        body.extend_from_slice(&[0, 0]); // frame flags
        body.push(3); // UTF-8
        body.extend_from_slice(text.as_bytes());
    }
    let mut tag = b"ID3\x04\x00\x00".to_vec(); // version 2.4.0, no flags
    tag.extend_from_slice(&syncsafe(body.len())?);
    tag.extend(body);
    Ok(tag)
}

fn syncsafe(size: usize) -> Result<[u8; 4]> {
    ensure!(size <= MAX_SIZE, "ID3 size {size} is too large");
    let mask = |shift: u32| u8::try_from((size >> shift) & 0x7f).unwrap_or(0);
    Ok([mask(21), mask(14), mask(7), mask(0)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn syncsafe_uses_seven_bits_per_byte() {
        assert_eq!(syncsafe(0).unwrap(), [0, 0, 0, 0]);
        assert_eq!(syncsafe(0x7f).unwrap(), [0, 0, 0, 0x7f]);
        assert_eq!(syncsafe(0x80).unwrap(), [0, 0, 1, 0]);
        assert_eq!(syncsafe(MAX_SIZE).unwrap(), [0x7f; 4]);
        assert!(syncsafe(MAX_SIZE + 1).is_err());
    }

    #[test]
    fn writes_a_header_and_utf8_text_frames() {
        let tag = tag(&[("TIT2", "Hé")]).unwrap();
        let mut expected = b"ID3\x04\x00\x00\x00\x00\x00\x0e".to_vec();
        expected.extend_from_slice(b"TIT2\x00\x00\x00\x04\x00\x00\x03H\xc3\xa9");
        assert_eq!(tag, expected);
    }

    #[test]
    fn an_empty_tag_is_just_a_header() {
        assert_eq!(tag(&[]).unwrap(), b"ID3\x04\x00\x00\x00\x00\x00\x00");
    }

    #[test]
    fn rejects_malformed_frame_ids() {
        for id in ["TIT", "tit2", "TIT22", "TI 2"] {
            assert!(tag(&[(id, "x")]).is_err(), "{id}");
        }
    }
}
