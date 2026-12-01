// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Playlist text: UTF-8, or Windows-1252 for legacy `.m3u` files, and `file://` URIs.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::PathBuf;

/// The UTF-8 byte-order mark some editors put at the start of a file.
pub(crate) const BOM: &[u8] = b"\xEF\xBB\xBF";

/// Windows-1252's characters for 0x80–0x9F, where it differs from Latin-1. Undefined bytes map
/// to the matching C1 control, as browsers do.
const CP1252_HIGH: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}',
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ',
];

/// A file's lines, each with its line end: `\r\n`, `\n`, or a lone `\r` (classic Mac OS, as
/// old iTunes exports have). The last line may have none.
pub(crate) fn line_pieces(bytes: &[u8]) -> Vec<&[u8]> {
    let mut pieces = Vec::new();
    let mut start = 0;
    for (at, &byte) in bytes.iter().enumerate() {
        let ends = match byte {
            b'\n' => true,
            b'\r' => bytes.get(at + 1) != Some(&b'\n'),
            _ => false,
        };
        if ends {
            pieces.push(&bytes[start..=at]);
            start = at + 1;
        }
    }
    if start < bytes.len() {
        pieces.push(&bytes[start..]);
    }
    pieces
}

/// The line end a piece from [`line_pieces`] finishes with, or nothing for a last line without
/// one.
pub(crate) fn line_end(piece: &[u8]) -> &'static [u8] {
    if piece.ends_with(b"\r\n") {
        b"\r\n"
    } else if piece.ends_with(b"\n") {
        b"\n"
    } else if piece.ends_with(b"\r") {
        b"\r"
    } else {
        b""
    }
}

/// A text's lines without their line ends, split as [`line_pieces`] splits them.
pub(crate) fn lines(text: &str) -> impl Iterator<Item = &str> {
    let mut start = 0;
    line_pieces(text.as_bytes()).into_iter().map(move |piece| {
        // Line ends are ASCII, so these are character boundaries.
        let line = &text[start..start + piece.len() - line_end(piece).len()];
        start += piece.len();
        line
    })
}

/// Decodes a playlist file: UTF-8 (with or without a byte-order mark), or Windows-1252 when the
/// bytes aren't valid UTF-8. Legacy `.m3u` files were usually written in the Windows code page.
pub(crate) fn text(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(BOM).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|&byte| cp1252(byte)).collect(),
    }
}

fn cp1252(byte: u8) -> char {
    match byte {
        0x80..=0x9F => CP1252_HIGH[usize::from(byte - 0x80)],
        other => char::from(other),
    }
}

/// Bytes left as they are in a `file://` URI path: unreserved characters and `/`.
fn is_plain(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/')
}

/// A `file://` URI for an absolute path, percent-encoding everything else.
pub(crate) fn file_uri(path: &std::path::Path) -> String {
    let mut uri = String::from("file://");
    for byte in path_bytes(path) {
        if is_plain(byte) {
            uri.push(char::from(byte));
        } else {
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    uri
}

/// The path in a `file:` URI, if it names a local file: `file:///music/a%20b.flac`,
/// `file://localhost/music/a.flac` or `file:/music/a.flac`.
pub(crate) fn file_uri_path(uri: &str) -> Option<PathBuf> {
    let rest = strip_prefix_ignore_case(uri, "file:")?;
    let path = match rest.strip_prefix("//") {
        Some(authority_and_path) => {
            let slash = authority_and_path.find('/')?;
            let host = &authority_and_path[..slash];
            if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
                return None;
            }
            &authority_and_path[slash..]
        }
        None if rest.starts_with('/') => rest,
        None => return None,
    };
    Some(path_from_bytes(percent_decode(path)))
}

fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

fn percent_decode(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let hex = |offset: usize| {
            bytes
                .get(index + offset)
                .and_then(|&digit| char::from(digit).to_digit(16))
        };
        match (bytes[index], hex(1), hex(2)) {
            (b'%', Some(high), Some(low)) => {
                out.push(u8::try_from(high * 16 + low).unwrap_or(b'?'));
                index += 3;
            }
            (byte, _, _) => {
                out.push(byte);
                index += 1;
            }
        }
    }
    out
}

#[cfg(unix)]
fn path_bytes(path: &std::path::Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt as _;
    path.as_os_str().as_bytes().to_vec()
}

#[cfg(not(unix))]
fn path_bytes(path: &std::path::Path) -> Vec<u8> {
    path.to_string_lossy().replace('\\', "/").into_bytes()
}

#[cfg(unix)]
fn path_from_bytes(bytes: Vec<u8>) -> PathBuf {
    use std::os::unix::ffi::OsStringExt as _;
    PathBuf::from(OsString::from_vec(bytes))
}

#[cfg(not(unix))]
fn path_from_bytes(bytes: Vec<u8>) -> PathBuf {
    PathBuf::from(OsString::from(String::from_utf8_lossy(&bytes).into_owned()))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn utf8_with_and_without_a_bom() {
        assert_eq!(text("Björk".as_bytes()), "Björk");
        assert_eq!(text(b"\xEF\xBB\xBFBj\xC3\xB6rk"), "Björk");
    }

    #[test]
    fn legacy_files_are_windows_1252() {
        assert_eq!(
            text(b"Bj\xF6rk \x96 \x93Quoted\x94 \x80"),
            "Björk – “Quoted” €"
        );
        assert_eq!(text(b"\x81\x8D"), "\u{81}\u{8D}");
    }

    #[test]
    fn file_uris() {
        assert_eq!(
            file_uri_path("file:///music/a%20b%23.flac"),
            Some(PathBuf::from("/music/a b#.flac"))
        );
        assert_eq!(
            file_uri_path("FILE://localhost/music/a.flac"),
            Some(PathBuf::from("/music/a.flac"))
        );
        assert_eq!(
            file_uri_path("file:/music/a.flac"),
            Some(PathBuf::from("/music/a.flac"))
        );
        assert_eq!(file_uri_path("file://server/share/a.flac"), None);
        assert_eq!(file_uri_path("file:relative.flac"), None);
        assert_eq!(file_uri_path("http://example.com/a.mp3"), None);
        // A stray % is kept.
        assert_eq!(
            file_uri_path("file:///100%.flac"),
            Some(PathBuf::from("/100%.flac"))
        );
        assert_eq!(
            file_uri(Path::new("/music/a b#.flac")),
            "file:///music/a%20b%23.flac"
        );
        assert_eq!(file_uri(Path::new("/Björk")), "file:///Bj%C3%B6rk");
    }

    #[cfg(unix)]
    #[test]
    fn uris_keep_bytes_that_are_not_utf8() {
        let path = path_from_bytes(b"/music/bj\xF6rk.flac".to_vec());
        let uri = file_uri(&path);
        assert_eq!(uri, "file:///music/bj%F6rk.flac");
        assert_eq!(file_uri_path(&uri), Some(path));
    }
}
