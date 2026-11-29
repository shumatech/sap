// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use super::*;
use sap_audio::output::DeviceInfo;

/// Makes `edit`, giving the key it changed.
fn edited(editor: &mut SettingsEditor, edit: SettingEdit) -> Option<&'static str> {
    editor.edit(edit).map(|change| change.key)
}

fn live() -> Live {
    Live {
        ui: UiState::default(),
        artists: ArtistView::Album,
        artwork: None,
        playing: None,
    }
}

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
fn every_help_line_fits_a_reasonable_terminal() {
    for spec in SETTINGS {
        let help = description(spec.key);
        assert!(
            help.chars().count() <= 120,
            "{}'s help line is {} characters: {help}",
            spec.key,
            help.chars().count()
        );
    }
}

#[test]
fn a_bare_comment_line_keeps_the_rest_for_the_file() {
    let help = description("library.track_command");
    assert!(
        help.starts_with("A command Ctrl-T runs on a track"),
        "{help}"
    );
    assert!(!help.contains("$albumartist"), "{help}");
}

#[test]
fn values_are_shown_as_the_file_spells_them() {
    let mut config = Config::default();
    config.playback.seek_small = Duration::from_secs(90);
    config.ui.mouse = false;
    let rows = SettingsEditor::new(config, Look::default()).rows(&live());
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
    assert_eq!(value("library.track_command"), ("", ""));
    assert_eq!(value("library.album_command"), ("", ""));
    assert_eq!(value("library.show_editions"), ("off", "off"));
    assert_eq!(value("ui.inline_theme"), ("same", "same"));
    assert_eq!(rows.len(), 29);
}

#[test]
fn every_choice_is_a_value_the_setting_takes() {
    for spec in SETTINGS {
        let Some(edit) = &spec.edit else {
            continue;
        };
        let Choices::Fixed(choices) = edit.choices else {
            continue;
        };
        for &choice in choices {
            let mut config = Config::default();
            assert!((edit.set)(&mut config, choice), "{}: {choice}", spec.key);
            assert_eq!((spec.value)(&config), choice, "{}", spec.key);
        }
        let mut config = Config::default();
        assert!(!(edit.set)(&mut config, "nonsense"), "{}", spec.key);
        assert!(
            choices.contains(&(spec.value)(&Config::default()).as_str()),
            "{}'s default is one of its choices",
            spec.key
        );
    }
}

fn row(editor: &SettingsEditor, key: &str) -> SettingRow {
    editor
        .rows(&live())
        .into_iter()
        .find(|row| row.key == key)
        .unwrap()
}

#[test]
fn choices_step_both_ways_and_wrap() {
    let mut editor = SettingsEditor::new(Config::default(), Look::default());
    let key = "ui.progress_style";
    let mut seen = Vec::new();
    for _ in 0..5 {
        assert_eq!(edited(&mut editor, SettingEdit::Next(key)), Some(key));
        seen.push(row(&editor, key).value);
    }
    assert_eq!(seen, ["line", "blocks", "ascii", "dots", "line"]);
    edited(&mut editor, SettingEdit::Previous(key));
    edited(&mut editor, SettingEdit::Previous(key));
    assert_eq!(row(&editor, key).value, "ascii", "back past dots, wrapping");
    assert_eq!(row(&editor, "ui.inline_help").kind, SettingKind::Toggle);
    assert_eq!(row(&editor, key).kind, SettingKind::Choice);
    assert_eq!(
        row(&editor, "playback.seek_small").kind,
        SettingKind::Duration
    );
    assert!(
        SETTINGS.iter().all(|spec| spec.edit.is_some()),
        "every setting changes here"
    );
    assert_eq!(
        edited(&mut editor, SettingEdit::Next("ui.nonexistent")),
        None
    );
}

#[test]
fn changes_are_held_until_back_to_the_files_value_and_undone_in_order() {
    let mut editor = SettingsEditor::new(Config::default(), Look::default());
    let unsaved = |editor: &SettingsEditor| {
        editor
            .rows(&live())
            .iter()
            .filter(|row| row.unsaved)
            .map(|row| row.key)
            .collect::<Vec<_>>()
    };
    edited(&mut editor, SettingEdit::Next("ui.borders"));
    edited(&mut editor, SettingEdit::Next("player.time_right"));
    edited(&mut editor, SettingEdit::Next("ui.inline_help"));
    assert_eq!(
        unsaved(&editor),
        ["ui.borders", "player.time_right", "ui.inline_help"]
    );
    // Back to the file's value: nothing to write for it.
    edited(&mut editor, SettingEdit::Next("ui.inline_help"));
    assert_eq!(unsaved(&editor), ["ui.borders", "player.time_right"]);
    assert_eq!(
        edited(&mut editor, SettingEdit::Reset("ui.borders")),
        Some("ui.borders")
    );
    assert_eq!(unsaved(&editor), ["player.time_right"]);
    assert_eq!(
        edited(&mut editor, SettingEdit::Reset("ui.borders")),
        None,
        "already the default"
    );

    // Undone newest first: the reset, the second flip, the first, time, borders.
    let undone: Vec<_> = std::iter::from_fn(|| edited(&mut editor, SettingEdit::Undo)).collect();
    assert_eq!(
        undone,
        [
            "ui.borders",
            "ui.inline_help",
            "ui.inline_help",
            "player.time_right",
            "ui.borders"
        ]
    );
    assert_eq!(unsaved(&editor), Vec::<&str>::new());
}

#[test]
fn the_history_keeps_the_last_fifty_changes() {
    let mut editor = SettingsEditor::new(Config::default(), Look::default());
    for _ in 0..60 {
        edited(&mut editor, SettingEdit::Next("ui.progress_style"));
    }
    let undone = std::iter::from_fn(|| edited(&mut editor, SettingEdit::Undo)).count();
    assert_eq!(undone, HISTORY);
}

#[test]
fn durations_step_along_the_ladder_from_between_two_and_stop_at_the_ends() {
    let mut config = Config::default();
    config.playback.seek_small = Duration::from_secs(12);
    let mut editor = SettingsEditor::new(config, Look::default());
    let key = "playback.seek_small";
    let value = |editor: &SettingsEditor| row(editor, key).value;
    edited(&mut editor, SettingEdit::Next(key));
    assert_eq!(value(&editor), "15s", "from between two, to the next");
    edited(&mut editor, SettingEdit::Previous(key));
    edited(&mut editor, SettingEdit::Previous(key));
    assert_eq!(value(&editor), "5s");
    assert_eq!(
        edited(&mut editor, SettingEdit::Previous(key)),
        None,
        "the first"
    );
    assert_eq!(
        edited(&mut editor, SettingEdit::Set(key, "1m 30s".to_owned())),
        Some(key)
    );
    assert_eq!(value(&editor), "1m 30s");
    edited(&mut editor, SettingEdit::Next(key));
    assert_eq!(value(&editor), "2m");
    edited(&mut editor, SettingEdit::Next(key));
    assert_eq!(
        edited(&mut editor, SettingEdit::Next(key)),
        None,
        "the last"
    );
    assert_eq!(value(&editor), "5m");
    assert_eq!(
        edited(&mut editor, SettingEdit::Set(key, "soon".to_owned())),
        None,
        "not a duration"
    );
    // Each a change for `u`.
    edited(&mut editor, SettingEdit::Undo);
    edited(&mut editor, SettingEdit::Undo);
    assert_eq!(value(&editor), "1m 30s");
    assert_eq!(row(&editor, key).choices, Vec::new(), "no chooser");
}

#[test]
fn a_command_is_typed_held_written_and_emptied() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("config.toml");
    fs::write(&file, DEFAULT_FILE).unwrap();
    let mut editor = SettingsEditor::new(Config::default(), Look::default());
    let key = "library.album_command";
    let shown = row(&editor, key);
    assert_eq!(shown.kind, SettingKind::Text);
    assert!(shown.choices.is_empty(), "no chooser");
    assert!(
        shown
            .hint
            .is_some_and(|hint| hint.contains("\"$@\"") && hint.contains("$albumartist")),
        "the hint has the variables: {:?}",
        shown.hint
    );
    assert!(
        row(&editor, "library.track_command")
            .hint
            .is_some_and(|hint| hint.contains("\"$path\"") && hint.contains("$filename"))
    );
    assert_eq!(
        edited(&mut editor, SettingEdit::Next(key)),
        None,
        "→ does nothing"
    );

    let command = r#"rsgain custom -a -s i "$@" && echo 'done'"#;
    assert_eq!(
        edited(&mut editor, SettingEdit::Set(key, format!("  {command} "))),
        Some(key)
    );
    assert_eq!(editor.config().library.album_command, command, "trimmed");
    assert!(row(&editor, key).unsaved);
    let changes = editor.changes();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].0, key);
    assert_eq!(changes[0].1.as_str(), Some(command), "written as a string");
    save_changes(&file, &changes).unwrap();
    editor.written();
    let loaded = Config::load(&file, false).unwrap().config;
    assert_eq!(loaded.library.album_command, command, "read back as typed");
    assert_eq!(loaded.library.track_command, "");

    assert_eq!(edited(&mut editor, SettingEdit::Reset(key)), Some(key));
    assert_eq!(editor.config().library.album_command, "", "r empties it");
    edited(&mut editor, SettingEdit::Undo);
    assert_eq!(
        editor.config().library.album_command,
        command,
        "u brings it back"
    );
}

fn device(id: &str, name: &str, is_default: bool) -> DeviceInfo {
    DeviceInfo {
        id: id.to_owned(),
        name: name.to_owned(),
        is_default,
    }
}

#[test]
fn devices_are_named_as_the_file_would_and_one_not_there_says_so() {
    let mut config = Config::default();
    config.playback.device = "pipewire:hdmi".to_owned();
    let mut editor = SettingsEditor::new(config, Look::default());
    assert!(editor.needs_devices());
    editor.set_devices(&[
        device("pipewire:usb", "USB Audio", true),
        device("pipewire:hdmi", "HDMI", false),
        device("alsa:a", "Speakers", false),
        device("alsa:b", "Speakers", false),
    ]);
    assert!(!editor.needs_devices());
    let choices = row(&editor, "playback.device").choices;
    let shown: Vec<(&str, Option<&str>)> = choices
        .iter()
        .map(|choice| (choice.value.as_str(), choice.detail.as_deref()))
        .collect();
    assert_eq!(
        shown,
        [
            ("default", None),
            ("USB Audio", Some("the system's default")),
            ("pipewire:hdmi", None),
            ("alsa:a", None),
            ("alsa:b", None),
        ],
        "by name, unless the file names it by id or two share the name"
    );
    let key = "playback.device";
    edited(&mut editor, SettingEdit::Next(key));
    assert_eq!(row(&editor, key).value, "alsa:a");

    let mut config = Config::default();
    config.playback.device = "Gone".to_owned();
    let mut editor = SettingsEditor::new(config, Look::default());
    editor.set_devices(&[device("pipewire:usb", "USB Audio", true)]);
    let choices = row(&editor, key).choices;
    assert_eq!(choices.last().unwrap().value, "Gone");
    assert_eq!(choices.last().unwrap().detail.as_deref(), Some("not found"));
}

#[test]
fn the_replaygain_sample_says_what_the_playing_track_gets() {
    use crate::config::ReplayGain as Mode;
    use sap_core::model::ReplayGain;
    let sample = |mode, playing: Option<ReplayGain>| {
        let mut config = Config::default();
        config.playback.replaygain = mode;
        let editor = SettingsEditor::new(config, Look::default());
        let row = editor
            .rows(&Live { playing, ..live() })
            .into_iter()
            .find(|row| row.key == "playback.replaygain")
            .unwrap();
        match row.sample {
            Sample::Text(text) => Some(text),
            Sample::None => None,
            other => panic!("{other:?}"),
        }
    };
    let both = ReplayGain {
        track: Some(-6.5),
        album: Some(-7.25),
        track_peak: Some(0.9),
        album_peak: Some(0.95),
    };
    let track_only = ReplayGain {
        track: Some(-2.1),
        ..ReplayGain::default()
    };
    let hot = ReplayGain {
        album: Some(9.0),
        album_peak: Some(0.5),
        ..ReplayGain::default()
    };
    let cases = [
        (Mode::Off, Some(both), None),
        (Mode::Album, None, None),
        (
            Mode::Album,
            Some(ReplayGain::default()),
            Some("this track: no ReplayGain tags"),
        ),
        (
            Mode::Album,
            Some(both),
            Some("this track: \u{2212}7.3 dB (album)"),
        ),
        (
            Mode::Track,
            Some(both),
            Some("this track: \u{2212}6.5 dB (track)"),
        ),
        (
            Mode::Album,
            Some(track_only),
            Some("this track: \u{2212}2.1 dB (track, no album gain)"),
        ),
        (
            Mode::Track,
            Some(hot),
            Some("this track: +6.0 dB (album, no track gain, held by its peak)"),
        ),
    ];
    for (mode, playing, expected) in cases {
        assert_eq!(
            sample(mode, playing).as_deref(),
            expected,
            "{mode:?}, {playing:?}"
        );
    }
    assert_eq!(
        row(
            &SettingsEditor::new(Config::default(), Look::default()),
            "playback.replaygain"
        )
        .value,
        "off"
    );
}
