// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The behavior settings, changed in Settings and applied at once (DESIGN.md §3.9a).

use std::fs;

use super::library::library_harness;
use super::*;

/// From Settings' first row to the setting with `key`.
fn to(harness: &mut AppHarness, key: &str) {
    let index = harness
        .app()
        .settings
        .iter()
        .position(|row| row.key == key)
        .unwrap();
    harness.keys("5 home");
    for _ in 0..index {
        harness.keys("down");
    }
}

#[test]
fn enter_in_the_library_does_what_settings_says_from_then_on() {
    let mut harness = library_harness(&Config::default());
    to(&mut harness, "library.enter");
    harness.keys("right");
    harness.queue(vec![track("Limelight", 259)]);
    harness.keys("1 enter");
    assert_eq!(
        titles(&harness),
        ["Limelight", "Pigs on the Wing", "Dogs"],
        "appended"
    );
}

#[test]
fn a_fixed_artists_view_switches_now_and_t_still_toggles() {
    let mut harness = library_harness(&Config::default());
    to(&mut harness, "library.artists");
    // last → album (as it is) → track.
    harness.keys("right right");
    assert!(harness.snapshot(100, 34).contains("track artists now"));
    harness.keys("1");
    assert!(harness.snapshot(100, 30).contains("Track artists"));
    harness.keys("t 5");
    assert!(harness.snapshot(100, 34).contains("album artists now"));
    // Back to `last`: the pane stays as it is.
    harness.keys("right");
    let screen = harness.snapshot(100, 34);
    assert!(screen.contains("album artists now"), "{screen}");
    assert!(!screen.contains("unsaved"), "{screen}");
}

#[test]
fn every_copy_shows_once_duplicates_are_set_to_all() {
    let mut harness = library_harness(&Config::default());
    let music = sap_core::model::SourceId(1);
    let mut copy = library_track("Rush", "Moving Pictures", 1, "Tom Sawyer");
    copy.locator = Locator::File("/music/Rush/Moving Pictures/01 Tom Sawyer.mp3".into());
    let copy = harness.library().add(music, copy);
    harness.library().set_preferred(copy, false);
    let copies = |harness: &mut AppHarness| {
        harness.keys("1 home down down right right");
        harness.snapshot(100, 30).matches("Tom Sawyer").count()
    };
    assert_eq!(copies(&mut harness), 1, "the best copy only");
    to(&mut harness, "library.duplicates");
    harness.keys("right");
    assert_eq!(copies(&mut harness), 2, "every copy");
}

#[test]
fn gapless_on_loads_the_next_track_early_and_off_stops_it() {
    let mut config = Config::default();
    config.playback.gapless = false;
    let mut harness = AppHarness::with_config(&config);
    harness.playing(vec![track("A", 200), track("B", 200)], secs(10));
    harness.take_commands();
    to(&mut harness, "playback.gapless");
    harness.keys("enter");
    let commands = harness.take_commands();
    assert!(
        matches!(
            &commands[..],
            [PlayerCommand::SetNext(Some(next))]
                if next.locator.as_path().is_some_and(|path| path.ends_with("B.flac"))
        ),
        "{commands:?}"
    );
    harness.keys("enter");
    assert_eq!(harness.take_commands(), [PlayerCommand::SetNext(None)]);
}

#[test]
fn what_inline_mode_leaves_on_quitting_goes_to_the_terminal() {
    let mut harness = AppHarness::new();
    to(&mut harness, "ui.inline_exit");
    harness.take_effects();
    harness.keys("right");
    assert_eq!(
        harness.take_effects(),
        [Effect::InlineExit(sap_ui::terminal::InlineExit::Keep)]
    );
}

#[test]
fn saved_playlists_write_paths_as_settings_says() {
    // The harness's store writes absolute paths; relative is chosen here.
    let mut harness = AppHarness::new();
    harness.queue(vec![track("Tom Sawyer", 276)]);
    to(&mut harness, "playlists.paths");
    harness.keys("right right 2 w R e l enter");
    let text = fs::read_to_string(harness.playlist_dir().join("Rel.m3u8")).unwrap();
    let entry = text.lines().find(|line| !line.starts_with('#')).unwrap();
    assert!(
        entry.starts_with("..") && entry.ends_with("music/Rush/Moving Pictures/Tom Sawyer.flac"),
        "{text}"
    );
}

/// A harness reading `config.toml` (the commented defaults) in a directory of its own.
fn with_file() -> (AppHarness, tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("config.toml");
    fs::write(&file, crate::config::DEFAULT_FILE).unwrap();
    let harness = AppHarness::with_config_file(&Config::default(), &file);
    (harness, dir, file)
}

fn line<'a>(text: &'a str, key: &str) -> &'a str {
    text.lines()
        .find(|line| line.starts_with(&format!("{key} =")))
        .unwrap()
}

#[test]
fn changes_are_written_once_settings_is_left_and_not_before() {
    let (mut harness, _dir, file) = with_file();
    to(&mut harness, "ui.progress_style");
    harness.keys("right down left");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        crate::config::DEFAULT_FILE,
        "nothing written while in Settings"
    );
    // The help overlay and the error view are over Settings, not away from it.
    harness.keys("? esc ! esc");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        crate::config::DEFAULT_FILE
    );

    harness.keys("1");
    let text = fs::read_to_string(&file).unwrap();
    assert_eq!(line(&text, "progress_style"), "progress_style = \"line\"");
    assert_eq!(line(&text, "borders"), "borders = \"minimal\"");
    let (toast, error) = harness.toast().unwrap();
    assert!(!error);
    assert!(toast.starts_with("Saved 2 settings to "), "{toast}");
    assert!(toast.ends_with("config.toml"), "{toast}");

    // Nothing held now: leaving again writes nothing.
    fs::write(&file, "# by hand\n").unwrap();
    harness.keys("5 2");
    assert_eq!(fs::read_to_string(&file).unwrap(), "# by hand\n");
    let config = crate::config::Config::parse(&text).unwrap().0;
    assert_eq!(config.ui.progress_style, crate::config::ProgressStyle::Line);
}

#[test]
fn going_inline_quitting_suspending_and_sigterm_write_too() {
    for (keys, event) in [
        ("ctrl-f", None),
        ("q", None),
        ("ctrl-z", None),
        ("", Some(AppEvent::Terminate)),
    ] {
        let (mut harness, _dir, file) = with_file();
        to(&mut harness, "ui.borders");
        harness.keys("right");
        if !keys.is_empty() {
            harness.keys(keys);
        }
        if let Some(event) = event {
            harness.event(event);
        }
        let text = fs::read_to_string(&file).unwrap();
        assert_eq!(line(&text, "borders"), "borders = \"minimal\"", "{keys}");
    }
}

#[test]
fn a_file_that_does_not_parse_keeps_the_changes_until_settings_is_left_again() {
    let (mut harness, _dir, file) = with_file();
    fs::write(&file, "[ui\n").unwrap();
    to(&mut harness, "ui.borders");
    harness.keys("right 1");
    let (toast, error) = harness.toast().unwrap();
    assert!(error);
    assert!(
        toast.starts_with("Couldn't save settings: config.toml line 1: ")
            && toast.ends_with("they're kept until you leave Settings again"),
        "{toast}"
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "[ui\n");
    assert_eq!(
        harness.app().state().ui.borders,
        sap_ui::widgets::Borders::Minimal,
        "still applied"
    );
    // Not tried again until Settings is left again.
    fs::write(&file, crate::config::DEFAULT_FILE).unwrap();
    harness.keys("2");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        crate::config::DEFAULT_FILE
    );
    harness.keys("5 1");
    let text = fs::read_to_string(&file).unwrap();
    assert_eq!(line(&text, "borders"), "borders = \"minimal\"");
}

#[test]
fn undo_goes_on_after_a_write_and_is_written_the_next_time() {
    let (mut harness, _dir, file) = with_file();
    to(&mut harness, "ui.inline_help");
    harness.keys("enter 1");
    assert_eq!(
        line(&fs::read_to_string(&file).unwrap(), "inline_help"),
        "inline_help = false"
    );
    let unsaved = |harness: &AppHarness| {
        harness
            .app()
            .settings
            .iter()
            .filter(|row| row.unsaved)
            .count()
    };
    harness.keys("5");
    assert_eq!(unsaved(&harness), 0);
    harness.keys("u");
    assert_eq!(unsaved(&harness), 1, "the undo is held");
    harness.keys("2");
    assert_eq!(
        line(&fs::read_to_string(&file).unwrap(), "inline_help"),
        "inline_help = true"
    );
}

fn theme(harness: &AppHarness) -> String {
    harness.app().theme.name().to_owned()
}

fn row(harness: &AppHarness, key: &str) -> sap_ui::views::SettingRow {
    harness
        .app()
        .settings
        .iter()
        .find(|row| row.key == key)
        .unwrap()
        .clone()
}

#[test]
fn themes_step_through_the_built_ins_and_the_themes_directory() {
    let themes = tempfile::tempdir().unwrap();
    fs::write(
        themes.path().join("dusk.toml"),
        "name = \"dusk\"\nextends = \"default\"\n\n[palette]\naccent = \"#ff8800\"\n",
    )
    .unwrap();
    fs::write(themes.path().join("broken.toml"), "[palette\n").unwrap();
    fs::write(themes.path().join("notes.txt"), "not a theme").unwrap();
    let mut harness = AppHarness::with_settings(&Config::default(), |settings| {
        themes.path().clone_into(&mut settings.themes_dir);
    });
    to(&mut harness, "ui.theme");
    harness.keys("right");
    assert_eq!(theme(&harness), "mono");
    assert_eq!(row(&harness, "ui.theme").value, "mono");
    // Back past `default`, round to the directory's: `dusk`, then `broken`, which is undone.
    harness.keys("left left");
    assert_eq!(theme(&harness), "dusk");
    harness.keys("left");
    assert_eq!(theme(&harness), "dusk", "kept");
    assert_eq!(row(&harness, "ui.theme").value, "dusk");
    let (toast, error) = harness.toast().unwrap();
    assert!(error);
    assert!(
        toast.starts_with("Couldn't load the theme \"broken\": "),
        "{toast}"
    );
    harness.keys("u");
    assert_eq!(
        theme(&harness),
        "default",
        "the undo of dusk, not of broken"
    );
}

fn inline_theme(harness: &AppHarness) -> Option<String> {
    let theme = harness.app().inline_theme.as_ref();
    theme.map(|theme| theme.name().to_owned())
}

#[test]
fn the_inline_theme_is_the_full_screens_or_one_chosen_here() {
    let themes = tempfile::tempdir().unwrap();
    fs::write(themes.path().join("same.toml"), "extends = \"nord\"\n").unwrap();
    fs::write(themes.path().join("broken.toml"), "[palette\n").unwrap();
    let mut harness = AppHarness::with_settings(&Config::default(), |settings| {
        themes.path().clone_into(&mut settings.themes_dir);
    });
    let choices = row(&harness, "ui.inline_theme").choices;
    let values: Vec<&str> = choices.iter().map(|choice| choice.value.as_str()).collect();
    assert_eq!(values[..3], ["same", "default", "mono"]);
    assert_eq!(
        values.iter().filter(|&&value| value == "same").count(),
        1,
        "a theme file can't be named same here: {values:?}"
    );
    assert_eq!(values.last(), Some(&"broken"));
    assert!(choices[0].detail.is_none(), "same isn't from the directory");
    assert!(choices.last().unwrap().detail.is_some());
    assert_eq!(row(&harness, "ui.inline_theme").value, "same");
    assert_eq!(inline_theme(&harness), None);

    // Its own, while the full screen's stays.
    to(&mut harness, "ui.inline_theme");
    harness.keys("right right");
    assert_eq!(inline_theme(&harness).as_deref(), Some("mono"));
    assert_eq!(theme(&harness), "default");
    assert!(row(&harness, "ui.inline_theme").unsaved);
    // Back to `same`, then round to `broken`, which doesn't load: said and put back.
    harness.keys("left left");
    assert_eq!(row(&harness, "ui.inline_theme").value, "same");
    harness.keys("left");
    assert!(harness.toast().is_some_and(|(_, error)| error));
    assert_eq!(row(&harness, "ui.inline_theme").value, "same");
    assert_eq!(inline_theme(&harness), None);

    // `same` follows the full screen's as it changes.
    to(&mut harness, "ui.theme");
    harness.keys("right");
    assert_eq!(theme(&harness), "mono");
    assert_eq!(inline_theme(&harness), None);
    harness.app_mut().state_mut().ui.inline = true;
    assert!(!harness.app().theme_has_color());
}

#[test]
fn icons_and_the_key_preset_change_the_screen_and_the_keys() {
    let mut harness = AppHarness::new();
    to(&mut harness, "ui.icons");
    harness.keys("right");
    assert_eq!(harness.app().icons.playing, ">");
    assert_eq!(harness.app().state().ui.keys, LabelStyle::Ascii);
    let screen = harness.snapshot(100, 30);
    assert!(
        screen.contains(" Left Right change "),
        "keys in ASCII: {screen}"
    );
    assert!(screen.contains("< ascii >"), "{screen}");

    to(&mut harness, "ui.keymap");
    assert_eq!(
        row(&harness, "ui.keymap").sample,
        sap_ui::views::Sample::None
    );
    harness.keys("right");
    assert!(matches!(
        row(&harness, "ui.keymap").sample,
        sap_ui::views::Sample::Text(text) if text.contains("j k")
    ));
    // `j` moves down in a list now: from the key bindings to the mouse.
    harness.keys("j");
    let screen = harness.snapshot(100, 30);
    assert!(
        screen.lines().any(|line| line.contains("| Mouse")),
        "{screen}"
    );
}

#[test]
fn no_color_and_the_command_line_are_said_on_their_rows() {
    let mut harness = AppHarness::with_settings(&Config::default(), |settings| {
        settings.overrides = crate::app::Overrides {
            theme: Some("nord".to_owned()),
            inline_theme: Some("nord".to_owned()),
            no_art: true,
            display: Some("--fullscreen"),
        };
    });
    assert_eq!(
        row(&harness, "ui.theme").note.as_deref(),
        Some("--theme nord this run")
    );
    assert_eq!(
        row(&harness, "ui.artwork").note.as_deref(),
        Some("--no-art this run")
    );
    assert_eq!(
        row(&harness, "ui.start").note.as_deref(),
        Some("--fullscreen this run")
    );
    to(&mut harness, "ui.theme");
    harness.keys("right");
    assert_eq!(
        row(&harness, "ui.theme").note,
        None,
        "chosen here: it takes over"
    );
    assert_eq!(theme(&harness), "mono");
    assert_eq!(
        row(&harness, "ui.inline_theme").note.as_deref(),
        Some("--theme nord this run"),
        "still inline"
    );
    to(&mut harness, "ui.inline_theme");
    harness.keys("right");
    assert_eq!(row(&harness, "ui.inline_theme").note, None);

    let mut harness = AppHarness::with_settings(&Config::default(), |settings| {
        settings.no_color = true;
    });
    for key in ["ui.theme", "ui.inline_theme"] {
        assert_eq!(
            row(&harness, key).note.as_deref(),
            Some("mono while NO_COLOR is set")
        );
    }
    to(&mut harness, "ui.theme");
    harness.keys("right right");
    assert_eq!(row(&harness, "ui.theme").value, "catppuccin-latte");
    assert_eq!(theme(&harness), "mono", "held at mono");
}

#[test]
fn artwork_mouse_and_media_keys_go_to_the_terminal_and_the_desktop() {
    use sap_ui::graphics::Artwork;
    let mut harness = AppHarness::with_settings(&Config::default(), |settings| {
        settings.overrides.no_art = true;
    });
    harness.app_mut().set_artwork_shown(Some(Artwork::Blocks));
    assert_eq!(
        row(&harness, "ui.artwork").note.as_deref(),
        Some("--no-art this run")
    );
    to(&mut harness, "ui.artwork");
    harness.take_effects();
    harness.keys("right");
    assert_eq!(
        harness.take_effects(),
        [Effect::Artwork(config::Artwork::Kitty)]
    );
    assert_eq!(row(&harness, "ui.artwork").note, None, "chosen here");
    // What `run` set up says what's drawn.
    assert_eq!(
        row(&harness, "ui.artwork").sample,
        sap_ui::views::Sample::Text("blocks here".to_owned())
    );
    harness.app_mut().set_artwork_shown(None);
    assert_eq!(
        row(&harness, "ui.artwork").sample,
        sap_ui::views::Sample::Text("none here".to_owned())
    );

    to(&mut harness, "ui.mouse");
    harness.keys("enter");
    assert_eq!(harness.take_effects(), [Effect::Mouse(false)]);
    to(&mut harness, "ui.media_controls");
    harness.keys("enter enter");
    assert_eq!(
        harness.take_effects(),
        [Effect::MediaControls(false), Effect::MediaControls(true)]
    );
}

#[test]
fn the_chooser_shows_each_theme_and_keeps_or_puts_back() {
    let themes = tempfile::tempdir().unwrap();
    fs::write(themes.path().join("broken.toml"), "[palette\n").unwrap();
    let mut harness = AppHarness::with_settings(&Config::default(), |settings| {
        themes.path().clone_into(&mut settings.themes_dir);
    });
    to(&mut harness, "ui.theme");
    let choices = row(&harness, "ui.theme").choices;
    assert_eq!(choices.len(), 13, "twelve built-ins and the directory's");
    assert_eq!(choices[12].value, "broken");
    assert!(choices[12].detail.is_some() && choices[0].detail.is_none());

    harness.keys("enter down");
    assert_eq!(theme(&harness), "mono", "tried");
    harness.keys("down");
    assert_eq!(theme(&harness), "catppuccin-latte");
    harness.keys("esc");
    assert_eq!(theme(&harness), "default", "put back");
    assert_eq!(row(&harness, "ui.theme").value, "default");
    assert!(!row(&harness, "ui.theme").unsaved);

    // Through two to the third, kept: one change for `u`.
    harness.keys("enter down down down enter");
    assert_eq!(theme(&harness), "catppuccin-mocha");
    assert!(row(&harness, "ui.theme").unsaved);
    harness.keys("u");
    assert_eq!(theme(&harness), "default", "the whole visit undone");
    harness.keys("u");
    assert_eq!(theme(&harness), "default");

    // A broken one is said, and the screen stays on the last that loaded.
    harness.keys("enter up");
    assert_eq!(theme(&harness), "default");
    assert!(harness.toast().is_some_and(|(_, error)| error));
    harness.keys("up enter");
    assert_eq!(theme(&harness), "tokyo-night");
    harness.keys("u");
    assert_eq!(theme(&harness), "default");
}

#[test]
fn the_seek_keys_move_by_the_steps_set_here() {
    let mut harness = AppHarness::new();
    harness.playing(vec![track("A", 600)], secs(60));
    to(&mut harness, "playback.seek_small");
    harness.keys("right");
    to(&mut harness, "playback.seek_large");
    harness.keys("enter ctrl-u 2 m enter");
    harness.take_commands();
    harness.keys("]");
    assert_eq!(harness.take_commands(), [PlayerCommand::Seek(secs(75))]);
    harness.keys("}");
    assert_eq!(
        harness.take_commands(),
        [PlayerCommand::Seek(secs(195))],
        "from 1:15"
    );
}

struct FakeDevices;

impl crate::app::DeviceList for FakeDevices {
    fn devices(&self) -> Result<Vec<sap_audio::output::DeviceInfo>, String> {
        Ok(vec![
            sap_audio::output::DeviceInfo {
                id: "pipewire:usb".to_owned(),
                name: "USB Audio".to_owned(),
                is_default: true,
            },
            sap_audio::output::DeviceInfo {
                id: "pipewire:hdmi".to_owned(),
                name: "HDMI".to_owned(),
                is_default: false,
            },
        ])
    }
}

#[test]
fn the_output_device_changes_at_once_and_one_refused_is_put_back() {
    let mut harness = AppHarness::new();
    harness.app_mut().set_device_list(Box::new(FakeDevices));
    to(&mut harness, "playback.device");
    harness.take_commands();
    harness.keys("right");
    assert_eq!(
        harness.take_commands(),
        [PlayerCommand::SetDevice(Some("USB Audio".to_owned()))]
    );
    let values: Vec<String> = row(&harness, "playback.device")
        .choices
        .into_iter()
        .map(|choice| choice.value)
        .collect();
    assert_eq!(values, ["default", "USB Audio", "HDMI"]);
    harness.keys("right");
    assert_eq!(
        harness.take_commands(),
        [PlayerCommand::SetDevice(Some("HDMI".to_owned()))]
    );

    // HDMI won't open: the engine kept USB Audio, and so does the setting.
    harness.engine(PlayerEvent::DeviceRefused {
        device: Some("HDMI".to_owned()),
        kept: Some("USB Audio".to_owned()),
        reason: "busy".to_owned(),
    });
    assert_eq!(row(&harness, "playback.device").value, "USB Audio");
    assert_eq!(
        harness.toast(),
        Some(("Couldn't open HDMI: busy".to_owned(), true))
    );
    assert!(harness.take_commands().is_empty(), "not sent again");

    harness.keys("left");
    assert_eq!(
        harness.take_commands(),
        [PlayerCommand::SetDevice(None)],
        "the default"
    );
}

#[test]
fn replaygain_changes_the_playing_and_next_tracks_at_once_and_shows_what_it_did() {
    use sap_core::model::{GainMode, ReplayGain};
    let tagged = |name, db: f32| Track {
        replay_gain: ReplayGain {
            track: Some(db),
            album: Some(db - 2.0),
            track_peak: Some(0.5),
            album_peak: Some(0.5),
        },
        ..track(name, 200)
    };
    let tracks = vec![tagged("A", -6.0), tagged("B", -3.0)];
    let gains = |mode| -> Vec<f32> {
        tracks
            .iter()
            .map(|track| track.replay_gain.factor(mode))
            .collect()
    };
    let mut harness = AppHarness::new();
    let ids = harness.queue(tracks.clone());
    harness.keys("space ctrl-p").engine(PlayerEvent::Started {
        entry: ids[0],
        duration: Some(secs(200)),
    });
    harness.take_commands();
    to(&mut harness, "playback.replaygain");
    let set_gains = |harness: &AppHarness| -> Vec<(sap_core::queue::EntryId, f32)> {
        harness
            .take_commands()
            .into_iter()
            .filter_map(|command| match command {
                PlayerCommand::SetGain { entry, gain } => Some((entry, gain)),
                _ => None,
            })
            .collect()
    };

    harness.keys("right");
    let track = gains(GainMode::Track);
    assert_eq!(
        set_gains(&harness),
        [(ids[0], track[0]), (ids[1], track[1])]
    );
    let screen = harness.snapshot(100, 40);
    assert!(
        screen.contains("this track: \u{2212}6.0 dB (track)"),
        "{screen}"
    );
    assert!(
        screen.contains("· \u{2212}6.0 dB"),
        "the player's Format line: {screen}"
    );

    // track → album → off.
    harness.keys("right right");
    let album = gains(GainMode::Album);
    assert_eq!(
        set_gains(&harness),
        [
            (ids[0], album[0]),
            (ids[1], album[1]),
            (ids[0], 1.0),
            (ids[1], 1.0)
        ]
    );
    let screen = harness.snapshot(100, 40);
    assert!(!screen.contains("this track"), "{screen}");
    assert!(!screen.contains(" dB"), "{screen}");
}

#[test]
fn show_editions_applies_at_once() {
    let mut harness = AppHarness::new();
    assert!(!harness.app().state().ui.show_editions);
    to(&mut harness, "library.show_editions");
    harness.keys("enter");
    assert!(harness.app().state().ui.show_editions, "on");
    harness.keys("enter");
    assert!(!harness.app().state().ui.show_editions, "and off");
}
