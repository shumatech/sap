// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The playlist codecs: M3U (C8, DESIGN.md §4.4), and filter playlists (§3.8, [`read_filters`]).
//!
//! Reads `.m3u` and `.m3u8`: `#EXTINF` lines, comments, CRLF and CR line endings, a byte-order
//! mark, legacy Windows-1252 text, `\` separators, and relative, absolute and `file://` entries.
//! Writes extended M3U as UTF-8, with paths relative to the playlist when possible. Pure: nothing
//! here touches the file system.

mod decode;
mod edit;
mod filters;

#[cfg(test)]
mod tests;

use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

pub use edit::{remove_entry, remove_filter_line};
pub use filters::{
    FILTERS_HEADER, FilterLine, FilterList, append_filter, read_filters, replace_filter_line,
    write_filters,
};

/// What a playlist entry points at.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Target {
    /// A local file. Relative entries are resolved against the playlist's directory.
    Path(PathBuf),
    /// Anything else, such as an `http://` stream, as written.
    Uri(String),
}

/// One playlist entry.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct M3uEntry {
    /// What it points at.
    pub target: Target,
    /// The `#EXTINF` title, usually `Artist - Title`.
    pub title: Option<String>,
    /// The `#EXTINF` length, in whole seconds.
    pub duration: Option<Duration>,
}

impl M3uEntry {
    /// An entry for a local file, without `#EXTINF` information.
    #[must_use]
    pub fn path(path: impl Into<PathBuf>) -> Self {
        Self {
            target: Target::Path(path.into()),
            title: None,
            duration: None,
        }
    }
}

/// A playlist: its entries in order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct M3u {
    /// The entries.
    pub entries: Vec<M3uEntry>,
}

/// How [`write`] records local paths (`playlists.paths`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PathStyle {
    /// Relative to the playlist's directory when possible, so the playlist survives moving or
    /// remounting the music folder.
    #[default]
    Relative,
    /// Always absolute.
    Absolute,
}

/// Reads a playlist file's contents. `dir` is the playlist's directory, which relative entries are
/// resolved against; it should be absolute.
#[must_use]
pub fn read(bytes: &[u8], dir: &Path) -> M3u {
    let text = decode::text(bytes);
    let mut entries = Vec::new();
    let mut info: Option<(Option<Duration>, Option<String>)> = None;
    for line in decode::lines(&text) {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(extinf) = line.strip_prefix("#EXTINF:") {
            info = Some(parse_extinf(extinf));
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let (duration, title) = info.take().unwrap_or_default();
        entries.push(M3uEntry {
            target: target(line, dir),
            title,
            duration,
        });
    }
    M3u { entries }
}

/// `123,Artist - Title`, possibly with attributes before the comma (`-1 tvg-id="x",Title`).
fn parse_extinf(extinf: &str) -> (Option<Duration>, Option<String>) {
    let (head, title) = extinf.split_once(',').unwrap_or((extinf, ""));
    let seconds = head
        .split_whitespace()
        .next()
        .and_then(|number| number.parse::<f64>().ok());
    // Negative, not a number, or too long for a `Duration`: no length.
    let duration = seconds.and_then(|seconds| Duration::try_from_secs_f64(seconds.trunc()).ok());
    let title = title.trim();
    (duration, (!title.is_empty()).then(|| title.to_owned()))
}

fn target(line: &str, dir: &Path) -> Target {
    if let Some(path) = decode::file_uri_path(line) {
        return Target::Path(normalize(&path));
    }
    if has_scheme(line) {
        return Target::Uri(line.to_owned());
    }
    // Playlists written on Windows use `\`. On Unix it's almost never part of a real file name.
    let line = if cfg!(windows) {
        line.to_owned()
    } else {
        line.replace('\\', "/")
    };
    if is_drive_path(&line) {
        // `C:/Music/a.flac` can't exist here, and joining it to `dir` would be wrong.
        return Target::Path(PathBuf::from(line));
    }
    Target::Path(normalize(&dir.join(line)))
}

/// Whether the text starts with a URI scheme and `://`, as in `http://` (not `C:/`).
fn has_scheme(text: &str) -> bool {
    let Some((scheme, _)) = text.split_once("://") else {
        return false;
    };
    let mut chars = scheme.chars();
    scheme.len() >= 2
        && chars
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

fn is_drive_path(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'/'
}

/// Resolves `.` and `..` without looking at the file system.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if out.file_name().is_some() {
                    out.pop();
                } else if !out.has_root() {
                    // A relative path that climbs out of its start keeps the `..`.
                    out.push(component);
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// Writes extended M3U (`.m3u8`, UTF-8, LF line endings). `dir` is the playlist's directory.
///
/// An entry is written as a percent-encoded `file://` URI instead of a path when the path
/// wouldn't read back the same: when it isn't UTF-8, contains a line break or a `\`, or starts or
/// ends with whitespace.
#[must_use]
pub fn write(playlist: &M3u, dir: &Path, style: PathStyle) -> String {
    let mut out = String::from("#EXTM3U\n");
    for entry in &playlist.entries {
        if entry.title.is_some() || entry.duration.is_some() {
            let seconds = entry.duration.map_or_else(
                || "-1".to_owned(),
                |duration| duration.as_secs().to_string(),
            );
            let title = entry.title.as_deref().map(one_line).unwrap_or_default();
            let _ = writeln!(out, "#EXTINF:{seconds},{title}");
        }
        let location = match &entry.target {
            Target::Uri(uri) => one_line(uri),
            Target::Path(path) => path_line(path, dir, style),
        };
        out.push_str(&location);
        out.push('\n');
    }
    out
}

fn path_line(path: &Path, dir: &Path, style: PathStyle) -> String {
    let relative = match style {
        PathStyle::Relative => pathdiff::diff_paths(path, dir),
        PathStyle::Absolute => None,
    };
    let written = relative.unwrap_or_else(|| path.to_path_buf());
    let Some(text) = written.to_str() else {
        return decode::file_uri(path);
    };
    let text = if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.to_owned()
    };
    let reads_back = !text.is_empty()
        && !text.contains(['\n', '\r'])
        && (cfg!(windows) || !text.contains('\\'))
        && text.trim() == text
        && !has_scheme(&text)
        && !text
            .get(..5)
            .is_some_and(|head| head.eq_ignore_ascii_case("file:"))
        // A drive path reads back as itself, so it's written as itself, but a relative path
        // that only looks like one would lose its directory.
        && (written.is_absolute() || !is_drive_path(&text) || written == path);
    if !reads_back {
        return decode::file_uri(path);
    }
    if text.starts_with('#') {
        // It would read as a comment.
        return format!("./{text}");
    }
    text
}

/// `name`, trimmed, if it can be a playlist's file name (without its extension): not empty,
/// not hidden, and without `/` (or, on Windows, the characters it refuses).
#[must_use]
pub fn valid_name(name: &str) -> Option<&str> {
    let trimmed = name.trim();
    let bad = trimmed.is_empty()
        || trimmed.starts_with('.')
        || trimmed.contains(['/', '\0'])
        || (cfg!(windows) && trimmed.contains(['\\', ':', '*', '?', '"', '<', '>', '|']));
    (!bad).then_some(trimmed)
}

/// Line breaks become spaces, so `#EXTINF` titles and URIs stay on their line.
fn one_line(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}
