// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The filter playlist codec (`.flt`, DESIGN.md §3.8): Library filters, one a line.
//!
//! Blank lines and lines starting with `#` are skipped, CRLF line ends are read, and a
//! byte-order mark is dropped. A file that isn't UTF-8 is read as Windows-1252, as a legacy
//! `.m3u` is. Parsing a line is `crate::filter`'s job, so a line that doesn't parse is still
//! read.

use super::{decode, one_line};

/// The comment a new filter playlist starts with.
pub const FILTERS_HEADER: &str = "# sap filter playlist: one Library filter a line";

/// One filter of a filter playlist.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FilterLine {
    /// Its line in the file, counting from 1, comments and blank lines included.
    pub line: usize,
    /// The filter as it's typed in the filter bar, without spaces at the ends.
    pub text: String,
}

/// A filter playlist: its filters in order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct FilterList {
    /// The filters.
    pub lines: Vec<FilterLine>,
}

/// Reads a filter playlist file's contents.
#[must_use]
pub fn read_filters(bytes: &[u8]) -> FilterList {
    let text = decode::text(bytes);
    let lines = text
        .lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let text = line.trim();
            (!text.is_empty() && !text.starts_with('#')).then(|| FilterLine {
                line: index + 1,
                text: text.to_owned(),
            })
        })
        .collect();
    FilterList { lines }
}

/// Writes a new filter playlist: [`FILTERS_HEADER`], then the filters, with LF line ends. A
/// line break in a filter becomes a space, so it stays one filter.
#[must_use]
pub fn write_filters<'a>(filters: impl IntoIterator<Item = &'a str>) -> String {
    let mut out = format!("{FILTERS_HEADER}\n");
    for filter in filters {
        out.push_str(one_line(filter).trim());
        out.push('\n');
    }
    out
}

/// A filter playlist file's contents with `filter` added as its last line. The file's text is
/// kept as it was, comments and all, and the new line ends as the file's lines do (CRLF if it
/// has any, else LF). A file that isn't UTF-8 is written back as UTF-8, its text unchanged.
#[must_use]
pub fn append_filter(bytes: &[u8], filter: &str) -> Vec<u8> {
    let mut out = match std::str::from_utf8(bytes) {
        Ok(_) => bytes.to_vec(),
        Err(_) => decode::text(bytes).into_bytes(),
    };
    let crlf = out.windows(2).any(|pair| pair == b"\r\n");
    let end: &[u8] = if crlf { b"\r\n" } else { b"\n" };
    if !out.is_empty() && !out.ends_with(b"\n") {
        out.extend_from_slice(end);
    }
    out.extend_from_slice(one_line(filter).trim().as_bytes());
    out.extend_from_slice(end);
    out
}
