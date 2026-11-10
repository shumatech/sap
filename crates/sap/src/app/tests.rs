// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::path::Path;
use std::time::Duration;

use ratatui::layout::Size;
use sap_audio::engine::{PlayerCommand, PlayerEvent};
use sap_core::model::{AudioProperties, Codec, Locator, Track};
use sap_core::queue::RepeatMode;
use sap_core::status::PlayState;
use sap_library::service::LibraryEvent;
use sap_ui::intent::ManagerMode;
use sap_ui::keymap::LabelStyle;
use sap_ui::terminal::DisplayMode;
use sap_ui::widgets::PlayerLayout;

use super::*;
use crate::config::{self, Binding, Config};
use crate::harness::AppHarness;

fn track(title: &str, seconds: u64) -> Track {
    let mut track = Track::untagged(
        Locator::File(format!("/music/Rush/Moving Pictures/{title}.flac").into()),
        AudioProperties::new(Codec::Flac),
    );
    track.title = Some(title.to_owned());
    track.artist = Some("Rush".to_owned());
    track.album = Some("Moving Pictures".to_owned());
    track.duration = Some(Duration::from_secs(seconds));
    track
}

fn secs(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

#[test]
fn transport_keys_drive_the_player() {
    let mut harness = AppHarness::new();
    harness.playing(vec![track("Tom Sawyer", 120), track("YYZ", 260)], secs(60));
    harness.keys("space");
    assert_eq!(harness.take_commands(), [PlayerCommand::Toggle]);
    assert_eq!(
        harness.app().state().status.state,
        PlayState::Paused,
        "the status follows"
    );
    harness.keys("] [ [ } } {");
    assert_eq!(
        harness.take_commands(),
        [
            PlayerCommand::Seek(secs(70)),
            PlayerCommand::Seek(secs(60)),
            PlayerCommand::Seek(secs(50)),
            PlayerCommand::Seek(secs(110)),
            PlayerCommand::Seek(secs(120)),
            PlayerCommand::Seek(secs(60)),
        ],
        "small and large steps, kept inside the track"
    );
    harness.keys("+ = - * *");
    assert_eq!(
        harness.take_commands(),
        [
            PlayerCommand::SetVolume(75),
            PlayerCommand::SetVolume(80),
            PlayerCommand::SetVolume(75),
            PlayerCommand::SetMute(true),
            PlayerCommand::SetMute(false),
        ]
    );
    harness.keys("ctrl-x");
    assert_eq!(harness.take_commands(), [PlayerCommand::Stop]);
    harness.keys("] ctrl-x");
    assert_eq!(
        harness.take_commands(),
        [],
        "nothing loaded: nothing to seek or stop"
    );
    harness.keys("+");
    assert_eq!(
        harness.take_commands(),
        [PlayerCommand::SetVolume(80)],
        "volume still works"
    );
    assert_eq!(harness.take_effects(), []);
}

#[test]
fn the_volume_stays_between_0_and_100() {
    let mut harness = AppHarness::new();
    harness.player().set_status(|status| status.volume = 98);
    harness.event(AppEvent::Tick).keys("+");
    assert_eq!(harness.take_commands(), [PlayerCommand::SetVolume(100)]);
    harness.player().set_status(|status| status.volume = 3);
    harness.event(AppEvent::Tick).keys("-");
    assert_eq!(harness.take_commands(), [PlayerCommand::SetVolume(0)]);
}

#[test]
fn display_and_mode_keys_change_the_ui_and_the_terminal() {
    let mut harness = AppHarness::new();
    let ui = |harness: &AppHarness| harness.app().state().ui;
    harness.keys("2");
    assert_eq!(ui(&harness).mode, ManagerMode::Queue);
    assert_eq!(harness.take_effects(), []);
    harness.keys("ctrl-f");
    assert!(ui(&harness).inline);
    assert_eq!(
        harness.take_effects(),
        [Effect::Display(DisplayMode::Inline { height: 5 })]
    );
    harness.keys("ctrl-p");
    assert_eq!(ui(&harness).layout, PlayerLayout::Expanded);
    assert_eq!(
        harness.take_effects(),
        [Effect::Display(DisplayMode::Inline { height: 9 })],
        "the inline viewport grows with the player"
    );
    harness.keys("3");
    assert_eq!(
        (ui(&harness).mode, ui(&harness).inline),
        (ManagerMode::Playlists, false)
    );
    assert_eq!(
        harness.take_effects(),
        [Effect::Display(DisplayMode::FullScreen)],
        "a mode key from inline goes full screen"
    );
    assert_eq!(harness.app().display_mode(), DisplayMode::FullScreen);
    harness.keys("ctrl-p");
    assert_eq!(ui(&harness).layout, PlayerLayout::Compact);
    assert_eq!(harness.take_effects(), []);
    harness.keys("ctrl-r");
    assert_eq!(ui(&harness).repeat, RepeatMode::All);
    harness.keys("ctrl-r ctrl-r");
    assert_eq!(ui(&harness).repeat, RepeatMode::Off);
    harness.keys("ctrl-l ctrl-z");
    assert_eq!(harness.take_effects(), [Effect::Redraw, Effect::Suspend]);
    assert!(!harness.app().state().quit);
    harness.keys("q");
    assert_eq!(harness.take_effects(), [Effect::Quit]);
    assert!(harness.app().state().quit);
}

#[test]
fn the_inline_player_fits_the_terminal_width() {
    let mut harness = AppHarness::new();
    let resize = |harness: &mut AppHarness, width| {
        harness.event(AppEvent::Resize(Size::new(width, 30)));
        harness.take_effects()
    };
    let inline = |height| [Effect::Display(DisplayMode::Inline { height })];
    harness.keys("ctrl-f ctrl-p");
    assert_eq!(
        harness.take_effects(),
        [inline(5)[0], inline(9)[0]],
        "expanded at 80 columns"
    );
    assert_eq!(
        resize(&mut harness, 59),
        inline(5),
        "too narrow for expanded"
    );
    assert_eq!(resize(&mut harness, 40), [], "still compact");
    assert_eq!(resize(&mut harness, 29), inline(4), "no help bar");
    assert_eq!(resize(&mut harness, 100), inline(9), "room again");
    assert_eq!(
        harness.app().state().ui.layout,
        PlayerLayout::Expanded,
        "the chosen layout doesn't change"
    );

    // Toggling inline at a narrow width opens the player as it fits.
    harness.keys("ctrl-f");
    assert_eq!(
        harness.take_effects(),
        [Effect::Display(DisplayMode::FullScreen)]
    );
    assert_eq!(resize(&mut harness, 50), [], "full screen draws to fit");
    harness.keys("ctrl-f");
    assert_eq!(harness.take_effects(), inline(5));
    harness.keys("ctrl-p");
    assert_eq!(
        harness.take_effects(),
        inline(5),
        "compact is all that fits either way"
    );
    assert_eq!(harness.app().state().ui.layout, PlayerLayout::Compact);
}

#[test]
fn the_config_sets_up_the_ui() {
    let mut config = Config::default();
    config.playback.seek_small = secs(5);
    config.ui.keymap = config::KeymapPreset::Vim;
    config.ui.icons = config::Icons::Ascii;
    config.ui.theme = "no-such-theme".to_owned();
    config.player.layout = config::PlayerLayout::Expanded;
    config.ui.borders = config::Borders::Minimal;
    config
        .keys
        .insert("global.quit".to_owned(), Binding::One("x".to_owned()));
    let mut harness = AppHarness::with_config(&config);
    let ui = harness.app().state().ui;
    assert_eq!(ui.layout, PlayerLayout::Expanded);
    assert_eq!(ui.borders, sap_ui::widgets::Borders::Minimal);
    assert_eq!(ui.keys, LabelStyle::Ascii, "ASCII icons show keys in ASCII");
    harness.playing(vec![track("YYZ", 260)], secs(60));
    harness.keys("]");
    assert_eq!(harness.take_commands(), [PlayerCommand::Seek(secs(65))]);
    harness.keys("q");
    assert_eq!(harness.take_effects(), [], "q was rebound");
    harness.keys("x");
    assert_eq!(harness.take_effects(), [Effect::Quit]);

    let settings = Settings::new(&config, Path::new("/nonexistent"), None);
    assert!(
        settings
            .warnings
            .iter()
            .any(|warning| warning.contains("no-such-theme")),
        "{:?}",
        settings.warnings
    );
    assert_eq!(
        settings.theme.name(),
        "default",
        "a missing theme falls back"
    );
    let mono = Settings::new(&config, Path::new("/nonexistent"), Some("1".as_ref()));
    assert_eq!(mono.theme.name(), "mono", "NO_COLOR");
}

#[test]
fn every_event_refreshes_the_status_and_marks_the_screen_dirty() {
    let mut harness = AppHarness::new();
    harness.playing(vec![track("YYZ", 260)], secs(10));
    for (event, position) in [
        (AppEvent::Player(PlayerEvent::Paused), 11),
        (AppEvent::Tick, 12),
        (AppEvent::Resize(ASSUMED_TERMINAL), 13),
        (AppEvent::Library(LibraryEvent::Changed), 14),
    ] {
        let _ = harness.snapshot(40, 10);
        assert!(!harness.app_mut().take_dirty(), "drawn");
        harness
            .player()
            .set_status(|status| status.position = secs(position));
        harness.event(event);
        assert_eq!(harness.app().state().status.position, secs(position));
        assert!(harness.app_mut().take_dirty());
        assert_eq!(harness.take_effects(), []);
    }
}

#[test]
fn the_bus_carries_every_services_events() {
    let bus = EventBus::new();
    let sender = bus.sender();
    std::thread::spawn(move || sender.send(AppEvent::Tick))
        .join()
        .unwrap()
        .unwrap();
    (bus.player_sink())(PlayerEvent::Paused);
    (bus.library_sink())(LibraryEvent::Changed);
    assert!(matches!(
        bus.recv(Duration::from_secs(1)),
        Some(AppEvent::Tick)
    ));
    assert!(matches!(
        bus.recv(Duration::from_secs(1)),
        Some(AppEvent::Player(PlayerEvent::Paused))
    ));
    assert!(matches!(
        bus.try_recv(),
        Some(AppEvent::Library(LibraryEvent::Changed))
    ));
    assert!(bus.try_recv().is_none());
    assert!(bus.recv(Duration::from_millis(10)).is_none(), "times out");
}

#[test]
fn the_harness_shows_the_screen_in_either_display_mode() {
    let mut harness = AppHarness::new();
    harness.playing(
        vec![track("Tom Sawyer", 276), track("Red Barchetta", 370)],
        secs(62),
    );
    let full = harness.snapshot(80, 12);
    harness.keys("ctrl-f");
    let inline = harness.snapshot(80, 5);
    insta::assert_snapshot!(format!("full screen\n{full}inline\n{inline}"));
}

#[test]
#[should_panic(expected = "key script")]
fn a_bad_key_script_says_so() {
    AppHarness::new().keys("ctrl-");
}

#[test]
fn queue_keys_move_the_cursor_and_the_selection() {
    let mut harness = AppHarness::new();
    let tracks = ["Tom Sawyer", "Red Barchetta", "YYZ", "Limelight"];
    harness.playing(tracks.map(|title| track(title, 200)).to_vec(), secs(10));
    let selection = |harness: &AppHarness| {
        let selection = harness.app().state().queue.selection().unwrap();
        (selection.anchor, selection.cursor)
    };
    harness.keys("2 down down");
    assert_eq!(selection(&harness), (2, 2));
    harness.keys("shift-up shift-up shift-up");
    assert_eq!(selection(&harness), (2, 0), "a block, stopping at the top");
    harness.keys("esc");
    assert_eq!(selection(&harness), (0, 0), "just the cursor");
    harness.keys("up");
    assert_eq!(selection(&harness), (3, 3), "wraps");
    harness.keys("ctrl-a");
    assert_eq!(selection(&harness), (0, 3));
    harness.keys("home end c");
    assert_eq!(selection(&harness), (0, 0), "back to the playing entry");
    insta::assert_snapshot!(harness.keys("shift-down").snapshot(80, 12));
}

/// The titles in the queue, in order.
fn titles(harness: &AppHarness) -> Vec<String> {
    harness
        .app()
        .state()
        .queue
        .entries()
        .iter()
        .map(|entry| entry.track.display_title().into_owned())
        .collect()
}

/// What the engine was told, by track: `load YYZ`, `next Limelight`, `next none`.
fn told(harness: &AppHarness) -> Vec<String> {
    let name = |locator: &Locator| {
        locator
            .as_path()
            .and_then(Path::file_stem)
            .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned())
    };
    harness
        .take_commands()
        .into_iter()
        .map(|command| match command {
            PlayerCommand::Load { locator, .. } => format!("load {}", name(&locator)),
            PlayerCommand::SetNext(Some(next)) => format!("next {}", name(&next.locator)),
            PlayerCommand::SetNext(None) => "next none".to_owned(),
            other => format!("{other:?}"),
        })
        .collect()
}

#[test]
fn queue_edits_move_the_selection_and_tell_the_engine_what_follows() {
    let mut harness = AppHarness::new();
    let tracks = ["A", "B", "C", "D"];
    harness.playing(tracks.map(|title| track(title, 200)).to_vec(), secs(10));
    harness.keys("2 down J");
    assert_eq!(titles(&harness), ["A", "C", "B", "D"]);
    assert_eq!(told(&harness), ["next C"]);
    harness.keys("K");
    assert_eq!(
        titles(&harness),
        ["A", "B", "C", "D"],
        "the selection moved"
    );
    assert_eq!(told(&harness), ["next B"]);
    harness.keys("K K");
    assert_eq!(titles(&harness), ["B", "A", "C", "D"], "stops at the top");
    assert_eq!(told(&harness), ["next C"]);
    harness.keys("end alt-home");
    assert_eq!(titles(&harness), ["D", "B", "A", "C"]);
    assert_eq!(told(&harness), Vec::<String>::new(), "C still follows A");
    harness.keys("B");
    assert_eq!(titles(&harness), ["B", "A", "C", "D"]);
    harness.keys("i");
    assert_eq!(titles(&harness), ["B", "A", "D", "C"], "plays next");
    assert_eq!(told(&harness), ["next D"]);
    // Undo walks back through every edit.
    harness.keys("u u u");
    assert_eq!(titles(&harness), ["B", "A", "C", "D"]);
    assert_eq!(told(&harness), ["next C"]);
    harness.keys("u");
    assert_eq!(titles(&harness), ["A", "B", "C", "D"]);
    assert_eq!(told(&harness), ["next B"]);
}

#[test]
fn removing_the_playing_entry_keeps_it_playing_and_shown() {
    let mut harness = AppHarness::new();
    let tracks = ["A", "B", "C", "D"];
    harness.playing(tracks.map(|title| track(title, 200)).to_vec(), secs(10));
    harness.keys("2 shift-down d");
    assert_eq!(titles(&harness), ["C", "D"]);
    assert_eq!(told(&harness), ["next C"], "the one after where it was");
    let state = harness.app().state();
    assert_eq!(
        state
            .playing
            .as_ref()
            .map(|entry| entry.track.display_title().into_owned()),
        Some("A".to_owned()),
        "still heard"
    );
    insta::assert_snapshot!(harness.snapshot(80, 12));
    harness.keys("C");
    assert_eq!(titles(&harness), Vec::<String>::new());
    assert_eq!(told(&harness), ["next none"]);
    harness.keys("u");
    assert_eq!(titles(&harness), ["C", "D"]);
    assert_eq!(told(&harness), ["next C"]);
    harness.keys("u");
    assert_eq!(titles(&harness), ["A", "B", "C", "D"]);
    assert_eq!(told(&harness), ["next B"], "A is current again");
}

#[test]
fn enter_plays_the_entry_under_the_cursor() {
    let mut harness = AppHarness::new();
    let ids = harness.queue(["A", "B", "C"].map(|title| track(title, 200)).to_vec());
    harness.keys("2 end i");
    assert_eq!(
        titles(&harness),
        ["C", "A", "B"],
        "nothing current: to the top"
    );
    assert_eq!(told(&harness), Vec::<String>::new(), "nothing to tell");
    harness.keys("down enter");
    assert_eq!(told(&harness), ["load A"]);
    assert_eq!(harness.app().state().queue.current(), Some(ids[0]));
    harness.engine(PlayerEvent::Started {
        entry: ids[0],
        duration: Some(secs(200)),
    });
    assert_eq!(told(&harness), ["next B"]);
}
