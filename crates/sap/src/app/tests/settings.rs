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
    let mut harness = AppHarness::new();
    harness.queue(vec![track("Tom Sawyer", 276)]);
    to(&mut harness, "playlists.paths");
    harness.keys("right 2 w A b s enter");
    let text = fs::read_to_string(harness.playlist_dir().join("Abs.m3u8")).unwrap();
    assert!(
        text.lines()
            .any(|line| line == "/music/Rush/Moving Pictures/Tom Sawyer.flac"),
        "{text}"
    );
}
