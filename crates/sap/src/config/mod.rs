// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The configuration file (DESIGN.md §3.15). Every key is optional and has a default. Keys sap
//! doesn't know are reported and otherwise ignored, so a config written for a newer version still
//! loads.

mod save;
mod size;
pub(crate) mod template;

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, bail};
use serde::{Deserialize, Serialize};

pub use save::{SaveError, save_changes};
pub use size::{ByteSize, InvalidSize};
pub use template::DEFAULT_FILE;

/// The whole configuration.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// `[ui]`
    pub ui: Ui,
    /// `[player]`
    pub player: Player,
    /// `[playback]`
    pub playback: Playback,
    /// `[library]`
    pub library: Library,
    /// `[playlists]`
    pub playlists: Playlists,
    /// `[keys]`: key binding overrides by action name, checked when the keymap is built.
    pub keys: BTreeMap<String, Binding>,
}

/// `[ui]`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ui {
    /// The theme name: built in, or a file in the themes directory.
    pub theme: String,
    /// The display mode at startup.
    pub start: Start,
    /// How artwork is drawn.
    pub artwork: Artwork,
    /// The icon set.
    pub icons: Icons,
    /// The key binding preset.
    pub keymap: KeymapPreset,
    /// Mouse support, in full screen only.
    pub mouse: bool,
    /// The desktop's media controls: MPRIS, so the media keys and `playerctl` work.
    pub media_controls: bool,
    /// What inline mode leaves behind when sap exits.
    pub inline_exit: InlineExit,
    /// Whether the inline player shows its help bar.
    pub inline_help: bool,
    /// The inline player's theme: [`SAME_THEME`] for [`theme`](Self::theme), or a theme name.
    pub inline_theme: String,
    /// How every progress bar is drawn.
    pub progress_style: ProgressStyle,
    /// How panes are framed.
    pub borders: Borders,
}

/// `ui.inline_theme`'s value for the full screen's theme.
pub const SAME_THEME: &str = "same";

impl Ui {
    /// The inline player's own theme, or `None` when it uses the full screen's.
    #[must_use]
    pub fn inline_theme(&self) -> Option<&str> {
        Some(self.inline_theme.as_str()).filter(|&name| name != SAME_THEME)
    }
}

impl Default for Ui {
    fn default() -> Self {
        Self {
            theme: "default".to_owned(),
            start: Start::default(),
            artwork: Artwork::default(),
            icons: Icons::default(),
            keymap: KeymapPreset::default(),
            mouse: true,
            media_controls: true,
            inline_exit: InlineExit::default(),
            inline_help: true,
            inline_theme: SAME_THEME.to_owned(),
            progress_style: ProgressStyle::default(),
            borders: Borders::default(),
        }
    }
}

/// `[player]`
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Player {
    /// The player panel's layout at startup.
    pub layout: StartLayout,
    /// What the time on the right of the progress bar shows.
    pub time_right: TimeRight,
}

/// `[playback]`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Playback {
    /// The audio backend.
    pub backend: Backend,
    /// The output device name, or `default`.
    pub device: String,
    /// How far the small seek keys move.
    #[serde(with = "humantime_serde")]
    pub seek_small: Duration,
    /// How far the large seek keys move.
    #[serde(with = "humantime_serde")]
    pub seek_large: Duration,
    /// Whether tracks play back to back with no gap.
    pub gapless: bool,
    /// Which ReplayGain values are applied.
    pub replaygain: ReplayGain,
    /// Whether the last position is restored at startup, and how.
    pub resume: Resume,
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            backend: Backend::default(),
            device: "default".to_owned(),
            seek_small: Duration::from_secs(10),
            seek_large: Duration::from_mins(1),
            gapless: true,
            replaygain: ReplayGain::default(),
            resume: Resume::default(),
        }
    }
}

/// `[library]`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    /// Where the library database lives. Empty means the platform data directory.
    pub db_path: PathBuf,
    /// What ⏎ does in the Library.
    pub enter: Enter,
    /// Which copies of duplicate tracks the Library shows.
    pub duplicates: Duplicates,
    /// What the Artists pane lists at startup.
    pub artists: StartArtists,
    /// Whether every album's edition follows its title; otherwise only to tell albums of one
    /// artist with the same title apart (DESIGN.md §3.6, *Editions*).
    pub show_editions: bool,
    /// Leading words skipped when sorting names that have no sort tag.
    pub ignore_articles: Vec<String>,
    /// Image file names (without extension) taken as album covers.
    pub cover_names: Vec<String>,
    /// Image file names (without extension) taken as artist images.
    pub artist_images: Vec<String>,
    /// Whether embedded art wins over a cover file in the folder.
    pub prefer_embedded_art: bool,
    /// The most disk space the artwork thumbnails take; the least recently used go first.
    pub art_cache_size: ByteSize,
    /// What `Ctrl-T` runs on each track of a tag dialog, with `sh -c`; empty for none.
    pub track_command: String,
    /// What `Ctrl-T` runs once per directory of an album, with `sh -c`; empty for none.
    pub album_command: String,
}

impl Default for Library {
    fn default() -> Self {
        let strings = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
        Self {
            db_path: PathBuf::new(),
            enter: Enter::default(),
            duplicates: Duplicates::default(),
            artists: StartArtists::default(),
            show_editions: false,
            ignore_articles: strings(&["The"]),
            cover_names: strings(&["cover", "folder", "front", "album", "albumart"]),
            artist_images: strings(&["artist"]),
            prefer_embedded_art: false,
            art_cache_size: ByteSize(200_000_000),
            track_command: String::new(),
            album_command: String::new(),
        }
    }
}

/// `[playlists]`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Playlists {
    /// The playlist directory. Empty means `Playlists` in the system music folder.
    pub dir: PathBuf,
    /// How saved playlists write track paths.
    pub paths: PlaylistPaths,
    /// Whether an entry that's an alternate copy plays the preferred copy instead.
    pub upgrade: bool,
}

impl Default for Playlists {
    fn default() -> Self {
        Self {
            dir: PathBuf::new(),
            paths: PlaylistPaths::default(),
            upgrade: true,
        }
    }
}

/// The keys bound to one action: one key or a list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Binding {
    /// `action = "key"`
    One(String),
    /// `action = ["key", "key"]`
    Many(Vec<String>),
}

impl Binding {
    /// The keys, in order.
    #[must_use]
    pub fn keys(&self) -> &[String] {
        match self {
            Self::One(key) => std::slice::from_ref(key),
            Self::Many(keys) => keys,
        }
    }
}

/// Declares a config enum whose TOML values are the lowercase variant names, unless renamed.
macro_rules! setting {
    ($(#[$meta:meta])* $name:ident { $($(#[$variant_meta:meta])* $variant:ident),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
        #[serde(rename_all = "lowercase")]
        pub enum $name {
            $($(#[$variant_meta])* $variant),+
        }
    };
}

setting! {
    /// `ui.start`: the display mode at startup.
    Start {
        /// The mode sap was in when it last exited.
        #[default]
        Last,
        /// Full screen.
        Fullscreen,
        /// Inline, below the prompt.
        Inline,
    }
}

setting! {
    /// `ui.artwork`: how artwork is drawn.
    Artwork {
        /// The best the terminal supports.
        #[default]
        Auto,
        /// kitty images.
        Kitty,
        /// Sixel images.
        Sixel,
        /// iTerm2 images.
        Iterm2,
        /// Block and sextant symbols.
        Blocks,
        /// A glyph placeholder.
        Ascii,
        /// No artwork.
        Off,
    }
}

setting! {
    /// `ui.icons`: the icon set.
    Icons {
        /// Unicode symbols.
        #[default]
        Unicode,
        /// Plain ASCII.
        Ascii,
        /// Nerd Font glyphs.
        Nerd,
    }
}

setting! {
    /// `ui.keymap`: the key binding preset.
    KeymapPreset {
        /// The standard bindings.
        #[default]
        #[serde(rename = "default")]
        Standard,
        /// Vim-style movement.
        Vim,
    }
}

setting! {
    /// `ui.inline_exit`: what inline mode leaves behind.
    InlineExit {
        /// Nothing: the player is erased.
        #[default]
        Clear,
        /// The last frame stays on screen.
        Keep,
    }
}

setting! {
    /// `ui.progress_style`: how progress bars are drawn.
    ProgressStyle {
        /// A row of dots.
        #[default]
        Dots,
        /// A thin line.
        Line,
        /// Solid blocks.
        Blocks,
        /// Plain ASCII.
        Ascii,
    }
}

setting! {
    /// `ui.borders`: how panes are framed.
    Borders {
        /// A box around every pane.
        #[default]
        Full,
        /// Borders only on floating windows: a header row per pane, and a line between panes.
        Minimal,
    }
}

setting! {
    /// `player.layout`: the player panel's layout at startup.
    StartLayout {
        /// As `Ctrl-P` last left it (DESIGN.md §3.17).
        #[default]
        Last,
        /// Always the short layout.
        Compact,
        /// Always the tall layout.
        Expanded,
    }
}

impl StartLayout {
    /// The layout every run starts with, or `None` for the one saved.
    #[must_use]
    pub const fn fixed(self) -> Option<PlayerLayout> {
        match self {
            Self::Last => None,
            Self::Compact => Some(PlayerLayout::Compact),
            Self::Expanded => Some(PlayerLayout::Expanded),
        }
    }
}

setting! {
    /// A player panel's layout, as saved between runs (`Ctrl-P`).
    PlayerLayout {
        /// The short layout.
        #[default]
        Compact,
        /// The tall layout with more detail.
        Expanded,
    }
}

impl From<PlayerLayout> for sap_ui::widgets::PlayerLayout {
    fn from(layout: PlayerLayout) -> Self {
        match layout {
            PlayerLayout::Compact => Self::Compact,
            PlayerLayout::Expanded => Self::Expanded,
        }
    }
}

impl From<sap_ui::widgets::PlayerLayout> for PlayerLayout {
    fn from(layout: sap_ui::widgets::PlayerLayout) -> Self {
        match layout {
            sap_ui::widgets::PlayerLayout::Compact => Self::Compact,
            sap_ui::widgets::PlayerLayout::Expanded => Self::Expanded,
        }
    }
}

setting! {
    /// `player.time_right`: the time on the right of the progress bar.
    TimeRight {
        /// The track's length.
        #[default]
        Total,
        /// The time left.
        Remaining,
    }
}

setting! {
    /// `playback.backend`: the audio backend.
    Backend {
        /// The platform's default.
        #[default]
        Auto,
        /// PipeWire.
        Pipewire,
        /// PulseAudio.
        Pulseaudio,
        /// ALSA.
        Alsa,
        /// JACK.
        Jack,
        /// Core Audio (macOS).
        Coreaudio,
        /// WASAPI (Windows).
        Wasapi,
    }
}

setting! {
    /// `playback.replaygain`: which ReplayGain values are applied.
    ReplayGain {
        /// None.
        #[default]
        Off,
        /// Each track's own gain.
        Track,
        /// The album's gain, keeping the levels between its tracks.
        Album,
    }
}

setting! {
    /// `playback.resume`: whether the last position is restored at startup.
    Resume {
        /// Restored and paused.
        #[default]
        Paused,
        /// Restored and playing.
        Playing,
        /// Not restored.
        None,
    }
}

setting! {
    /// `library.enter`: what ⏎ does in the Library.
    Enter {
        /// Adds to the end of the queue.
        Append,
        /// Replaces the queue, as ⏎ on a playlist does.
        #[default]
        Replace,
        /// Inserts after the current track.
        Next,
    }
}

setting! {
    /// `library.duplicates`: which copies of duplicate tracks the Library shows.
    Duplicates {
        /// Only the preferred copy.
        #[default]
        Best,
        /// Every copy.
        All,
    }
}

setting! {
    /// `library.artists`: what the Artists pane lists at startup.
    StartArtists {
        /// As `t` last left it (DESIGN.md §3.17).
        #[default]
        Last,
        /// Always album artists.
        Album,
        /// Always track artists.
        Track,
    }
}

impl StartArtists {
    /// What every run's Artists pane starts with, or `None` for what was saved.
    #[must_use]
    pub const fn fixed(self) -> Option<ArtistsView> {
        match self {
            Self::Last => None,
            Self::Album => Some(ArtistsView::Album),
            Self::Track => Some(ArtistsView::Track),
        }
    }
}

setting! {
    /// What the Artists pane lists, as saved between runs (`t`).
    ArtistsView {
        /// Album artists.
        #[default]
        Album,
        /// Track artists.
        Track,
    }
}

setting! {
    /// `playlists.paths`: how saved playlists write track paths.
    PlaylistPaths {
        /// Relative to the playlist file.
        #[default]
        Relative,
        /// Absolute.
        Absolute,
    }
}

/// A config file as loaded.
#[derive(Debug)]
pub struct Loaded {
    /// The configuration.
    pub config: Config,
    /// The keys sap doesn't know, such as `ui.colour`. They're ignored.
    pub unknown_keys: Vec<String>,
    /// Whether the file didn't exist and the commented default was written.
    pub created: bool,
}

impl Config {
    /// Parses config text, collecting the keys sap doesn't know.
    ///
    /// # Errors
    ///
    /// Invalid TOML, or a known key with a value of the wrong type or outside its choices. The
    /// error shows the line.
    pub fn parse(text: &str) -> Result<(Self, Vec<String>), toml::de::Error> {
        let mut unknown = Vec::new();
        let deserializer = toml::Deserializer::parse(text)?;
        let config =
            serde_ignored::deserialize(deserializer, |path| unknown.push(path.to_string()))?;
        Ok((config, unknown))
    }

    /// Loads the config file at `path`. If it doesn't exist and `create` is set, the commented
    /// default is written there first (creating its directory), and the defaults are returned.
    ///
    /// # Errors
    ///
    /// The file can't be read or written, it doesn't exist and `create` isn't set, or it doesn't
    /// parse.
    pub fn load(path: &Path, create: bool) -> anyhow::Result<Loaded> {
        let created = match fs::read_to_string(path) {
            Ok(text) => {
                let (config, unknown_keys) =
                    Self::parse(&text).with_context(|| format!("in {}", path.display()))?;
                return Ok(Loaded {
                    config,
                    unknown_keys,
                    created: false,
                });
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound && create => write_default(path)
                .with_context(|| format!("can't write the default config {}", path.display()))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                bail!("config file {} not found", path.display())
            }
            Err(error) => {
                return Err(error).with_context(|| format!("can't read {}", path.display()));
            }
        };
        Ok(Loaded {
            config: Self::default(),
            unknown_keys: Vec::new(),
            created,
        })
    }
}

/// Writes [`DEFAULT_FILE`] to `path`, creating its directory. Returns `false` if another process
/// wrote the file first, which leaves it alone.
///
/// # Errors
///
/// The directory or file can't be created or written.
pub fn write_default(path: &Path) -> io::Result<bool> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => {
            file.write_all(DEFAULT_FILE.as_bytes())?;
            Ok(true)
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error),
    }
}

impl From<ProgressStyle> for sap_ui::widgets::ProgressStyle {
    fn from(style: ProgressStyle) -> Self {
        match style {
            ProgressStyle::Dots => Self::Dots,
            ProgressStyle::Line => Self::Line,
            ProgressStyle::Blocks => Self::Blocks,
            ProgressStyle::Ascii => Self::Ascii,
        }
    }
}

impl From<TimeRight> for sap_ui::widgets::TimeRight {
    fn from(time: TimeRight) -> Self {
        match time {
            TimeRight::Total => Self::Total,
            TimeRight::Remaining => Self::Remaining,
        }
    }
}

impl From<Borders> for sap_ui::widgets::Borders {
    fn from(borders: Borders) -> Self {
        match borders {
            Borders::Full => Self::Full,
            Borders::Minimal => Self::Minimal,
        }
    }
}

impl From<InlineExit> for sap_ui::terminal::InlineExit {
    fn from(exit: InlineExit) -> Self {
        match exit {
            InlineExit::Clear => Self::Clear,
            InlineExit::Keep => Self::Keep,
        }
    }
}

impl From<ReplayGain> for sap_core::model::GainMode {
    fn from(value: ReplayGain) -> Self {
        match value {
            ReplayGain::Off => Self::Off,
            ReplayGain::Track => Self::Track,
            ReplayGain::Album => Self::Album,
        }
    }
}

impl From<PlaylistPaths> for sap_core::playlist::PathStyle {
    fn from(paths: PlaylistPaths) -> Self {
        match paths {
            PlaylistPaths::Relative => Self::Relative,
            PlaylistPaths::Absolute => Self::Absolute,
        }
    }
}

impl From<Enter> for sap_ui::views::Enter {
    fn from(enter: Enter) -> Self {
        match enter {
            Enter::Append => Self::Append,
            Enter::Replace => Self::Replace,
            Enter::Next => Self::Next,
        }
    }
}

impl From<ArtistsView> for sap_core::ports::ArtistView {
    fn from(artists: ArtistsView) -> Self {
        match artists {
            ArtistsView::Album => Self::Album,
            ArtistsView::Track => Self::Track,
        }
    }
}

impl From<Artwork> for sap_ui::graphics::ArtworkSetting {
    fn from(artwork: Artwork) -> Self {
        match artwork {
            Artwork::Auto => Self::Auto,
            Artwork::Kitty => Self::Kitty,
            Artwork::Sixel => Self::Sixel,
            Artwork::Iterm2 => Self::Iterm2,
            Artwork::Blocks => Self::Blocks,
            Artwork::Ascii => Self::Ascii,
            Artwork::Off => Self::Off,
        }
    }
}

#[cfg(test)]
mod tests;
