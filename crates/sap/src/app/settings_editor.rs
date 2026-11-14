// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The settings the Settings mode shows (DESIGN.md §3.9a): one [`Spec`] a row, read from the
//! running [`Config`], each described by the config template's comment for its key.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;

use humantime_serde::re::humantime;
use sap_ui::views::{Applies, Sample, SettingRow};
use serde::Serialize;

use crate::config::Config;
use crate::config::template::DEFAULT_FILE;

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
    /// What's shown beside it.
    pub sample: fn(&Config) -> Sample,
}

const APPEARANCE: &str = "Appearance";
const PLAYER: &str = "Player";
const INLINE: &str = "Inline player";
const PLAYBACK: &str = "Playback";
const LIBRARY: &str = "Library";
const PLAYLISTS: &str = "Playlists";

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
        sample: |_| Sample::None,
    }
}

const fn applies(mut spec: Spec, applies: Applies) -> Spec {
    spec.applies = applies;
    spec
}

const fn sample(mut spec: Spec, sample: fn(&Config) -> Sample) -> Spec {
    spec.sample = sample;
    spec
}

/// Every setting, in the order shown. ReplayGain, inline history and source watching join with
/// the steps that build them.
pub(crate) const SETTINGS: &[Spec] = &[
    spec("ui.theme", APPEARANCE, "Theme", |c| c.ui.theme.clone()),
    sample(
        spec("ui.icons", APPEARANCE, "Icons", |c| text(&c.ui.icons)),
        |_| Sample::Icons,
    ),
    spec("ui.artwork", APPEARANCE, "Artwork", |c| text(&c.ui.artwork)),
    sample(
        spec("ui.progress_style", APPEARANCE, "Progress bars", |c| {
            text(&c.ui.progress_style)
        }),
        |_| Sample::Progress,
    ),
    spec("ui.borders", APPEARANCE, "Borders", |c| text(&c.ui.borders)),
    spec("ui.keymap", APPEARANCE, "Key bindings", |c| {
        text(&c.ui.keymap)
    }),
    spec("ui.mouse", APPEARANCE, "Mouse", |c| on_off(c.ui.mouse)),
    spec("player.layout", PLAYER, "Layout", |c| {
        text(&c.player.layout)
    }),
    spec("player.time_right", PLAYER, "Time after the bar", |c| {
        text(&c.player.time_right)
    }),
    applies(
        spec("ui.start", INLINE, "Start in", |c| text(&c.ui.start)),
        Applies::NextStart,
    ),
    spec("ui.inline_help", INLINE, "Help bar", |c| {
        on_off(c.ui.inline_help)
    }),
    spec("ui.inline_exit", INLINE, "On quitting", |c| {
        text(&c.ui.inline_exit)
    }),
    spec("playback.device", PLAYBACK, "Output device", |c| {
        c.playback.device.clone()
    }),
    spec("playback.gapless", PLAYBACK, "Gapless", |c| {
        on_off(c.playback.gapless)
    }),
    spec("playback.seek_small", PLAYBACK, "Seek step", |c| {
        duration(c.playback.seek_small)
    }),
    spec("playback.seek_large", PLAYBACK, "Long seek step", |c| {
        duration(c.playback.seek_large)
    }),
    applies(
        spec("playback.resume", PLAYBACK, "Resume at start", |c| {
            text(&c.playback.resume)
        }),
        Applies::NextStart,
    ),
    spec("ui.media_controls", PLAYBACK, "Media keys (MPRIS)", |c| {
        on_off(c.ui.media_controls)
    }),
    spec("library.enter", LIBRARY, "⏎ in the Library", |c| {
        text(&c.library.enter)
    }),
    spec("library.duplicates", LIBRARY, "Duplicate tracks", |c| {
        text(&c.library.duplicates)
    }),
    spec("library.artists", LIBRARY, "Artists pane", |c| {
        text(&c.library.artists)
    }),
    applies(
        spec(
            "library.prefer_embedded_art",
            LIBRARY,
            "Prefer embedded art",
            |c| on_off(c.library.prefer_embedded_art),
        ),
        Applies::NextRescan,
    ),
    spec("playlists.paths", PLAYLISTS, "Saved paths", |c| {
        text(&c.playlists.paths)
    }),
    spec("playlists.upgrade", PLAYLISTS, "Play the best copy", |c| {
        on_off(c.playlists.upgrade)
    }),
];

/// The settings as Settings shows them, from `config`.
pub(crate) fn rows(config: &Config) -> Vec<SettingRow> {
    let defaults = Config::default();
    SETTINGS
        .iter()
        .map(|spec| SettingRow {
            key: spec.key,
            group: spec.group,
            label: spec.label,
            value: (spec.value)(config),
            default: (spec.value)(&defaults),
            description: description(spec.key).to_owned(),
            applies: spec.applies,
            sample: (spec.sample)(config),
        })
        .collect()
}

/// What the config template's comment says `key` does; empty when it has none.
pub(crate) fn description(key: &str) -> &'static str {
    descriptions().get(key).map_or("", String::as_str)
}

/// Every key's comment in the config template, by `table.key`: the comment lines right above it,
/// joined, or the key before it's when it has none (`seek_large` shares `seek_small`'s).
fn descriptions() -> &'static HashMap<String, String> {
    static DESCRIPTIONS: OnceLock<HashMap<String, String>> = OnceLock::new();
    DESCRIPTIONS.get_or_init(|| {
        let mut found = HashMap::new();
        let mut table = String::new();
        let mut comment: Vec<&str> = Vec::new();
        let mut last = String::new();
        for line in DEFAULT_FILE.lines() {
            let line = line.trim();
            if let Some(name) = line
                .strip_prefix('[')
                .and_then(|line| line.strip_suffix(']'))
            {
                name.clone_into(&mut table);
                comment.clear();
                last.clear();
            } else if let Some(text) = line.strip_prefix('#') {
                comment.push(text.trim());
            } else if let Some((key, _)) = line.split_once('=') {
                if !comment.is_empty() {
                    last = comment.join(" ");
                }
                comment.clear();
                let key = key.trim().trim_matches('"');
                found.insert(format!("{table}.{key}"), last.clone());
            } else {
                comment.clear();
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

fn on_off(on: bool) -> String {
    if on { "on" } else { "off" }.to_owned()
}

/// A duration as the config file takes it: `10s`, `1m 30s`.
fn duration(duration: Duration) -> String {
    humantime::format_duration(duration).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_is_a_key_of_the_template_with_a_comment() {
        for spec in SETTINGS {
            assert!(
                !description(spec.key).is_empty(),
                "{} has no comment in the template",
                spec.key
            );
        }
        assert_eq!(
            description("playback.seek_large"),
            description("playback.seek_small"),
            "a key without its own comment shares the one above"
        );
        assert_eq!(description("ui.nonexistent"), "");
    }

    #[test]
    fn values_are_shown_as_the_file_spells_them() {
        let mut config = Config::default();
        config.playback.seek_small = Duration::from_secs(90);
        config.ui.mouse = false;
        let rows = rows(&config);
        let value = |key: &str| {
            rows.iter()
                .find(|row| row.key == key)
                .map(|row| (row.value.as_str(), row.default.as_str()))
                .unwrap()
        };
        assert_eq!(value("playback.seek_small"), ("1m 30s", "10s"));
        assert_eq!(value("playback.seek_large"), ("1m", "1m"));
        assert_eq!(value("ui.mouse"), ("off", "on"));
        assert_eq!(value("ui.keymap"), ("default", "default"));
        assert_eq!(value("ui.start"), ("last", "last"));
        assert_eq!(value("player.layout"), ("last", "last"));
        assert_eq!(value("library.enter"), ("replace", "replace"));
        assert_eq!(value("playback.device"), ("default", "default"));
        assert_eq!(rows.len(), 24);
    }
}
