// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Toasts (DESIGN.md §3.2): what the app reports, and for how long.

use sap_library::scanner::ScanError;
use sap_ui::toast::TOAST_FOR;

use super::library::library_harness;
use super::*;

/// An info toast saying `text`, as [`AppHarness::toast`] gives it.
fn info(text: &str) -> (String, bool) {
    (text.to_owned(), false)
}

/// An error toast saying `text`.
fn error(text: &str) -> (String, bool) {
    (text.to_owned(), true)
}

#[test]
fn adding_to_the_queue_shows_a_toast_for_four_seconds() {
    let mut harness = library_harness(&Config::default());
    assert_eq!(harness.toast(), None);
    assert_eq!(harness.app().wake_in(), None);
    // Rush's album, then one of its tracks after the current one.
    harness.keys("down right a");
    assert_eq!(harness.toast(), Some(info("Added 3 tracks to the queue")));
    assert_eq!(
        harness.app().wake_in(),
        Some(TOAST_FOR),
        "the run loop wakes to clear it"
    );
    let screen = harness.snapshot(100, 16);
    assert!(screen.contains("Added 3 tracks to the queue"), "{screen}");

    harness.advance(secs(3));
    assert_eq!(harness.toast(), Some(info("Added 3 tracks to the queue")));
    assert_eq!(harness.app().wake_in(), Some(secs(1)));
    harness.advance(secs(1));
    assert_eq!(harness.toast(), None);
    assert_eq!(harness.app().wake_in(), None, "nothing more to wake for");

    harness.keys("right i");
    assert_eq!(harness.toast(), Some(info("Added 1 track to play next")));
    harness.keys("A");
    assert_eq!(
        harness.toast(),
        Some(info("Added 1 track to the start of the queue"))
    );
}

#[test]
fn a_track_that_cannot_be_played_is_an_error_toast_inline_in_the_help_row() {
    let mut harness = AppHarness::new();
    harness.playing(vec![track("Tom Sawyer", 276), track("YYZ", 264)], secs(0));
    let next = harness.app().state().queue.entries()[1].id;
    harness.engine(PlayerEvent::Error {
        entry: next,
        message: "unsupported codec".to_owned(),
    });
    let (text, is_error) = harness.toast().expect("a toast");
    assert!(is_error);
    assert!(text.starts_with("Couldn't play"), "{text}");
    harness.app_mut().state_mut().ui.inline = true;
    let screen = harness.snapshot(80, 5);
    let help_row = screen.lines().nth(4).unwrap_or_default();
    assert!(help_row.contains("Couldn't play"), "{screen}");
    harness.advance(TOAST_FOR);
    let screen = harness.snapshot(80, 5);
    assert!(
        screen.lines().nth(4).unwrap_or_default().contains("? help"),
        "{screen}"
    );
}

#[test]
fn a_scan_that_stops_says_why() {
    let mut harness = AppHarness::new();
    let music = harness.library().source("Music", "/music");
    let mut finish = |result| {
        harness.event(AppEvent::Library(LibraryEvent::ScanStarted {
            source: music,
            mode: sap_library::scanner::ScanMode::Incremental,
        }));
        harness.event(AppEvent::Library(LibraryEvent::ScanFinished {
            source: music,
            result,
        }));
        harness.toast()
    };
    assert_eq!(finish(Ok(sap_library::ScanReport::default())), None);
    assert_eq!(
        finish(Err(ScanError::Cancelled)),
        Some(info("Stopped scanning Music"))
    );
    assert_eq!(
        finish(Err(ScanError::Emptied {
            location: "/music".to_owned(),
            tracks: 12,
        })),
        Some(error(
            "The scan of Music stopped: /music has no audio files now, so its 12 tracks were \
             kept (is it mounted?)"
        ))
    );
    harness.event(AppEvent::Library(LibraryEvent::Failed {
        error: "can't remove the source: disk I/O error".to_owned(),
    }));
    assert_eq!(
        harness.toast(),
        Some(error("Can't remove the source: disk I/O error"))
    );
}

#[test]
fn config_warnings_show_at_startup() {
    let mut config = Config::default();
    config.ui.theme = "no-such-theme".to_owned();
    let harness = AppHarness::with_config(&config);
    let (text, is_error) = harness.toast().expect("a toast");
    assert!(is_error && text.contains("no-such-theme"), "{text}");
    assert!(!text.contains("more in the log"), "{text}");

    config.keys.insert(
        "global.no_such_action".to_owned(),
        Binding::One("x".to_owned()),
    );
    let harness = AppHarness::with_config(&config);
    let (text, _) = harness.toast().expect("a toast");
    assert!(text.ends_with("(and 1 more in the log)"), "{text}");
}

#[test]
fn bang_shows_the_errors_in_full_after_their_toasts_have_gone() {
    let mut harness = AppHarness::new();
    for error in [
        "can't remove the source: disk I/O error",
        "can't rename: busy",
    ] {
        harness.event(AppEvent::Library(LibraryEvent::Failed {
            error: error.to_owned(),
        }));
        harness.advance(secs(90));
    }
    assert_eq!(harness.toast(), None, "the toasts have gone");
    harness.keys("!");
    let screen = harness.snapshot(100, 20);
    let rename = screen.find("Can't rename: busy").expect("the newest");
    let remove = screen
        .find("Can't remove the source: disk I/O error")
        .expect("the oldest");
    assert!(rename < remove, "newest first: {screen}");
    assert!(screen.contains("3 minutes ago"), "{screen}");
    assert!(screen.contains("Errors · 2"), "{screen}");
    harness.keys("esc");
    let screen = harness.snapshot(100, 20);
    assert!(!screen.contains("Errors · 2"), "{screen}");
}
