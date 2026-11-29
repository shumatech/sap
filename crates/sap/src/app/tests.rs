// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::path::Path;
use std::time::Duration;

use ratatui::layout::Size;
use sap_audio::engine::{PlayerCommand, PlayerEvent};
use sap_core::model::{AudioProperties, Codec, Locator, Track};
use sap_core::queue::{RepeatMode, SortKey, SortSpec};
use sap_core::status::PlayState;
use sap_library::service::LibraryEvent;
use sap_ui::intent::{ManagerMode, QueueSort};
use sap_ui::keymap::LabelStyle;
use sap_ui::terminal::DisplayMode;
use sap_ui::widgets::PlayerLayout;

use super::*;
use crate::config::{self, Binding, Config};
use crate::harness::AppHarness;

mod commands;
mod file_info;
mod library;
mod media;
mod playlists;
mod session;
mod settings;
mod tags;
mod toasts;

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
fn clicks_seek_along_the_bar_and_show_a_tab() {
    use sap_ui::mouse::{Mouse, MouseKind};
    let mut harness = AppHarness::new();
    harness.playing(vec![track("Tom Sawyer", 120)], secs(60));
    let screen = harness.snapshot(80, 24);
    // The position line, `1:00 ━━━━━●····· 2:00`: the bar is between the times.
    let (y, line) = screen
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains("1:00 ") && line.contains(" 2:00"))
        .unwrap();
    let line: Vec<char> = line.trim_start_matches('│').chars().collect();
    let text: String = line.iter().collect();
    let start = text.find("1:00 ").unwrap();
    let first = u16::try_from(line[..start].len() + 5).unwrap();
    let y = u16::try_from(y).unwrap();
    let press = |harness: &mut AppHarness, x, y| {
        harness.event(AppEvent::Mouse(Mouse::new(MouseKind::Press, x, y)));
    };
    press(&mut harness, first, y);
    assert_eq!(
        harness.take_commands(),
        [PlayerCommand::Seek(Duration::ZERO)]
    );
    // ` sap  [1 Library]  2 Queue …`
    press(&mut harness, 21, 0);
    assert_eq!(harness.app().state().ui.mode, ManagerMode::Queue);
    // Nothing loaded: nothing to seek.
    harness.keys("ctrl-x");
    harness.take_commands();
    harness.player().set_status(|status| status.entry = None);
    harness.event(AppEvent::Tick);
    press(&mut harness, first, y);
    assert_eq!(harness.take_commands(), []);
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
    config.player.layout = config::StartLayout::Expanded;
    config.ui.borders = config::Borders::Minimal;
    config.ui.inline_help = false;
    config
        .keys
        .insert("global.quit".to_owned(), Binding::One("x".to_owned()));
    let mut harness = AppHarness::with_config(&config);
    let ui = harness.app().state().ui;
    assert_eq!(ui.layout, PlayerLayout::Expanded);
    assert_eq!(ui.borders, sap_ui::widgets::Borders::Minimal);
    assert!(ui.hide_inline_help);
    assert!(!AppHarness::new().app().state().ui.hide_inline_help);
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
fn the_inline_theme_is_its_own_or_the_full_screens() {
    let mut config = Config::default();
    let inline_name = |settings: &Settings| {
        settings
            .inline_theme
            .as_ref()
            .map(|theme| theme.name().to_owned())
    };
    let none = Path::new("/nonexistent");
    assert_eq!(inline_name(&Settings::new(&config, none, None)), None);

    config.ui.inline_theme = "nord".to_owned();
    assert_eq!(
        inline_name(&Settings::new(&config, none, None)).as_deref(),
        Some("nord")
    );
    let mono = Settings::new(&config, none, Some("1".as_ref()));
    assert_eq!(inline_name(&mono).as_deref(), Some("mono"), "NO_COLOR");

    config.ui.inline_theme = "no-such-theme".to_owned();
    let settings = Settings::new(&config, none, None);
    assert_eq!(
        inline_name(&settings),
        None,
        "a missing one is the full screen's"
    );
    assert!(
        settings
            .warnings
            .iter()
            .any(|warning| warning.contains("no-such-theme")
                && warning.contains("using the full screen's")),
        "{:?}",
        settings.warnings
    );
}

#[test]
fn the_theme_on_screen_follows_the_display_mode() {
    let mut config = Config::default();
    config.ui.inline_theme = "mono".to_owned();
    let mut harness = AppHarness::with_config(&config);
    let shown = |harness: &AppHarness| {
        let app = harness.app();
        shown_theme(&app.theme, app.inline_theme.as_ref(), app.state().ui.inline)
            .name()
            .to_owned()
    };
    assert_eq!(shown(&harness), "default");
    assert!(harness.app().theme_has_color());
    harness.app_mut().state_mut().ui.inline = true;
    assert_eq!(shown(&harness), "mono");
    assert!(!harness.app().theme_has_color(), "text art follows it");

    let mut harness = AppHarness::new();
    harness.app_mut().state_mut().ui.inline = true;
    assert_eq!(shown(&harness), "default", "the full screen's");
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
    harness.keys("ctrl-up ctrl-up ctrl-up");
    assert_eq!(selection(&harness), (2, 0), "a block, stopping at the top");
    harness.keys("esc");
    assert_eq!(selection(&harness), (0, 0), "just the cursor");
    harness.keys("up");
    assert_eq!(selection(&harness), (3, 3), "wraps");
    harness.keys("ctrl-a");
    assert_eq!(selection(&harness), (0, 3));
    harness.keys("home end c");
    assert_eq!(selection(&harness), (0, 0), "back to the playing entry");
    insta::assert_snapshot!(harness.keys("ctrl-down").snapshot(80, 12));
}

#[test]
fn clicks_in_the_queue_move_its_cursor_and_a_double_click_plays() {
    use sap_ui::mouse::{Mouse, MouseKind};
    let mut harness = AppHarness::new();
    let tracks = ["Tom Sawyer", "Red Barchetta", "YYZ", "Limelight"];
    harness.playing(tracks.map(|title| track(title, 200)).to_vec(), secs(10));
    harness.keys("2");
    let screen = harness.snapshot(80, 24);
    let y = screen
        .lines()
        .position(|line| line.contains("YYZ"))
        .unwrap();
    let y = u16::try_from(y).unwrap();
    let mouse = |harness: &mut AppHarness, kind, ms: u64| {
        harness.advance(Duration::from_millis(ms));
        harness.event(AppEvent::Mouse(Mouse::new(kind, 20, y)));
    };
    mouse(&mut harness, MouseKind::Press, 0);
    let cursor = |harness: &AppHarness| harness.app().state().queue.selection().unwrap().cursor;
    assert_eq!(cursor(&harness), 2);
    harness.take_commands();
    mouse(&mut harness, MouseKind::Press, 100);
    let yyz = harness.app().state().queue.entries()[2].id;
    assert_eq!(
        harness.app().state().queue.current(),
        Some(yyz),
        "a double click plays it"
    );
    assert!(
        harness
            .take_commands()
            .iter()
            .any(|command| matches!(command, PlayerCommand::Load { .. })),
    );
    harness.snapshot(80, 24);
    mouse(&mut harness, MouseKind::ScrollUp, 1000);
    assert_eq!(cursor(&harness), 1);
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
    harness.keys("2 ctrl-down d");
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

/// Five tracks from four albums, out of every order.
fn mixed() -> Vec<Track> {
    let tagged = |title: &str, artist: &str, album: &str, year: i32, genre: &str, number: u32| {
        let mut track = track(title, 200);
        track.artist = Some(artist.to_owned());
        track.album = Some(album.to_owned());
        track.year = Some(year);
        track.genres = vec![genre.to_owned()];
        track.track_no = Some(number);
        track
    };
    let floyd = "The Dark Side of the Moon";
    vec![
        tagged("Tom Sawyer", "Rush", "Moving Pictures", 1981, "Rock", 1),
        tagged("Time", "Pink Floyd", floyd, 1973, "Progressive Rock", 4),
        tagged(
            "Kashmir",
            "Led Zeppelin",
            "Physical Graffiti",
            1975,
            "Hard Rock",
            2,
        ),
        tagged("Breathe", "Pink Floyd", floyd, 1973, "Progressive Rock", 2),
        tagged(
            "Sirius",
            "The Alan Parsons Project",
            "Eye in the Sky",
            1982,
            "Art Rock",
            1,
        ),
    ]
}

#[test]
fn the_sort_menu_sorts_by_every_key_both_ways() {
    let mut harness = AppHarness::new();
    harness.queue(mixed());
    harness.keys("2");
    // "The" is skipped: The Alan Parsons Project sorts under A, The Dark Side under D. A
    // descending sort keeps an album's tracks in order.
    let cases: [(&str, [&str; 5]); 12] = [
        ("a", ["Sirius", "Kashmir", "Breathe", "Time", "Tom Sawyer"]),
        ("A", ["Tom Sawyer", "Breathe", "Time", "Kashmir", "Sirius"]),
        ("l", ["Breathe", "Time", "Sirius", "Tom Sawyer", "Kashmir"]),
        ("L", ["Kashmir", "Tom Sawyer", "Sirius", "Breathe", "Time"]),
        ("t", ["Breathe", "Kashmir", "Sirius", "Time", "Tom Sawyer"]),
        ("T", ["Tom Sawyer", "Time", "Sirius", "Kashmir", "Breathe"]),
        ("n", ["Sirius", "Tom Sawyer", "Kashmir", "Breathe", "Time"]),
        ("N", ["Time", "Kashmir", "Breathe", "Sirius", "Tom Sawyer"]),
        ("y", ["Breathe", "Time", "Kashmir", "Tom Sawyer", "Sirius"]),
        ("Y", ["Sirius", "Tom Sawyer", "Kashmir", "Breathe", "Time"]),
        ("g", ["Sirius", "Kashmir", "Breathe", "Time", "Tom Sawyer"]),
        ("G", ["Tom Sawyer", "Breathe", "Time", "Kashmir", "Sirius"]),
    ];
    for (key, sorted) in cases {
        harness.keys(&format!("s {key}"));
        assert_eq!(titles(&harness), sorted, "s {key}");
    }
    // Each sort is an edit.
    harness.keys("u");
    assert_eq!(titles(&harness), cases[10].1);
}

#[test]
fn the_shuffle_reorders_the_queue_with_the_seed() {
    let mut harness = AppHarness::new();
    harness.queue(mixed());
    let mut expected = harness.app().state().queue.clone();
    expected.apply(QueueOp::Sort(SortSpec::new(SortKey::Random(
        crate::harness::SHUFFLE_SEED,
    ))));
    harness.keys("2 s r");
    let shuffled: Vec<_> = expected
        .entries()
        .iter()
        .map(|entry| entry.track.display_title().into_owned())
        .collect();
    assert_eq!(titles(&harness), shuffled);
    assert_ne!(
        titles(&harness),
        ["Tom Sawyer", "Time", "Kashmir", "Breathe", "Sirius"]
    );
}

#[test]
fn the_command_lines_sort_is_an_edit_of_its_own_and_plays_from_the_top() {
    let mut harness = AppHarness::new();
    harness.app_mut().play(
        mixed(),
        Some(QueueSort::By {
            key: SortKey::Year,
            descending: true,
        }),
    );
    assert_eq!(
        titles(&harness),
        ["Sirius", "Tom Sawyer", "Kashmir", "Breathe", "Time"],
        "newest first; one album's tracks by number"
    );
    let queue = &harness.app().state().queue;
    let top = &queue.entries()[0];
    assert_eq!(queue.current(), Some(top.id));
    let locator = top.track.locator.clone();
    assert!(matches!(
        &harness.player().take_commands()[..],
        [PlayerCommand::Load { locator: loaded, .. }] if *loaded == locator
    ));
    harness.keys("2 u");
    assert_eq!(
        titles(&harness),
        ["Tom Sawyer", "Time", "Kashmir", "Breathe", "Sirius"],
        "the order given"
    );
}

#[test]
fn the_command_lines_shuffle_takes_a_seed() {
    let mut queued = AppHarness::new();
    queued.queue(mixed());
    let mut expected = queued.app().state().queue.clone();
    expected.apply(QueueOp::Sort(SortSpec::new(SortKey::Random(
        crate::harness::SHUFFLE_SEED,
    ))));
    let mut harness = AppHarness::new();
    harness.app_mut().play(mixed(), Some(QueueSort::Shuffle));
    let shuffled: Vec<_> = expected
        .entries()
        .iter()
        .map(|entry| entry.track.display_title().into_owned())
        .collect();
    assert_eq!(titles(&harness), shuffled);
    assert_eq!(
        harness.app().state().queue.current(),
        Some(harness.app().state().queue.entries()[0].id)
    );
}

#[test]
fn sorting_a_selection_sorts_only_it_and_the_playing_track_plays_on() {
    let mut harness = AppHarness::new();
    harness.playing(mixed(), secs(10));
    harness.keys("2 down ctrl-down ctrl-down s t");
    assert_eq!(
        titles(&harness),
        ["Tom Sawyer", "Breathe", "Kashmir", "Time", "Sirius"]
    );
    let queue = &harness.app().state().queue;
    let selection = queue.selection().unwrap();
    assert_eq!(
        (selection.range(), selection.count()),
        (1..=3, 3),
        "still selected"
    );
    assert_eq!(told(&harness), ["next Breathe"]);
    // Sorting the whole queue moves the playing track; what follows it is told.
    harness.keys("esc s T");
    assert_eq!(
        titles(&harness),
        ["Tom Sawyer", "Time", "Sirius", "Kashmir", "Breathe"]
    );
    assert_eq!(
        harness.app().state().queue.current(),
        Some(harness.app().state().queue.entries()[0].id),
        "Tom Sawyer is still current"
    );
    assert_eq!(told(&harness), ["next Time"]);
    harness.keys("s esc");
    assert_eq!(told(&harness), Vec::<String>::new(), "Esc sorts nothing");
}

#[test]
fn quick_find_moves_the_queue_cursor_to_what_it_finds() {
    let mut harness = AppHarness::new();
    harness.queue(mixed());
    let cursor = |harness: &AppHarness| harness.app().state().queue.selection().unwrap().cursor;
    harness.keys("2 / s i");
    assert_eq!(cursor(&harness), 4, "Sirius");
    insta::assert_snapshot!(harness.snapshot(80, 12));
    harness.keys("down");
    assert_eq!(cursor(&harness), 2, "Kashmir, the next match");
    harness.keys("backspace backspace t i");
    assert_eq!(cursor(&harness), 1, "Time, the only match");
    harness.keys("enter d J");
    assert_eq!(titles(&harness).len(), 5, "no edits while narrowed");
    assert_eq!(cursor(&harness), 1);
    harness.keys("esc");
    assert_eq!(cursor(&harness), 1, "on what was found");
    harness.keys("/ k a enter enter");
    assert_eq!(told(&harness), ["load Kashmir"]);
    harness.keys("esc d");
    assert_eq!(titles(&harness).len(), 4, "edits work again");
}

/// A track of `artist`'s `album`, for the library.
fn library_track(artist: &str, album: &str, number: u32, title: &str) -> Track {
    let mut track = Track::untagged(
        Locator::File(format!("/music/{artist}/{album}/{number:02} {title}.flac").into()),
        AudioProperties::new(Codec::Flac),
    );
    track.title = Some(title.to_owned());
    track.artist = Some(artist.to_owned());
    track.artists = vec![artist.to_owned()];
    track.album = Some(album.to_owned());
    track.track_no = Some(number);
    track.duration = Some(secs(240));
    track
}

#[test]
fn the_library_view_reads_the_library_again_when_it_changes() {
    let mut harness = AppHarness::new();
    let music = harness.library().source("Music", "/music");
    harness.library().add(
        music,
        library_track("Rush", "Moving Pictures", 1, "Tom Sawyer"),
    );
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("Rush"), "{screen}");
    assert!(screen.contains("Tom Sawyer"), "{screen}");

    harness
        .library()
        .add(music, library_track("Pink Floyd", "Animals", 2, "Dogs"));
    let version = harness.app().state().library_version;
    assert!(
        !harness.snapshot(100, 30).contains("Pink Floyd"),
        "not until told"
    );
    harness.event(AppEvent::Library(LibraryEvent::Changed));
    assert_eq!(harness.app().state().library_version, version + 1);
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("Pink Floyd"), "{screen}");
    // The cursor stayed on Rush.
    assert!(screen.contains("Tom Sawyer"), "{screen}");
}

#[test]
fn the_config_sets_up_the_library_view() {
    let mut config = Config::default();
    config.library.artists = config::StartArtists::Track;
    config.library.duplicates = config::Duplicates::All;
    config.library.enter = config::Enter::Next;
    let settings = Settings::new(&config, Path::new("/nonexistent"), None);
    assert_eq!(
        settings.library,
        sap_ui::views::LibraryOptions {
            artists: sap_core::ports::ArtistView::Track,
            all_copies: true,
            enter: sap_ui::views::Enter::Next,
        }
    );
    let mut harness = AppHarness::with_config(&config);
    let music = harness.library().source("Music", "/music");
    harness.library().add(
        music,
        library_track("Rush", "Moving Pictures", 1, "Tom Sawyer"),
    );
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("Track artists"), "{screen}");
}

#[test]
fn picking_a_folder_adds_it_as_a_source() {
    let music = tempfile::tempdir().unwrap();
    std::fs::create_dir(music.path().join("Jazz")).unwrap();
    let mut harness = AppHarness::new();
    harness.app_mut().state_mut().ui.mode = ManagerMode::Sources;
    harness.app_mut().screen_mut().open_picker(
        ManagerMode::Sources,
        sap_ui::intent::PickerRequest {
            purpose: sap_ui::intent::PickerPurpose::AddSource,
            start: Some(music.path().to_owned()),
        },
    );
    let screen = harness.snapshot(80, 16);
    assert!(screen.contains("4 Sources › Add source"), "{screen}");
    harness.keys("down down enter");
    assert_eq!(
        harness.library_commands(),
        [sap_library::LibraryCommand::AddSource {
            spec: sap_library::SourceSpec::Folder(music.path().join("Jazz")),
            merge: false,
        }]
    );
    assert!(
        !harness.snapshot(80, 16).contains("Sources › Add source"),
        "closed"
    );
}

#[test]
fn artwork_is_looked_up_again_when_the_library_changes() {
    let mut harness = AppHarness::new();
    let music = harness.library().source("Music", "/music");
    let nas = harness.library().source("NAS", "/nas");
    let mut effects = |event| {
        harness.event(AppEvent::Library(event));
        harness.take_effects()
    };
    let refresh = [Effect::RefreshArt];
    assert_eq!(
        effects(LibraryEvent::ScanFinished {
            source: music,
            result: Ok(sap_library::ScanReport::default()),
        }),
        refresh,
        "a scan may have found new art"
    );
    assert_eq!(
        effects(LibraryEvent::ScanFinished {
            source: music,
            result: Err(sap_library::scanner::ScanError::Cancelled),
        }),
        refresh,
        "a stopped scan keeps what it wrote"
    );
    assert_eq!(
        effects(LibraryEvent::SourceRemoved(nas)),
        refresh,
        "its album ids can be given to other albums"
    );
    assert_eq!(
        effects(LibraryEvent::SourceAdded {
            source: music,
            merged: vec![nas],
        }),
        refresh,
        "art is searched for up to the top of the merged source"
    );
    assert_eq!(
        effects(LibraryEvent::SourceAdded {
            source: music,
            merged: Vec::new(),
        }),
        [],
        "its scan's end will do"
    );
    assert_eq!(effects(LibraryEvent::Changed), [], "not for every batch");
}

#[test]
fn the_sources_cursor_goes_to_a_source_just_added() {
    let mut harness = AppHarness::new();
    harness.library().source("Music", "/music");
    harness.keys("4");
    let live = harness.library().source("Live", "/live");
    harness.event(AppEvent::Library(LibraryEvent::Changed));
    harness.event(AppEvent::Library(LibraryEvent::SourceAdded {
        source: live,
        merged: Vec::new(),
    }));
    let screen = harness.snapshot(80, 12);
    assert!(screen.contains("▌Live"), "{screen}");
}

#[test]
fn the_app_follows_scans_and_sends_the_sources_commands() {
    let mut harness = AppHarness::new();
    let music = harness.library().source("Music", "/music");
    let progress = |read, total| sap_library::ScanProgress {
        total,
        read,
        failed: 0,
    };
    harness.event(AppEvent::Library(LibraryEvent::ScanStarted {
        source: music,
        mode: sap_library::scanner::ScanMode::Incremental,
    }));
    assert_eq!(harness.app().state().scans[0].name, "Music");
    harness.event(AppEvent::Library(LibraryEvent::ScanProgress {
        source: music,
        progress: progress(5, 20),
    }));
    let scan = &harness.app().state().scans[0];
    assert_eq!((scan.read, scan.total), (5, 20));
    harness.event(AppEvent::Library(LibraryEvent::ScanFinished {
        source: music,
        result: Ok(sap_library::ScanReport::default()),
    }));
    assert_eq!(harness.app().state().scans, []);

    harness.event(AppEvent::Library(LibraryEvent::Changed));
    harness.keys("4 r F R x");
    let mode = |full| {
        if full {
            sap_library::scanner::ScanMode::Full
        } else {
            sap_library::scanner::ScanMode::Incremental
        }
    };
    assert_eq!(
        harness.library_commands(),
        [
            sap_library::LibraryCommand::Rescan {
                source: Some(music),
                mode: mode(false),
            },
            sap_library::LibraryCommand::Rescan {
                source: Some(music),
                mode: mode(true),
            },
            sap_library::LibraryCommand::Rescan {
                source: None,
                mode: mode(false),
            },
            sap_library::LibraryCommand::Cancel,
        ]
    );
}

#[test]
fn sources_are_removed_renamed_and_refusals_are_shown() {
    let mut harness = AppHarness::new();
    let music = harness.library().source("Music", "/music");
    harness.event(AppEvent::Library(LibraryEvent::Changed));
    harness.keys("4 d y");
    assert_eq!(
        harness.library_commands(),
        [sap_library::LibraryCommand::RemoveSource(music)]
    );
    harness.keys("n ctrl-u M i n e enter");
    assert_eq!(
        harness.library_commands(),
        [sap_library::LibraryCommand::RenameSource(
            music,
            "Mine".to_owned()
        )]
    );

    harness.event(AppEvent::Library(LibraryEvent::AddRefused {
        path: "/music/rock".into(),
        reason: sap_library::service::AddRefusal::Inside {
            source: music,
            location: "/music".to_owned(),
        },
    }));
    let screen = harness.snapshot(100, 20);
    assert!(
        screen.contains("Can't add /music/rock: it's already covered by /music"),
        "{screen}"
    );
    harness.event(AppEvent::Library(LibraryEvent::AddRefused {
        path: "/".into(),
        reason: sap_library::service::AddRefusal::WouldMerge(vec![music]),
    }));
    harness.keys("y");
    assert_eq!(
        harness.library_commands(),
        [sap_library::LibraryCommand::AddSource {
            spec: sap_library::SourceSpec::Folder("/".into()),
            merge: true,
        }]
    );
}

#[test]
fn five_shows_the_settings_from_the_config_even_from_inline() {
    let mut config = Config::default();
    config.ui.progress_style = config::ProgressStyle::Line;
    config.playback.seek_small = secs(5);
    let mut harness = AppHarness::with_config(&config);
    let ui = |harness: &AppHarness| harness.app().state().ui;
    harness.keys("ctrl-f");
    assert!(ui(&harness).inline);
    harness.take_effects();
    harness.keys("5");
    assert_eq!(
        (ui(&harness).mode, ui(&harness).inline),
        (ManagerMode::Settings, false)
    );
    assert_eq!(
        harness.take_effects(),
        [Effect::Display(DisplayMode::FullScreen)]
    );
    // On the progress bars, which show the config's style, and whose footer says what they do.
    harness.keys("down down down");
    let screen = harness.snapshot(100, 34);
    insta::assert_snapshot!(screen);
}

#[test]
fn settings_change_the_screen_at_once_and_undo_in_order() {
    use sap_ui::widgets::{Borders, ProgressStyle};
    let mut harness = AppHarness::new();
    let ui = |harness: &AppHarness| harness.app().state().ui;
    // Progress bars, dots to line; borders, full back round to minimal.
    harness.keys("5 down down down right down left");
    assert_eq!(ui(&harness).progress, ProgressStyle::Line);
    assert_eq!(ui(&harness).borders, Borders::Minimal);
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("2 unsaved"), "{screen}");
    assert!(
        screen.contains("━━━━────"),
        "the sample in the new style: {screen}"
    );
    assert!(!screen.contains("┏ Settings"), "no box: {screen}");
    // `⏎` flips the inline help bar.
    harness.keys("down down down down down down enter");
    assert!(ui(&harness).hide_inline_help);
    assert!(harness.snapshot(100, 30).contains("3 unsaved"));

    harness.keys("u");
    assert!(!ui(&harness).hide_inline_help);
    harness.keys("u u");
    assert_eq!(
        (ui(&harness).progress, ui(&harness).borders),
        (ProgressStyle::Dots, Borders::Full)
    );
    assert!(!harness.snapshot(100, 30).contains("unsaved"));
    harness.keys("u");
    assert_eq!(ui(&harness).progress, ProgressStyle::Dots, "nothing left");
}

#[test]
fn a_fixed_layout_switches_now_and_last_leaves_the_screen_alone() {
    let mut harness = AppHarness::new();
    let layout = |harness: &AppHarness| harness.app().state().ui.layout;
    harness.keys("5 down down down down down down down");
    // last → compact (as it is) → expanded.
    harness.keys("right right");
    assert_eq!(layout(&harness), PlayerLayout::Expanded);
    assert!(harness.snapshot(100, 34).contains("expanded now"));
    // `Ctrl-P` still toggles for the run.
    harness.keys("ctrl-p");
    assert_eq!(layout(&harness), PlayerLayout::Compact);
    assert!(harness.snapshot(100, 30).contains("compact now"));
    // Back round to `last`: the screen stays as it is, and `Ctrl-P` goes on toggling.
    harness.keys("right");
    assert_eq!(layout(&harness), PlayerLayout::Compact);
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("‹ last ›"), "{screen}");
    assert!(!screen.contains("unsaved"), "back to the file's value");
    harness.keys("ctrl-p");
    assert_eq!(layout(&harness), PlayerLayout::Expanded);
}
