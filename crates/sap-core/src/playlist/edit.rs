// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Deleting one entry from a playlist file's bytes (DESIGN.md §3.8 *Deleting a line*): an M3U's
//! track, or a filter playlist's filter. Only that entry's lines go; every other byte stays as
//! it was, the header, comments, line ends and a legacy `.m3u`'s encoding included.

use std::path::Path;

use super::{M3uEntry, decode, parse_extinf, target};

/// A file's lines, each with its line end, and whether the file is UTF-8 (else Windows-1252).
struct Lines<'a> {
    pieces: Vec<&'a [u8]>,
    utf8: bool,
}

impl<'a> Lines<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        let body = bytes.strip_prefix(decode::BOM).unwrap_or(bytes);
        Self {
            pieces: bytes.split_inclusive(|&byte| byte == b'\n').collect(),
            utf8: std::str::from_utf8(body).is_ok(),
        }
    }

    /// Line `index`'s text (counting from 0), without its line end, a byte-order mark or
    /// spaces at the ends.
    fn text(&self, index: usize) -> String {
        let mut piece = self.pieces[index];
        if index == 0 {
            piece = piece.strip_prefix(decode::BOM).unwrap_or(piece);
        }
        let piece = piece.strip_suffix(b"\n").unwrap_or(piece);
        let piece = piece.strip_suffix(b"\r").unwrap_or(piece);
        let text = if self.utf8 {
            String::from_utf8_lossy(piece).into_owned()
        } else {
            decode::text(piece)
        };
        text.trim().to_owned()
    }

    /// The file without the lines `cut` (indices counting from 0). A byte-order mark on a line
    /// that goes stays at the start.
    fn without(&self, cut: &[usize]) -> Vec<u8> {
        let mut out = Vec::new();
        for (index, piece) in self.pieces.iter().enumerate() {
            if !cut.contains(&index) {
                out.extend_from_slice(piece);
            } else if index == 0 && piece.starts_with(decode::BOM) {
                out.extend_from_slice(decode::BOM);
            }
        }
        out
    }
}

/// An M3U file's contents without its entry `index` (counting from 0, as
/// [`read`](super::read) gives them): its path line and the `#EXTINF` line it took its title
/// and length from. `None` when that entry isn't `was` (the file changed since it was read).
/// `dir` is the playlist's directory, as for `read`.
#[must_use]
pub fn remove_entry(bytes: &[u8], index: usize, was: &M3uEntry, dir: &Path) -> Option<Vec<u8>> {
    let lines = Lines::new(bytes);
    let mut entry = 0;
    let mut info: Option<usize> = None;
    for at in 0..lines.pieces.len() {
        let text = lines.text(at);
        if text.is_empty() {
            continue;
        }
        if text.starts_with("#EXTINF:") {
            info = Some(at);
            continue;
        }
        if text.starts_with('#') {
            continue;
        }
        let extinf = info.take();
        if entry == index {
            let (duration, title) = extinf
                .map(|line| parse_extinf(&lines.text(line)["#EXTINF:".len()..]))
                .unwrap_or_default();
            let found = M3uEntry {
                target: target(&text, dir),
                title,
                duration,
            };
            if found != *was {
                return None;
            }
            let cut: Vec<usize> = extinf.into_iter().chain([at]).collect();
            return Some(lines.without(&cut));
        }
        entry += 1;
    }
    None
}

/// A filter playlist file's contents without its line `line` (counting from 1, as
/// [`FilterLine::line`](super::FilterLine::line) does). `None` when that line isn't a filter
/// reading `was`.
#[must_use]
pub fn remove_filter_line(bytes: &[u8], line: usize, was: &str) -> Option<Vec<u8>> {
    let lines = Lines::new(bytes);
    let at = line.checked_sub(1).filter(|&at| at < lines.pieces.len())?;
    let text = lines.text(at);
    (!text.is_empty() && !text.starts_with('#') && text == was.trim()).then(|| lines.without(&[at]))
}
