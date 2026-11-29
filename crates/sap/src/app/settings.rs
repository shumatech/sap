// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The config's UI settings, turned into what `sap-ui` takes.

use std::path::{Path, PathBuf};

use sap_ui::component::UiState;
use sap_ui::keymap::{Keymap, LabelStyle, Preset};
use sap_ui::theme::{IconSet, Icons, Theme, no_color};
use sap_ui::views::{LibraryOptions, Places};

use crate::config::{self, Config};

/// The UI built from the config.
pub struct Settings {
    /// The key bindings.
    pub keymap: Keymap,
    /// The theme.
    pub theme: Theme,
    /// The inline player's theme, or `None` for `theme`.
    pub inline_theme: Option<Theme>,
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
    /// The config as the file has it, for the Settings mode: without the command line's
    /// overrides, which `run` sets apart.
    pub config: Config,
    /// The config file the settings are written to; set from the bootstrap paths.
    pub config_file: PathBuf,
    /// Where user themes are.
    pub themes_dir: PathBuf,
    /// Whether `NO_COLOR` holds the theme at `mono`.
    pub no_color: bool,
    /// What the command line overrides for this run; set by `run`.
    pub overrides: Overrides,
}

/// What the command line overrides for this run (`--theme`, `--no-art`, `-f`/`-i`), for Settings
/// to say on those settings' rows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Overrides {
    /// `--theme NAME`, for the full screen.
    pub theme: Option<String>,
    /// `--theme NAME`, for the inline player.
    pub inline_theme: Option<String>,
    /// `--no-art`.
    pub no_art: bool,
    /// `--fullscreen` or `--inline`, as given.
    pub display: Option<&'static str>,
}

/// The key bindings `config` asks for: its preset with `[keys]` on top, and what was wrong
/// with `[keys]`.
pub(super) fn keymap(config: &Config) -> (Keymap, Vec<String>) {
    let preset = match config.ui.keymap {
        config::KeymapPreset::Standard => Preset::Standard,
        config::KeymapPreset::Vim => Preset::Vim,
    };
    let overrides = config
        .keys
        .iter()
        .map(|(name, binding)| (name.as_str(), binding.keys()));
    Keymap::build(preset, overrides)
}

/// The icon set `ui.icons` names.
pub(super) const fn icon_set(icons: config::Icons) -> IconSet {
    match icons {
        config::Icons::Unicode => IconSet::Unicode,
        config::Icons::Ascii => IconSet::Ascii,
        config::Icons::Nerd => IconSet::Nerd,
    }
}

/// How help shows keys with `set`: in ASCII with ASCII icons.
pub(super) fn label_style(set: IconSet) -> LabelStyle {
    if set == IconSet::Ascii {
        LabelStyle::Ascii
    } else {
        LabelStyle::Short
    }
}

impl Settings {
    /// From `config`, with themes from `themes_dir`. `no_color_env` is `NO_COLOR`'s value.
    #[must_use]
    pub fn new(config: &Config, themes_dir: &Path, no_color_env: Option<&std::ffi::OsStr>) -> Self {
        let (keymap, mut warnings) = keymap(config);
        let no_color = no_color(no_color_env);
        let mut load = |name: &str, instead: &str| match Theme::choose(name, themes_dir, no_color) {
            Ok(loaded) => {
                warnings.extend(loaded.warnings);
                Some(loaded.theme)
            }
            Err(error) => {
                warnings.push(format!("theme \"{name}\": {error}; using {instead}"));
                None
            }
        };
        let theme = load(&config.ui.theme, "the default").unwrap_or_default();
        let inline_theme = config
            .ui
            .inline_theme()
            .and_then(|name| load(name, "the full screen's"));
        let icon_set = icon_set(config.ui.icons);
        let ui = UiState {
            layout: config.player.layout.fixed().unwrap_or_default().into(),
            progress: config.ui.progress_style.into(),
            time_right: config.player.time_right.into(),
            borders: config.ui.borders.into(),
            hide_inline_help: !config.ui.inline_help,
            replay_gain: config.playback.replaygain.into(),
            show_editions: config.library.show_editions,
            keys: label_style(icon_set),
            ..UiState::default()
        };
        let library = LibraryOptions {
            artists: config.library.artists.fixed().unwrap_or_default().into(),
            all_copies: config.library.duplicates == config::Duplicates::All,
            enter: config.library.enter.into(),
        };
        Self {
            keymap,
            theme,
            inline_theme,
            icons: Icons::new(icon_set),
            ui,
            library,
            places: Places::default(),
            warnings,
            config: config.clone(),
            config_file: PathBuf::new(),
            themes_dir: themes_dir.to_owned(),
            no_color,
            overrides: Overrides::default(),
        }
    }
}
