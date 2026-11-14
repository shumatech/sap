// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The config's UI settings, turned into what `sap-ui` takes.

use std::path::{Path, PathBuf};

use sap_core::ports::ArtistView;
use sap_ui::component::UiState;
use sap_ui::keymap::{Keymap, LabelStyle, Preset};
use sap_ui::theme::{IconSet, Icons, Theme, no_color};
use sap_ui::views::{Enter, LibraryOptions, Places};
use sap_ui::widgets::{Borders, ProgressStyle, TimeRight};

use crate::config::{self, Config};

/// The UI built from the config.
pub struct Settings {
    /// The key bindings.
    pub keymap: Keymap,
    /// The theme.
    pub theme: Theme,
    /// The icons.
    pub icons: Icons,
    /// The UI state to start with.
    pub ui: UiState,
    /// How the Library view starts.
    pub library: LibraryOptions,
    /// Where the file picker's usual places are; set from the bootstrap paths.
    pub places: Places,
    /// What was wrong in the config's keys or theme, to log (and later show).
    pub warnings: Vec<String>,
    /// The config, for the Settings mode.
    pub config: Config,
    /// The config file the settings are written to; set from the bootstrap paths.
    pub config_file: PathBuf,
}

impl Settings {
    /// From `config`, with themes from `themes_dir`. `no_color_env` is `NO_COLOR`'s value.
    #[must_use]
    pub fn new(config: &Config, themes_dir: &Path, no_color_env: Option<&std::ffi::OsStr>) -> Self {
        let preset = match config.ui.keymap {
            config::KeymapPreset::Standard => Preset::Standard,
            config::KeymapPreset::Vim => Preset::Vim,
        };
        let overrides = config
            .keys
            .iter()
            .map(|(name, binding)| (name.as_str(), binding.keys()));
        let (keymap, mut warnings) = Keymap::build(preset, overrides);
        let theme = match Theme::choose(&config.ui.theme, themes_dir, no_color(no_color_env)) {
            Ok(loaded) => {
                warnings.extend(loaded.warnings);
                loaded.theme
            }
            Err(error) => {
                warnings.push(format!(
                    "theme \"{}\": {error}; using the default",
                    config.ui.theme
                ));
                Theme::default()
            }
        };
        let icon_set = match config.ui.icons {
            config::Icons::Unicode => IconSet::Unicode,
            config::Icons::Ascii => IconSet::Ascii,
            config::Icons::Nerd => IconSet::Nerd,
        };
        let ui = UiState {
            layout: config.player.layout.fixed().unwrap_or_default().into(),
            progress: match config.ui.progress_style {
                config::ProgressStyle::Dots => ProgressStyle::Dots,
                config::ProgressStyle::Line => ProgressStyle::Line,
                config::ProgressStyle::Blocks => ProgressStyle::Blocks,
                config::ProgressStyle::Ascii => ProgressStyle::Ascii,
            },
            time_right: match config.player.time_right {
                config::TimeRight::Total => TimeRight::Total,
                config::TimeRight::Remaining => TimeRight::Remaining,
            },
            borders: match config.ui.borders {
                config::Borders::Full => Borders::Full,
                config::Borders::Minimal => Borders::Minimal,
            },
            hide_inline_help: !config.ui.inline_help,
            keys: if icon_set == IconSet::Ascii {
                LabelStyle::Ascii
            } else {
                LabelStyle::Short
            },
            ..UiState::default()
        };
        let library = LibraryOptions {
            artists: match config.library.artists.fixed().unwrap_or_default() {
                config::ArtistsView::Album => ArtistView::Album,
                config::ArtistsView::Track => ArtistView::Track,
            },
            all_copies: config.library.duplicates == config::Duplicates::All,
            enter: match config.library.enter {
                config::Enter::Append => Enter::Append,
                config::Enter::Replace => Enter::Replace,
                config::Enter::Next => Enter::Next,
            },
        };
        Self {
            keymap,
            theme,
            icons: Icons::new(icon_set),
            ui,
            library,
            places: Places::default(),
            warnings,
            config: config.clone(),
            config_file: PathBuf::new(),
        }
    }
}
