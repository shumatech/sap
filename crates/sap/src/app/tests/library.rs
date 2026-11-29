// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Playing from the Library, through the app against a real library (DESIGN.md §3.6).

use sap_library::LibraryCommand;

use super::*;

/// The app with Pink Floyd's *Animals* and Rush's *Moving Pictures*. The Library starts on
/// the first artist, Pink Floyd.
pub(super) fn library_harness(config: &Config) -> AppHarness {
    let mut harness = AppHarness::with_config(config);
    let music = harness.library().source("Music", "/music");
    for (number, title) in [(1, "Pigs on the Wing"), (2, "Dogs")] {
        harness
            .library()
            .add(music, library_track("Pink Floyd", "Animals", number, title));
    }
    for (number, title) in [(1, "Tom Sawyer"), (2, "Red Barchetta"), (3, "YYZ")] {
        harness.library().add(
            music,
            library_track("Rush", "Moving Pictures", number, title),
        );
    }
    harness
}

#[test]
fn enter_replaces_the_queue_with_the_artists_tracks_and_plays_them() {
    let mut harness = library_harness(&Config::default());
    harness.queue(vec![track("Limelight", 259)]);
    harness.keys("enter");
    assert_eq!(titles(&harness), ["Pigs on the Wing", "Dogs"]);
    assert_eq!(told(&harness), ["load 01 Pigs on the Wing"]);
    assert_eq!(harness.player().status().state, PlayState::Playing);
}

#[test]
fn library_enter_append_adds_to_the_end_and_plays_them() {
    let mut config = Config::default();
    config.library.enter = config::Enter::Append;
    let mut harness = library_harness(&config);
    harness.queue(vec![track("Limelight", 259)]);
    harness.keys("enter");
    assert_eq!(titles(&harness), ["Limelight", "Pigs on the Wing", "Dogs"]);
    assert_eq!(told(&harness), ["load 01 Pigs on the Wing"]);
}

#[test]
fn a_shift_a_and_i_add_without_playing() {
    let mut harness = library_harness(&Config::default());
    // Rush's album, then the tracks one by one.
    harness.keys("down right a");
    assert_eq!(titles(&harness), ["Tom Sawyer", "Red Barchetta", "YYZ"]);
    assert!(told(&harness).is_empty(), "nothing plays");

    harness.keys("right A");
    assert_eq!(
        titles(&harness),
        ["Tom Sawyer", "Tom Sawyer", "Red Barchetta", "YYZ"],
        "A: to the beginning"
    );

    // Play the first entry, then add YYZ after it.
    harness.keys("2 home enter 1");
    assert_eq!(told(&harness), ["load 01 Tom Sawyer"]);
    harness.keys("down down i");
    assert_eq!(
        titles(&harness),
        ["Tom Sawyer", "YYZ", "Tom Sawyer", "Red Barchetta", "YYZ"],
        "i: after the current track"
    );
}

#[test]
fn undo_in_the_queue_takes_an_add_back() {
    let mut harness = library_harness(&Config::default());
    harness.queue(vec![track("Limelight", 259)]);
    harness.keys("a");
    assert_eq!(titles(&harness).len(), 3);
    harness.keys("2 u");
    assert_eq!(titles(&harness), ["Limelight"]);
}

#[test]
fn enter_on_a_track_plays_its_pane_from_the_track() {
    let mut harness = library_harness(&Config::default());
    harness.queue(vec![track("Limelight", 259)]);
    harness.keys("down right right down enter");
    assert_eq!(titles(&harness), ["Tom Sawyer", "Red Barchetta", "YYZ"]);
    assert_eq!(told(&harness), ["load 02 Red Barchetta"]);
    harness.keys("2 u");
    assert_eq!(
        titles(&harness),
        ["Limelight"],
        "undo brings the queue back"
    );
}

#[test]
fn library_enter_next_plays_after_the_current_track() {
    let mut config = Config::default();
    config.library.enter = config::Enter::Next;
    let mut harness = library_harness(&config);
    harness.keys("down enter");
    harness.take_commands();
    harness.queue(vec![track("Limelight", 259)]);
    harness.keys("up right right down enter");
    assert_eq!(
        titles(&harness),
        ["Tom Sawyer", "Dogs", "Red Barchetta", "YYZ", "Limelight"]
    );
    assert_eq!(told(&harness)[0], "load 02 Dogs");
}

#[test]
fn c_reveals_the_playing_track_in_the_library() {
    let mut harness = library_harness(&Config::default());
    // Play YYZ, then wander off to Pink Floyd's Dogs.
    harness.keys("down right right down down enter");
    harness.keys("left left up right right down");
    harness.take_commands();
    // `a` adds the highlighted track, so it shows where `c` went.
    harness.keys("c a");
    assert_eq!(
        titles(&harness),
        ["Tom Sawyer", "Red Barchetta", "YYZ", "YYZ"]
    );
}

#[test]
fn typing_a_filter_narrows_the_library_once_typing_pauses() {
    let mut harness = library_harness(&Config::default());
    harness.keys("tab r u s h");
    assert!(harness.snapshot(100, 20).contains("Pink Floyd"), "not yet");
    harness.advance(Duration::from_millis(150));
    let screen = harness.snapshot(100, 20);
    assert!(!screen.contains("Pink Floyd"), "{screen}");
    assert!(screen.contains("1 artist · 3 tracks"), "{screen}");
    // Typing doesn't reach global keys: `q` is a letter here.
    harness.keys("q");
    assert!(!harness.app().state().quit);
    // `⏎` back to the panes, then `a` adds what the filter shows.
    harness.keys("backspace enter a");
    assert_eq!(titles(&harness), ["Tom Sawyer", "Red Barchetta", "YYZ"]);
}

#[test]
fn filters_are_remembered_and_recalled() {
    let mut harness = library_harness(&Config::default());
    // A filter from another session.
    let write = harness.library().write();
    write
        .remember_filter("floyd", std::time::SystemTime::UNIX_EPOCH)
        .unwrap();
    write.commit().unwrap();

    harness.keys("tab r u s h enter");
    assert_eq!(
        harness.library_commands(),
        [LibraryCommand::RememberFilter("rush".to_owned())]
    );
    harness.keys("tab ctrl-u up");
    assert!(harness.snapshot(100, 20).contains("Filter ▏rush"));
    harness.keys("up");
    let screen = harness.snapshot(100, 20);
    assert!(screen.contains("Filter ▏floyd"), "{screen}");
    assert!(!screen.contains("Rush"), "applied at once: {screen}");
}

#[test]
fn quick_find_in_a_pane_then_add_what_it_found() {
    let mut harness = library_harness(&Config::default());
    // `q` and `a` are letters in the query, not quit and append.
    harness.keys("/ q a backspace backspace r u");
    assert!(!harness.app().state().quit);
    assert!(titles(&harness).is_empty(), "nothing added while typing");
    // `→` keeps the narrowing and goes to Rush's albums.
    harness.keys("right a");
    assert_eq!(titles(&harness), ["Tom Sawyer", "Red Barchetta", "YYZ"]);
}

#[test]
fn a_command_run_from_the_help_overlay_acts_on_the_pane_under_it() {
    let mut harness = library_harness(&Config::default());
    harness.keys("down ?");
    let screen = harness.snapshot(100, 24);
    assert!(screen.contains("Keys · Artists"), "{screen}");
    harness.keys("e n d space o f space t h e space q u e u e enter");
    assert_eq!(titles(&harness), ["Tom Sawyer", "Red Barchetta", "YYZ"]);
    assert!(told(&harness).is_empty(), "added, not played");
    let screen = harness.snapshot(100, 24);
    assert!(!screen.contains("Keys · Artists"), "closed: {screen}");
}

#[test]
fn queued_tracks_show_the_tags_the_library_has_after_it_changes() {
    let mut harness = AppHarness::new();
    let music = harness.library().source("Music", "/music");
    let pigs = library_track("Pink Floyd", "Animals", 1, "Pigs on the Wing");
    harness.library().add(music, pigs.clone());
    let dogs = harness
        .library()
        .add(music, library_track("Pink Floyd", "Animals", 2, "Dogs"));
    harness.keys("enter");
    harness.queue(vec![track("Limelight", 259)]);
    harness.keys("2 down");
    // A rescan finds Pigs retitled and Dogs gone.
    let mut retitled = pigs;
    retitled.title = Some("Pigs on the Wing (Part One)".to_owned());
    harness.library().add(music, retitled);
    let write = harness.library().write();
    write.remove_tracks(&[dogs]).unwrap();
    write.commit().unwrap();
    assert_eq!(titles(&harness)[0], "Pigs on the Wing", "not until told");

    harness.event(AppEvent::Library(LibraryEvent::Changed));
    assert_eq!(
        titles(&harness),
        ["Pigs on the Wing (Part One)", "Dogs", "Limelight"],
        "Dogs and the file outside the library keep their tags"
    );
    let state = harness.app().state();
    let heard = state
        .playing
        .as_ref()
        .and_then(|entry| entry.track.title.as_deref());
    assert_eq!(heard, Some("Pigs on the Wing (Part One)"));
    assert_eq!(state.queue.current_index(), Some(0));
    assert_eq!(
        state.queue.selection().map(|selection| selection.cursor),
        Some(1)
    );
    let screen = harness.snapshot(100, 30);
    // The player's first line is the one under the Queue pane's bottom border.
    let player = screen
        .lines()
        .skip_while(|line| !line.contains('┗'))
        .nth(1)
        .unwrap();
    assert!(
        player.contains("Pigs on the Wing (Part One)"),
        "the player shows the new title\n{screen}"
    );
    // The refresh isn't an edit: undo takes back the add before it.
    harness.keys("u");
    assert_eq!(titles(&harness), ["Pigs on the Wing (Part One)", "Dogs"]);
}

#[test]
fn a_queued_remaster_shows_its_edition_once_its_original_is_added() {
    let mut harness = AppHarness::new();
    let music = harness.library().source("Music", "/music");
    let mut remaster = library_track("Iron Maiden", "Fear of the Dark", 1, "Be Quick or Be Dead");
    remaster.locator = Locator::File("/music/Iron Maiden/fotd 2015/01.flac".into());
    remaster.edition = Some("2015 Remaster".to_owned());
    harness.library().add(music, remaster);
    harness.keys("enter");
    let player = |harness: &mut AppHarness| {
        let screen = harness.snapshot(100, 30);
        screen
            .lines()
            .skip_while(|line| !line.contains('┗'))
            .nth(2)
            .unwrap()
            .to_owned()
    };
    let line = player(&mut harness);
    assert!(
        line.contains("Fear of the Dark") && !line.contains("Remaster"),
        "alone in its title: {line}"
    );

    harness.library().add(
        music,
        library_track("Iron Maiden", "Fear of the Dark", 1, "Be Quick or Be Dead"),
    );
    harness.event(AppEvent::Library(LibraryEvent::Changed));
    let line = player(&mut harness);
    assert!(
        line.contains("Fear of the Dark (2015 Remaster)"),
        "the original beside it: {line}"
    );
}
