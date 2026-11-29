// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The settings the Settings mode shows and changes (DESIGN.md §3.9a): one [`Spec`] a row, read
//! from and written to a [`Config`], each described by the config template's comment for its
//! key; and the [`SettingsEditor`], which holds the changes and their history, and applies them
//! to the running app.

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use humantime_serde::re::humantime;
use sap_audio::engine::PlayerCommand;
use sap_audio::output::{CpalOutput, DeviceInfo, OutputBackend};
use sap_core::model::{GainMode, GainSource, ReplayGain};
use sap_core::ports::ArtistView;
use sap_core::text::fmt_gain;
use sap_ui::component::{UiState, ViewCommand};
use sap_ui::graphics::{Artwork, ImageProtocol};
use sap_ui::intent::{ManagerMode, SettingEdit};
use sap_ui::theme::{Icons, Theme};
use sap_ui::views::{Applies, Choice, Sample, SettingKind, SettingRow};
use sap_ui::widgets::PlayerLayout;
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::settings::{Overrides, icon_set, keymap, label_style};
use super::{App, Effect};
use crate::config::template::DEFAULT_FILE;
use crate::config::{Config, Duplicates, KeymapPreset, SAME_THEME, save_changes};

/// How many changes `u` can undo, as the queue's undo does.
const HISTORY: usize = 50;

/// How a setting changes: its values in order, and how to set one in a [`Config`] (`false` for a
/// value it doesn't take).
pub(crate) struct Edit {
    pub choices: Choices,
    pub set: fn(&mut Config, &str) -> bool,
}

/// A setting's values.
pub(crate) enum Choices {
    /// These, in order.
    Fixed(&'static [&'static str]),
    /// The themes: the built-ins, then the themes directory's.
    Themes,
    /// [`SAME_THEME`], then the themes.
    InlineThemes,
    /// A duration, stepped along [`LADDER`], or typed.
    Duration,
    /// The output devices: `default`, then the backend's.
    Devices,
    /// Any text, typed.
    Text,
}

/// The output devices there are, for Settings to list.
pub trait DeviceList {
    /// The devices.
    ///
    /// # Errors
    ///
    /// The audio system can't be asked.
    fn devices(&self) -> Result<Vec<DeviceInfo>, String>;
}

impl DeviceList for CpalOutput {
    fn devices(&self) -> Result<Vec<DeviceInfo>, String> {
        OutputBackend::devices(self).map_err(|error| error.to_string())
    }
}

/// The seek steps `→` and `←` go through, in seconds.
const LADDER: &[u64] = &[5, 10, 15, 30, 60, 120, 300];

impl Edit {
    /// Whether it's an on/off.
    fn toggle(&self) -> bool {
        matches!(self.choices, Choices::Fixed(choices) if choices == ON_OFF)
    }
}

/// What [`SettingsEditor::edit`] changed.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Change {
    /// The setting.
    pub key: &'static str,
    /// Its value before.
    before: String,
    /// Whether it went on the history.
    recorded: bool,
    /// The history's entry an undo took, to put back if the undo is taken back.
    undone: Option<String>,
    /// Whether the running app has still to follow it (a kept try already does).
    pub apply: bool,
}

/// What Settings needs to know of the world outside the config.
#[derive(Debug, Clone, Default)]
pub(crate) struct Look {
    /// Where user themes are.
    pub themes_dir: PathBuf,
    /// The themes directory as the chooser shows it, with `~`.
    pub themes_label: String,
    /// Whether `NO_COLOR` holds the theme at `mono`.
    pub no_color: bool,
    /// What the command line overrides for this run.
    pub overrides: Overrides,
}

/// One setting.
pub(crate) struct Spec {
    /// Its key in the config file.
    pub key: &'static str,
    /// The group it's listed under.
    pub group: &'static str,
    /// What it's called.
    pub label: &'static str,
    /// When a change takes effect.
    pub applies: Applies,
    /// Its value in `config`, as shown.
    pub value: fn(&Config) -> String,
    /// What's shown beside it, given the running app.
    pub sample: fn(&Config, &Live) -> Sample,
    /// How it changes here; `None` until it can be applied.
    pub edit: Option<Edit>,
    /// A line the footer adds under the description, and the prompt shows under the field.
    pub hint: Option<&'static str>,
}

const APPEARANCE: &str = "Appearance";
const PLAYER: &str = "Player";
const INLINE: &str = "Inline player";
const PLAYBACK: &str = "Playback";
const LIBRARY: &str = "Library";
const PLAYLISTS: &str = "Playlists";

const ON_OFF: &[&str] = &["on", "off"];

const fn spec(
    key: &'static str,
    group: &'static str,
    label: &'static str,
    value: fn(&Config) -> String,
) -> Spec {
    Spec {
        key,
        group,
        label,
        applies: Applies::Now,
        value,
        sample: |_, _| Sample::None,
        edit: None,
        hint: None,
    }
}

const fn applies(mut spec: Spec, applies: Applies) -> Spec {
    spec.applies = applies;
    spec
}

const fn sample(mut spec: Spec, sample: fn(&Config, &Live) -> Sample) -> Spec {
    spec.sample = sample;
    spec
}

const fn edit(
    mut spec: Spec,
    choices: &'static [&'static str],
    set: fn(&mut Config, &str) -> bool,
) -> Spec {
    spec.edit = Some(Edit {
        choices: Choices::Fixed(choices),
        set,
    });
    spec
}

/// Every setting, in the order shown.
pub(crate) const SETTINGS: &[Spec] = &[
    Spec {
        edit: Some(Edit {
            choices: Choices::Themes,
            set: |c, v| {
                v.clone_into(&mut c.ui.theme);
                true
            },
        }),
        ..spec("ui.theme", APPEARANCE, "Theme", |c| c.ui.theme.clone())
    },
    edit(
        sample(
            spec("ui.icons", APPEARANCE, "Icons", |c| text(&c.ui.icons)),
            |_, _| Sample::Icons,
        ),
        &["unicode", "ascii", "nerd"],
        |c, v| set(&mut c.ui.icons, v),
    ),
    edit(
        sample(
            spec("ui.artwork", APPEARANCE, "Artwork", |c| text(&c.ui.artwork)),
            |_, live| {
                Sample::Text(match live.artwork {
                    Some(Artwork::Image(ImageProtocol::Kitty)) => "kitty here".to_owned(),
                    Some(Artwork::Image(ImageProtocol::Sixel)) => "sixel here".to_owned(),
                    Some(Artwork::Image(ImageProtocol::Iterm2)) => "iterm2 here".to_owned(),
                    Some(Artwork::Blocks) => "blocks here".to_owned(),
                    Some(Artwork::Ascii) => "ascii here".to_owned(),
                    None => "none here".to_owned(),
                })
            },
        ),
        &["auto", "kitty", "sixel", "iterm2", "blocks", "ascii", "off"],
        |c, v| set(&mut c.ui.artwork, v),
    ),
    edit(
        sample(
            spec("ui.progress_style", APPEARANCE, "Progress bars", |c| {
                text(&c.ui.progress_style)
            }),
            |_, _| Sample::Progress,
        ),
        &["dots", "line", "blocks", "ascii"],
        |c, v| set(&mut c.ui.progress_style, v),
    ),
    edit(
        spec("ui.borders", APPEARANCE, "Borders", |c| text(&c.ui.borders)),
        &["full", "minimal"],
        |c, v| set(&mut c.ui.borders, v),
    ),
    edit(
        sample(
            spec("ui.keymap", APPEARANCE, "Key bindings", |c| {
                text(&c.ui.keymap)
            }),
            |c, _| match c.ui.keymap {
                KeymapPreset::Vim => Sample::Text("j k gg G in every list".to_owned()),
                KeymapPreset::Standard => Sample::None,
            },
        ),
        &["default", "vim"],
        |c, v| set(&mut c.ui.keymap, v),
    ),
    edit(
        spec("ui.mouse", APPEARANCE, "Mouse", |c| on_off(c.ui.mouse)),
        ON_OFF,
        |c, v| set_on(&mut c.ui.mouse, v),
    ),
    edit(
        sample(
            spec("player.layout", PLAYER, "Layout", |c| {
                text(&c.player.layout)
            }),
            |_, live| {
                Sample::Text(match live.ui.layout {
                    PlayerLayout::Compact => "compact now".to_owned(),
                    PlayerLayout::Expanded => "expanded now".to_owned(),
                })
            },
        ),
        &["last", "compact", "expanded"],
        |c, v| set(&mut c.player.layout, v),
    ),
    edit(
        spec("player.time_right", PLAYER, "Time after the bar", |c| {
            text(&c.player.time_right)
        }),
        &["total", "remaining"],
        |c, v| set(&mut c.player.time_right, v),
    ),
    edit(
        applies(
            spec("ui.start", INLINE, "Start in", |c| text(&c.ui.start)),
            Applies::NextStart,
        ),
        &["last", "fullscreen", "inline"],
        |c, v| set(&mut c.ui.start, v),
    ),
    edit(
        spec("ui.inline_help", INLINE, "Help bar", |c| {
            on_off(c.ui.inline_help)
        }),
        ON_OFF,
        |c, v| set_on(&mut c.ui.inline_help, v),
    ),
    edit(
        spec("ui.inline_exit", INLINE, "On quitting", |c| {
            text(&c.ui.inline_exit)
        }),
        &["clear", "keep"],
        |c, v| set(&mut c.ui.inline_exit, v),
    ),
    Spec {
        edit: Some(Edit {
            choices: Choices::InlineThemes,
            set: |c, v| {
                v.clone_into(&mut c.ui.inline_theme);
                true
            },
        }),
        ..spec("ui.inline_theme", INLINE, "Theme", |c| {
            c.ui.inline_theme.clone()
        })
    },
    Spec {
        edit: Some(Edit {
            choices: Choices::Devices,
            set: |c, v| {
                v.clone_into(&mut c.playback.device);
                true
            },
        }),
        ..spec("playback.device", PLAYBACK, "Output device", |c| {
            c.playback.device.clone()
        })
    },
    edit(
        spec("playback.gapless", PLAYBACK, "Gapless", |c| {
            on_off(c.playback.gapless)
        }),
        ON_OFF,
        |c, v| set_on(&mut c.playback.gapless, v),
    ),
    edit(
        sample(
            spec("playback.replaygain", PLAYBACK, "ReplayGain", |c| {
                text(&c.playback.replaygain)
            }),
            replay_gain_sample,
        ),
        &["off", "track", "album"],
        |c, v| set(&mut c.playback.replaygain, v),
    ),
    Spec {
        edit: Some(Edit {
            choices: Choices::Duration,
            set: |c, v| set_duration(&mut c.playback.seek_small, v),
        }),
        ..spec("playback.seek_small", PLAYBACK, "Seek step", |c| {
            duration(c.playback.seek_small)
        })
    },
    Spec {
        edit: Some(Edit {
            choices: Choices::Duration,
            set: |c, v| set_duration(&mut c.playback.seek_large, v),
        }),
        ..spec("playback.seek_large", PLAYBACK, "Long seek step", |c| {
            duration(c.playback.seek_large)
        })
    },
    edit(
        applies(
            spec("playback.resume", PLAYBACK, "Resume at start", |c| {
                text(&c.playback.resume)
            }),
            Applies::NextStart,
        ),
        &["paused", "playing", "none"],
        |c, v| set(&mut c.playback.resume, v),
    ),
    edit(
        spec("ui.media_controls", PLAYBACK, "Media keys (MPRIS)", |c| {
            on_off(c.ui.media_controls)
        }),
        ON_OFF,
        |c, v| set_on(&mut c.ui.media_controls, v),
    ),
    edit(
        spec("library.enter", LIBRARY, "⏎ in the Library", |c| {
            text(&c.library.enter)
        }),
        &["replace", "append", "next"],
        |c, v| set(&mut c.library.enter, v),
    ),
    edit(
        spec("library.duplicates", LIBRARY, "Duplicate tracks", |c| {
            text(&c.library.duplicates)
        }),
        &["best", "all"],
        |c, v| set(&mut c.library.duplicates, v),
    ),
    edit(
        sample(
            spec("library.artists", LIBRARY, "Artists pane", |c| {
                text(&c.library.artists)
            }),
            |_, live| {
                Sample::Text(match live.artists {
                    ArtistView::Album => "album artists now".to_owned(),
                    ArtistView::Track => "track artists now".to_owned(),
                })
            },
        ),
        &["last", "album", "track"],
        |c, v| set(&mut c.library.artists, v),
    ),
    edit(
        spec("library.show_editions", LIBRARY, "Show editions", |c| {
            on_off(c.library.show_editions)
        }),
        ON_OFF,
        |c, v| set_on(&mut c.library.show_editions, v),
    ),
    edit(
        applies(
            spec(
                "library.prefer_embedded_art",
                LIBRARY,
                "Prefer embedded art",
                |c| on_off(c.library.prefer_embedded_art),
            ),
            Applies::NextRescan,
        ),
        ON_OFF,
        |c, v| set_on(&mut c.library.prefer_embedded_art, v),
    ),
    Spec {
        edit: Some(Edit {
            choices: Choices::Text,
            set: |c, v| set_text(&mut c.library.track_command, v),
        }),
        hint: Some(
            "e.g. rsgain custom -s i \"$path\" · $path $filename $dirname $title $artist $album \
             $edition $albumartist $year \"$@\"",
        ),
        ..spec("library.track_command", LIBRARY, "Track command", |c| {
            c.library.track_command.clone()
        })
    },
    Spec {
        edit: Some(Edit {
            choices: Choices::Text,
            set: |c, v| set_text(&mut c.library.album_command, v),
        }),
        hint: Some(
            "e.g. rsgain custom -a -s i \"$@\" · $dirname $album $edition $albumartist $year, \
             \"$@\" the folder's files",
        ),
        ..spec("library.album_command", LIBRARY, "Album command", |c| {
            c.library.album_command.clone()
        })
    },
    edit(
        spec("playlists.paths", PLAYLISTS, "Saved paths", |c| {
            text(&c.playlists.paths)
        }),
        &["relative", "absolute"],
        |c, v| set(&mut c.playlists.paths, v),
    ),
    edit(
        spec("playlists.upgrade", PLAYLISTS, "Play the best copy", |c| {
            on_off(c.playlists.upgrade)
        }),
        ON_OFF,
        |c, v| set_on(&mut c.playlists.upgrade, v),
    ),
];

/// What the running app shows now, for the samples.
pub(crate) struct Live {
    /// The UI's state.
    pub ui: UiState,
    /// What the Artists pane lists.
    pub artists: ArtistView,
    /// How artwork is drawn.
    pub artwork: Option<Artwork>,
    /// The playing track's ReplayGain tags, if a track is playing.
    pub playing: Option<ReplayGain>,
}

/// What ReplayGain does to the playing track: *this track: −6.5 dB (album)*. Nothing when it's
/// off or nothing's playing.
fn replay_gain_sample(config: &Config, live: &Live) -> Sample {
    let mode = GainMode::from(config.playback.replaygain);
    let Some(tags) = live.playing.filter(|_| mode != GainMode::Off) else {
        return Sample::None;
    };
    let Some(applied) = tags.applied(mode) else {
        return Sample::Text("this track: no ReplayGain tags".to_owned());
    };
    let source = match applied.source {
        GainSource::Track => "track",
        GainSource::Album => "album",
    };
    let missing = match (applied.fallback, mode) {
        (true, GainMode::Album) => ", no album gain",
        (true, _) => ", no track gain",
        (false, _) => "",
    };
    let capped = if applied.capped {
        ", held by its peak"
    } else {
        ""
    };
    Sample::Text(format!(
        "this track: {} ({source}{missing}{capped})",
        fmt_gain(applied.db)
    ))
}

fn find(key: &str) -> Option<&'static Spec> {
    SETTINGS.iter().find(|spec| spec.key == key)
}

/// The settings as the running app has them, and what's changed since the config was loaded.
pub(crate) struct SettingsEditor {
    /// The config as it was loaded: what the file says.
    loaded: Config,
    /// The config as it's running, the changes made here applied.
    config: Config,
    /// Each change's key and the value before it, the last change's last.
    history: VecDeque<(&'static str, String)>,
    /// The world outside the config.
    look: Look,
    /// The themes to choose from.
    themes: Vec<String>,
    /// The output devices, each as `playback.device` would name it and what to say of it, once
    /// they've been read.
    devices: Option<Vec<Choice>>,
}

impl SettingsEditor {
    /// The editor for `config`, as loaded from the file, in `look`.
    pub(crate) fn new(config: Config, look: Look) -> Self {
        Self {
            loaded: config.clone(),
            config,
            history: VecDeque::new(),
            themes: theme_names(&look.themes_dir),
            look,
            devices: None,
        }
    }

    /// Whether the output devices are still to be read.
    pub(crate) const fn needs_devices(&self) -> bool {
        self.devices.is_none()
    }

    /// The output devices there are. Each is named as `playback.device` names it: by its
    /// description, unless two share one, or the file names it by its id; the system's default
    /// says so.
    pub(crate) fn set_devices(&mut self, devices: &[DeviceInfo]) {
        let current = &self.config.playback.device;
        let shared = |name: &str| devices.iter().filter(|device| device.name == name).count() > 1;
        self.devices = Some(
            devices
                .iter()
                .map(|device| Choice {
                    value: if device.id == *current || shared(&device.name) {
                        device.id.clone()
                    } else {
                        device.name.clone()
                    },
                    detail: device.is_default.then(|| "the system's default".to_owned()),
                })
                .collect(),
        );
    }

    /// The devices to choose from: `default`, the devices read, and the one in the file if it
    /// isn't there now.
    fn device_choices(&self) -> Vec<Choice> {
        let mut choices = vec![Choice {
            value: "default".to_owned(),
            detail: None,
        }];
        choices.extend(self.devices.iter().flatten().cloned());
        let current = &self.config.playback.device;
        if !choices.iter().any(|choice| choice.value == *current) {
            choices.push(Choice {
                value: current.clone(),
                detail: Some("not found".to_owned()),
            });
        }
        choices
    }

    /// The world outside the config.
    pub(crate) const fn look(&self) -> &Look {
        &self.look
    }

    /// The command line's `--theme` no longer holds for the full screen: a theme was chosen
    /// here.
    pub(crate) fn theme_chosen(&mut self) {
        self.look.overrides.theme = None;
    }

    /// The command line's `--theme` no longer holds for the inline player: its theme was chosen
    /// here.
    pub(crate) fn inline_theme_chosen(&mut self) {
        self.look.overrides.inline_theme = None;
    }

    /// The command line's `--no-art` no longer holds: artwork was chosen here.
    pub(crate) fn artwork_chosen(&mut self) {
        self.look.overrides.no_art = false;
    }

    /// What a row says of the command line or `NO_COLOR`, for `key`.
    fn note(&self, key: &str) -> Option<String> {
        let overrides = &self.look.overrides;
        match key {
            "ui.theme" | "ui.inline_theme" if self.look.no_color => {
                Some("mono while NO_COLOR is set".to_owned())
            }
            "ui.theme" => overrides
                .theme
                .as_ref()
                .map(|theme| format!("--theme {theme} this run")),
            "ui.inline_theme" => overrides
                .inline_theme
                .as_ref()
                .map(|theme| format!("--theme {theme} this run")),
            "ui.artwork" if overrides.no_art => Some("--no-art this run".to_owned()),
            "ui.start" => overrides.display.map(|flag| format!("{flag} this run")),
            _ => None,
        }
    }

    /// `spec`'s values for the chooser: a choice's (a user theme saying where it's from); none
    /// for an on/off or a setting that doesn't change here.
    fn row_choices(&self, spec: &Spec) -> Vec<Choice> {
        let Some(edit) = spec.edit.as_ref().filter(|edit| {
            !edit.toggle() && !matches!(edit.choices, Choices::Duration | Choices::Text)
        }) else {
            return Vec::new();
        };
        if matches!(edit.choices, Choices::Devices) {
            return self.device_choices();
        }
        let builtins: Vec<&str> = sap_ui::theme::builtin_names().collect();
        self.choices(edit)
            .into_iter()
            .map(|value| Choice {
                detail: (matches!(edit.choices, Choices::Themes | Choices::InlineThemes)
                    && !builtins.contains(&value.as_str())
                    && value != SAME_THEME)
                    .then(|| self.look.themes_label.clone()),
                value,
            })
            .collect()
    }

    /// `edit`'s values.
    fn choices(&self, edit: &Edit) -> Vec<String> {
        match edit.choices {
            Choices::Fixed(choices) => choices.iter().map(|&choice| choice.to_owned()).collect(),
            Choices::Themes => self.themes.clone(),
            // A theme file named `same` can't be chosen here: `same` is the full screen's.
            Choices::InlineThemes => std::iter::once(SAME_THEME.to_owned())
                .chain(
                    self.themes
                        .iter()
                        .filter(|&name| name != SAME_THEME)
                        .cloned(),
                )
                .collect(),
            Choices::Duration => LADDER
                .iter()
                .map(|&seconds| duration(Duration::from_secs(seconds)))
                .collect(),
            Choices::Devices => self
                .device_choices()
                .into_iter()
                .map(|choice| choice.value)
                .collect(),
            Choices::Text => Vec::new(),
        }
    }

    /// The config as it's running.
    pub(crate) const fn config(&self) -> &Config {
        &self.config
    }

    /// The settings as Settings shows them, `live` being what the app shows now.
    pub(crate) fn rows(&self, live: &Live) -> Vec<SettingRow> {
        let defaults = Config::default();
        SETTINGS
            .iter()
            .map(|spec| {
                let value = (spec.value)(&self.config);
                SettingRow {
                    key: spec.key,
                    group: spec.group,
                    label: spec.label,
                    default: (spec.value)(&defaults),
                    description: description(spec.key).to_owned(),
                    applies: spec.applies,
                    sample: (spec.sample)(&self.config, live),
                    kind: match &spec.edit {
                        None => SettingKind::Fixed,
                        Some(edit) if edit.toggle() => SettingKind::Toggle,
                        Some(Edit {
                            choices: Choices::Duration,
                            ..
                        }) => SettingKind::Duration,
                        Some(Edit {
                            choices: Choices::Text,
                            ..
                        }) => SettingKind::Text,
                        Some(_) => SettingKind::Choice,
                    },
                    note: self.note(spec.key),
                    choices: self.row_choices(spec),
                    hint: spec.hint,
                    unsaved: value != (spec.value)(&self.loaded),
                    value,
                }
            })
            .collect()
    }

    /// Each setting changed from the file's value, with its value as the file spells it: an
    /// on/off as `true`/`false`, the rest as text.
    pub(crate) fn changes(&self) -> Vec<(&'static str, toml_edit::Value)> {
        SETTINGS
            .iter()
            .filter_map(|spec| {
                let value = (spec.value)(&self.config);
                if value == (spec.value)(&self.loaded) {
                    return None;
                }
                let toggle = spec.edit.as_ref().is_some_and(Edit::toggle);
                Some((
                    spec.key,
                    if toggle {
                        toml_edit::Value::from(value == "on")
                    } else {
                        toml_edit::Value::from(value)
                    },
                ))
            })
            .collect()
    }

    /// The changes were written: the file has the running values now. The history stays, so
    /// `u` goes on undoing.
    pub(crate) fn written(&mut self) {
        self.loaded = self.config.clone();
    }

    /// Makes `edit`, saying what changed; `None` if nothing did.
    pub(crate) fn edit(&mut self, edit: SettingEdit) -> Option<Change> {
        let (key, value, record) = match edit {
            SettingEdit::Undo => {
                let (key, value) = self.history.pop_back()?;
                let before = (find(key)?.value)(&self.config);
                self.set(key, &value);
                return Some(Change {
                    key,
                    before,
                    recorded: false,
                    undone: Some(value),
                    apply: true,
                });
            }
            SettingEdit::Keep(key, from) => {
                // Tried already: one change, from the value before the chooser.
                let now = (find(key)?.value)(&self.config);
                if now == from {
                    return None;
                }
                self.record(key, from);
                return Some(Change {
                    key,
                    before: now,
                    recorded: true,
                    undone: None,
                    apply: false,
                });
            }
            SettingEdit::Next(key) => (key, self.step(key, true)?, true),
            SettingEdit::Previous(key) => (key, self.step(key, false)?, true),
            SettingEdit::Reset(key) => (key, (find(key)?.value)(&Config::default()), true),
            SettingEdit::Set(key, value) => (key, value, true),
            SettingEdit::Try(key, value) => (key, value, false),
        };
        let before = (find(key)?.value)(&self.config);
        if value == before || !self.set(key, &value) {
            return None;
        }
        if record {
            self.record(key, before.clone());
        }
        Some(Change {
            key,
            before,
            recorded: record,
            undone: None,
            apply: true,
        })
    }

    /// Takes `change` back: the value before it, and the history as it was. For a change that
    /// can't be made (a theme that won't load).
    pub(crate) fn revert(&mut self, change: &Change) {
        self.set(change.key, &change.before);
        if change.recorded {
            self.history.pop_back();
        }
        if let Some(value) = &change.undone {
            self.history.push_back((change.key, value.clone()));
        }
    }

    /// Puts `key`'s value before a change on the history, for `u`.
    fn record(&mut self, key: &'static str, before: String) {
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back((key, before));
    }

    /// The value after (or before) `key`'s current one, wrapping.
    fn step(&self, key: &str, forward: bool) -> Option<String> {
        let spec = find(key)?;
        let edit = spec.edit.as_ref()?;
        if matches!(edit.choices, Choices::Duration) {
            return ladder_step(&(spec.value)(&self.config), forward);
        }
        let choices = self.choices(edit);
        let current = (spec.value)(&self.config);
        let len = choices.len();
        if choices.is_empty() {
            return None;
        }
        let at = choices.iter().position(|choice| *choice == current);
        let next = match (at, forward) {
            (Some(at), true) => (at + 1) % len,
            (Some(at), false) => (at + len - 1) % len,
            (None, _) => 0,
        };
        Some(choices[next].clone())
    }

    /// Sets `key` to `value` in the running config.
    fn set(&mut self, key: &str, value: &str) -> bool {
        find(key)
            .and_then(|spec| spec.edit.as_ref())
            .is_some_and(|edit| (edit.set)(&mut self.config, value))
    }
}

impl App {
    /// Makes a change asked for in Settings, applying it to the running app.
    pub(super) fn edit_setting(&mut self, edit: SettingEdit) -> Vec<Effect> {
        self.read_devices();
        let Some(change) = self.editor.edit(edit) else {
            return Vec::new();
        };
        let key = change.key;
        let config = self.editor.config();
        let ui = &mut self.state.ui;
        let mut effects = Vec::new();
        let mut failed = None;
        // A kept try was followed as it was tried.
        let apply = if change.apply { key } else { "" };
        match apply {
            "ui.theme" => match load_theme(&config.ui.theme, self.editor.look()) {
                Ok(theme) => self.theme = theme,
                Err(message) => failed = Some(message),
            },
            "ui.inline_theme" => match config.ui.inline_theme() {
                None => self.inline_theme = None,
                Some(name) => match load_theme(name, self.editor.look()) {
                    Ok(theme) => self.inline_theme = Some(theme),
                    Err(message) => failed = Some(message),
                },
            },
            "ui.icons" => {
                let set = icon_set(config.ui.icons);
                self.icons = Icons::new(set);
                ui.keys = label_style(set);
            }
            "ui.keymap" => self.keymap = keymap(config).0,
            "ui.artwork" => effects.push(Effect::Artwork(config.ui.artwork)),
            "ui.mouse" => effects.push(Effect::Mouse(config.ui.mouse)),
            "ui.media_controls" => effects.push(Effect::MediaControls(config.ui.media_controls)),
            "ui.progress_style" => ui.progress = config.ui.progress_style.into(),
            "ui.borders" => ui.borders = config.ui.borders.into(),
            "player.layout" => {
                if let Some(layout) = config.player.layout.fixed() {
                    ui.layout = layout.into();
                }
            }
            "player.time_right" => ui.time_right = config.player.time_right.into(),
            "ui.inline_help" => ui.hide_inline_help = !config.ui.inline_help,
            "library.show_editions" => ui.show_editions = config.library.show_editions,
            "ui.inline_exit" => effects.push(Effect::InlineExit(config.ui.inline_exit.into())),
            "playback.gapless" => self
                .executor
                .set_gapless(config.playback.gapless, &self.state),
            "playback.replaygain" => {
                let mode = config.playback.replaygain.into();
                ui.replay_gain = mode;
                self.executor.set_replay_gain(mode, &self.state);
            }
            "playback.device" => {
                let device = &config.playback.device;
                self.player.send(PlayerCommand::SetDevice(
                    Some(device.clone()).filter(|device| device != "default"),
                ));
            }
            "playback.seek_small" | "playback.seek_large" => self
                .executor
                .set_seek_steps(config.playback.seek_small, config.playback.seek_large),
            "library.enter" | "library.duplicates" | "library.artists" => {
                let library = &config.library;
                self.screen.command(
                    ManagerMode::Library,
                    ViewCommand::LibraryOptions {
                        enter: library.enter.into(),
                        all_copies: library.duplicates == Duplicates::All,
                        artists: library.artists.fixed().map(Into::into),
                    },
                );
                self.playlists.set_options(
                    config.playlists.paths.into(),
                    config.playlists.upgrade,
                    library.duplicates == Duplicates::All,
                );
            }
            "playlists.paths" | "playlists.upgrade" => self.playlists.set_options(
                config.playlists.paths.into(),
                config.playlists.upgrade,
                config.library.duplicates == Duplicates::All,
            ),
            // The rest wait for the next start or rescan.
            _ => {}
        }
        if let Some(message) = failed {
            // Back as it was; the value isn't taken.
            self.editor.revert(&change);
            tracing::warn!("{message}");
            self.state.toasts.error(message);
        } else if key == "ui.theme" {
            self.editor.theme_chosen();
        } else if key == "ui.inline_theme" {
            self.editor.inline_theme_chosen();
        } else if key == "ui.artwork" {
            self.editor.artwork_chosen();
        }
        self.read_settings();
        self.dirty = true;
        effects
    }

    /// Whether Settings is on screen.
    pub(super) fn settings_shown(&self) -> bool {
        self.state.ui.mode == ManagerMode::Settings && !self.state.ui.inline
    }

    /// Writes the settings changed to the config file once Settings is done with them
    /// (DESIGN.md §3.9a): when it stops showing (`was_shown` before this update), and when sap
    /// quits or is suspended. A toast says what was written, or why nothing was; then the
    /// changes stay held until Settings is left again.
    pub(super) fn write_settings(&mut self, was_shown: bool, effects: &[Effect]) {
        let left = was_shown && !self.settings_shown();
        let stopping = self.state.quit || effects.contains(&Effect::Suspend);
        if !(left || stopping) || self.config_file.as_os_str().is_empty() {
            return;
        }
        let changes = self.editor.changes();
        if changes.is_empty() {
            return;
        }
        match save_changes(&self.config_file, &changes) {
            Ok(()) => {
                self.editor.written();
                self.read_settings();
                let count = changes.len();
                let settings = if count == 1 { "setting" } else { "settings" };
                self.state
                    .toasts
                    .info(format!("Saved {count} {settings} to {}", self.config_label));
            }
            Err(error) => {
                tracing::warn!("can't save the settings: {error}");
                self.state.toasts.error(format!(
                    "Couldn't save settings: {error}; they're kept until you leave Settings again"
                ));
            }
        }
    }

    /// Reads the output devices, the first time Settings needs them.
    fn read_devices(&mut self) {
        if !self.editor.needs_devices() {
            return;
        }
        let Some(list) = &self.devices else {
            return;
        };
        let devices = list.devices().unwrap_or_else(|error| {
            tracing::warn!("can't list the output devices: {error}");
            Vec::new()
        });
        self.editor.set_devices(&devices);
    }

    /// The engine wouldn't open `device` (`None` for the default) and kept `kept`: says why,
    /// and puts the setting back if it still asks for it.
    pub(super) fn device_refused(
        &mut self,
        device: Option<&str>,
        kept: Option<&str>,
        reason: &str,
    ) {
        let asked = device.unwrap_or("default");
        let name = device.unwrap_or("the default device");
        tracing::warn!("can't open the output device {name}: {reason}");
        self.state
            .toasts
            .error(format!("Couldn't open {name}: {reason}"));
        if self.editor.config().playback.device == asked {
            // Not applied: the engine has the kept one already.
            let kept = kept.unwrap_or("default").to_owned();
            self.editor.edit(SettingEdit::Try("playback.device", kept));
            self.read_settings();
        }
    }

    /// What Settings shows, read again from the editor and the running app.
    pub(super) fn read_settings(&mut self) {
        if self.settings_shown() {
            self.read_devices();
        }
        let live = Live {
            ui: self.state.ui,
            artists: self
                .screen
                .remember()
                .library
                .artist_view
                .unwrap_or_default(),
            artwork: self.artwork_shown,
            playing: self
                .state
                .playing
                .as_ref()
                .map(|entry| entry.track.replay_gain),
        };
        self.settings = self.editor.rows(&live);
    }
}

/// The theme `name` as Settings chooses it in `look`, its warnings logged, or what to say when it
/// can't be loaded.
fn load_theme(name: &str, look: &Look) -> Result<Theme, String> {
    match Theme::choose(name, &look.themes_dir, look.no_color) {
        Ok(loaded) => {
            for warning in loaded.warnings {
                tracing::warn!("theme \"{name}\": {warning}");
            }
            Ok(loaded.theme)
        }
        Err(error) => Err(format!("Couldn't load the theme \"{name}\": {error}")),
    }
}

/// The themes to choose from: the built-ins, then the `.toml` files in `dir` that aren't named as
/// a built-in, in order.
fn theme_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = sap_ui::theme::builtin_names().map(str::to_owned).collect();
    let mut found: Vec<String> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension()? != "toml" {
                return None;
            }
            path.file_stem()?.to_str().map(str::to_owned)
        })
        .filter(|name| !names.contains(name))
        .collect();
    found.sort_by(|a, b| sap_core::text::natural_cmp(a, b));
    names.extend(found);
    names
}

/// What the config template's comment says `key` does; empty when it has none.
pub(crate) fn description(key: &str) -> &'static str {
    descriptions().get(key).map_or("", String::as_str)
}

/// Every key's comment in the config template, by `table.key`: the comment lines right above it,
/// joined, or the key before it's when it has none (`seek_large` shares `seek_small`'s). A bare
/// `#` line ends it: the lines after it are details only the file shows.
fn descriptions() -> &'static HashMap<String, String> {
    static DESCRIPTIONS: OnceLock<HashMap<String, String>> = OnceLock::new();
    DESCRIPTIONS.get_or_init(|| {
        let mut found = HashMap::new();
        let mut table = String::new();
        let mut comment: Vec<&str> = Vec::new();
        let mut details = false;
        let mut last = String::new();
        for line in DEFAULT_FILE.lines() {
            let line = line.trim();
            if let Some(name) = line
                .strip_prefix('[')
                .and_then(|line| line.strip_suffix(']'))
            {
                name.clone_into(&mut table);
                comment.clear();
                details = false;
                last.clear();
            } else if let Some(text) = line.strip_prefix('#') {
                let text = text.trim();
                if text.is_empty() {
                    details = true;
                } else if !details {
                    comment.push(text);
                }
            } else if let Some((key, _)) = line.split_once('=') {
                if !comment.is_empty() {
                    last = comment.join(" ");
                }
                comment.clear();
                details = false;
                let key = key.trim().trim_matches('"');
                found.insert(format!("{table}.{key}"), last.clone());
            } else {
                comment.clear();
                details = false;
            }
        }
        found
    })
}

/// A value as the config file spells it: `"dots"` is `dots`.
fn text<T: Serialize>(value: &T) -> String {
    match toml::Value::try_from(value) {
        Ok(toml::Value::String(text)) => text,
        Ok(other) => other.to_string(),
        Err(_) => String::new(),
    }
}

/// Sets `field` to the value the file spells `text`.
fn set<T: DeserializeOwned>(field: &mut T, text: &str) -> bool {
    match toml::Value::String(text.to_owned()).try_into() {
        Ok(value) => {
            *field = value;
            true
        }
        Err(_) => false,
    }
}

/// The ladder's step after (or before) `current`, from a value between two to the next one; none
/// past the ends.
fn ladder_step(current: &str, forward: bool) -> Option<String> {
    let now = humantime::parse_duration(current).ok()?.as_secs();
    let next = if forward {
        LADDER.iter().find(|&&step| step > now)
    } else {
        LADDER.iter().rev().find(|&&step| step < now)
    };
    next.map(|&seconds| duration(Duration::from_secs(seconds)))
}

/// Sets `field` to the duration `text` spells (`1m 30s`).
fn set_duration(field: &mut Duration, text: &str) -> bool {
    match humantime::parse_duration(text.trim()) {
        Ok(value) => {
            *field = value;
            true
        }
        Err(_) => false,
    }
}

/// Sets `field` to `text`, without the spaces around it.
fn set_text(field: &mut String, text: &str) -> bool {
    text.trim().clone_into(field);
    true
}

fn set_on(field: &mut bool, text: &str) -> bool {
    match text {
        "on" => *field = true,
        "off" => *field = false,
        _ => return false,
    }
    true
}

fn on_off(on: bool) -> String {
    if on { "on" } else { "off" }.to_owned()
}

/// A duration as the config file takes it: `10s`, `1m 30s`.
fn duration(duration: Duration) -> String {
    humantime::format_duration(duration).to_string()
}

#[cfg(test)]
mod tests;
