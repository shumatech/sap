// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! What sap remembers between runs (DESIGN.md §3.17, C6), in the state directory.
//!
//! - `preferences.toml`: [`Preferences`], saved after every run.
//! - `session.toml`: [`Session`], saved only after a run launched without paths, so `sap
//!   song.flac` doesn't replace the queue you left.
//! - `queue.m3u8`: the session's queue, written and read like a playlist.
//!
//! sap writes these files; settings go in `config.toml`. A missing file is the defaults. One
//! that can't be read gives the defaults and a warning, and is written over at the next save.
//! Every key is optional and unknown keys are ignored, so a file from an older or newer sap
//! still loads.

#[cfg(test)]
mod tests;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::config::{ArtistsView, PlayerLayout};

/// The first line of each file.
const HEADER: &str = "# Written by sap when it exits. Settings go in config.toml.\n";

/// The repeat mode, as saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    /// No repeat.
    #[default]
    Off,
    /// The whole queue.
    All,
    /// The current track.
    One,
}

/// The display mode, as saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Display {
    /// Full screen.
    #[default]
    Fullscreen,
    /// Inline, below the prompt.
    Inline,
}

/// The manager mode, as saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// The Library.
    #[default]
    Library,
    /// The Queue.
    Queue,
    /// Playlists.
    Playlists,
    /// Sources.
    Sources,
}

/// A Library pane's style (`v`), as saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    /// Artwork and details.
    Artwork,
    /// Details without artwork.
    Details,
    /// Text only.
    Text,
}

/// The Queue's rows (`v`), as saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rows {
    /// One line a row.
    OneLine,
    /// Two.
    TwoLine,
}

/// Each pane's style.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Styles {
    /// The Library's Artists pane.
    pub artists: Option<Style>,
    /// Its Albums pane.
    pub albums: Option<Style>,
    /// Its Tracks pane.
    pub tracks: Option<Style>,
    /// The Queue.
    pub queue: Option<Rows>,
}

/// What's kept after every run.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    /// The volume, 0–100.
    pub volume: Option<u8>,
    /// The repeat mode.
    pub repeat: Repeat,
    /// The player's layout (`Ctrl-P`).
    pub layout: Option<PlayerLayout>,
    /// What the Artists pane lists (`t`).
    pub artists: Option<ArtistsView>,
    /// Whether the Playlists preview shows (`v`).
    pub preview: Option<bool>,
    /// Each pane's style (`v`).
    pub styles: Styles,
    /// The config's values when these were saved, for [`Preferences::layout_for`].
    pub config: ConfigSeen,
}

/// The config's values for the preferences it also has, as they were at the last save.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ConfigSeen {
    /// `player.layout`.
    pub layout: Option<PlayerLayout>,
    /// `library.artists`.
    pub artists: Option<ArtistsView>,
}

impl Preferences {
    /// The layout to start with, given the config's `player.layout`: the saved one, unless the
    /// config's has changed since it was saved, which means it was edited and wins.
    #[must_use]
    pub fn layout_for(&self, config: PlayerLayout) -> PlayerLayout {
        overlap(self.layout, self.config.layout, config)
    }

    /// What the Artists pane lists at first, given the config's `library.artists`, by the
    /// same rule as [`Preferences::layout_for`].
    #[must_use]
    pub fn artists_for(&self, config: ArtistsView) -> ArtistsView {
        overlap(self.artists, self.config.artists, config)
    }
}

/// A preference that's also a config key: `saved`, unless the config's value differs from the
/// one it had when `saved` was (`seen`).
fn overlap<T: Copy + PartialEq>(saved: Option<T>, seen: Option<T>, config: T) -> T {
    match saved {
        Some(saved) if seen.is_none_or(|seen| seen == config) => saved,
        _ => config,
    }
}

/// A Library pane, as saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pane {
    /// Artists.
    Artists,
    /// Albums.
    Albums,
    /// Tracks.
    Tracks,
}

/// A selection in a pane that starts with an *All* entry: a row's id, or `"all"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Picked {
    /// A row, by its id in the library.
    Row(i64),
    /// The *All* entry.
    All(AllEntry),
}

/// `"all"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AllEntry {
    /// `"all"`.
    #[serde(rename = "all")]
    All,
}

/// The Library's part of the session.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LibrarySession {
    /// The filter bar's text.
    pub filter: Option<String>,
    /// The focused pane.
    pub focus: Option<Pane>,
    /// The Artists pane's selection.
    pub artist: Option<Picked>,
    /// The Albums pane's.
    pub album: Option<Picked>,
    /// The Tracks pane's, by id.
    pub track: Option<i64>,
}

/// What's kept after a run launched without paths.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    /// Full screen or inline (`ui.start = "last"`).
    pub display: Display,
    /// The manager mode shown.
    pub mode: Mode,
    /// The index in `queue.m3u8` of the current entry.
    pub current: Option<usize>,
    /// How far into the current entry, for `playback.resume`.
    #[serde(with = "humantime_serde")]
    pub position: Option<Duration>,
    /// Where the file picker was left, opening a playlist.
    pub playlist_dir: Option<PathBuf>,
    /// The Queue's cursor, by index.
    pub queue_cursor: Option<usize>,
    /// The playlist selected, by id.
    pub playlist: Option<i64>,
    /// The source selected, by id.
    pub source: Option<i64>,
    /// The Library's selections and filter.
    pub library: LibrarySession,
}

/// A file as loaded: what it says, or the defaults and why not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded<T> {
    /// What was read, or the defaults.
    pub value: T,
    /// Why the file couldn't be read, for a toast.
    pub warning: Option<String>,
}

/// The state directory's files.
#[derive(Debug, Clone)]
pub struct SessionStore {
    dir: PathBuf,
}

impl SessionStore {
    /// The files in `dir`, the state directory.
    #[must_use]
    pub const fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// `preferences.toml`.
    #[must_use]
    pub fn preferences_file(&self) -> PathBuf {
        self.dir.join("preferences.toml")
    }

    /// `session.toml`.
    #[must_use]
    pub fn session_file(&self) -> PathBuf {
        self.dir.join("session.toml")
    }

    /// `queue.m3u8`, the session's queue.
    #[must_use]
    pub fn queue_file(&self) -> PathBuf {
        self.dir.join("queue.m3u8")
    }

    /// The preferences, or the defaults.
    #[must_use]
    pub fn load_preferences(&self) -> Loaded<Preferences> {
        load(&self.preferences_file())
    }

    /// The session, or the defaults.
    #[must_use]
    pub fn load_session(&self) -> Loaded<Session> {
        load(&self.session_file())
    }

    /// Writes `preferences.toml`.
    ///
    /// # Errors
    ///
    /// The directory or the file can't be written.
    pub fn save_preferences(&self, preferences: &Preferences) -> io::Result<()> {
        save(&self.preferences_file(), preferences)
    }

    /// Writes `session.toml`. The queue is written separately, to [`SessionStore::queue_file`].
    ///
    /// # Errors
    ///
    /// The directory or the file can't be written.
    pub fn save_session(&self, session: &Session) -> io::Result<()> {
        save(&self.session_file(), session)
    }
}

/// `path` parsed, the defaults if there's no such file, or the defaults and a warning.
fn load<T: DeserializeOwned + Default>(path: &Path) -> Loaded<T> {
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let warning = |why: String| Loaded {
        value: T::default(),
        warning: Some(format!("Couldn't read {name}, so it starts afresh: {why}")),
    };
    match fs::read_to_string(path) {
        Ok(text) => match toml::from_str(&text) {
            Ok(value) => Loaded {
                value,
                warning: None,
            },
            Err(error) => warning(error.message().to_owned()),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => Loaded {
            value: T::default(),
            warning: None,
        },
        Err(error) => warning(error.to_string()),
    }
}

/// Writes `value` to `path` whole: to a temporary file beside it, renamed over it.
fn save<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let text = toml::to_string(value).map_err(io::Error::other)?;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dir)?;
    let name = path.file_name().map_or_else(
        || "state".into(),
        |name| name.to_string_lossy().into_owned(),
    );
    let temporary = dir.join(format!(".{name}.tmp"));
    fs::write(&temporary, format!("{HEADER}{text}"))?;
    fs::rename(&temporary, path).inspect_err(|_| {
        let _ = fs::remove_file(&temporary);
    })
}
