// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Editing tags from the Library, through the app against a real library (DESIGN.md §3.6a).
//! The library service is faked: the tests write the library as it would, and send its events.

use sap_core::model::{SourceId, TagEdit, TagField, TrackId};
use sap_library::{Failed, LibraryCommand, TagsProgress, TagsReport, TrackEdits};

use super::*;

/// Pink Floyd's *Animals*: the app, the source, and *Dogs*. The Library starts on Pink Floyd.
fn animals() -> (AppHarness, SourceId, TrackId) {
    let mut harness = AppHarness::new();
    let music = harness.library().source("Music", "/music");
    harness.library().add(
        music,
        library_track("Pink Floyd", "Animals", 1, "Pigs on the Wing"),
    );
    let dogs = harness
        .library()
        .add(music, library_track("Pink Floyd", "Animals", 2, "Dogs"));
    (harness, music, dogs)
}

/// *Dogs* as the library reads it after an edit: its file, with `change` made.
fn dogs_edited(change: impl FnOnce(&mut Track)) -> Track {
    let mut track = library_track("Pink Floyd", "Animals", 2, "Dogs");
    change(&mut track);
    track
}

fn library_event(harness: &mut AppHarness, event: LibraryEvent) {
    harness.event(AppEvent::Library(event));
}

/// The service's events after writing `written` files, `failed` not.
fn written(harness: &mut AppHarness, written: usize, failed: Vec<Failed>) {
    let any = written > 0;
    library_event(
        harness,
        LibraryEvent::TagsWritten(TagsReport { written, failed }),
    );
    if any {
        library_event(harness, LibraryEvent::Changed);
    }
}

#[test]
fn e_edits_a_tracks_title_and_the_highlight_stays_on_it() {
    let (mut harness, music, dogs) = animals();
    harness.keys("right right down e");
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("Edit track"), "{screen}");
    assert!(
        screen.contains("/music/Pink Floyd/Animals/02 Dogs.flac"),
        "{screen}"
    );
    assert!(!screen.contains("Artists       ▏"), "{screen}");
    harness.keys("space ( L i v e ) enter");
    assert_eq!(
        harness.library_commands(),
        [LibraryCommand::WriteTags(vec![TrackEdits::Track {
            track: dogs,
            edits: vec![TagEdit::set(TagField::Title, ["Dogs (Live)"])],
        }])]
    );

    library_event(
        &mut harness,
        LibraryEvent::TagsProgress(TagsProgress { total: 1, done: 0 }),
    );
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("✎ Writing tags 0/1"), "{screen}");

    harness.library().add(
        music,
        dogs_edited(|track| track.title = Some("Dogs (Live)".to_owned())),
    );
    written(&mut harness, 1, Vec::new());
    assert_eq!(harness.toast(), Some(("Wrote 1 file".to_owned(), false)));
    assert_eq!(harness.app().state().tag_write, None);
    // `a` adds the highlighted track, so it shows where the highlight is.
    harness.keys("a");
    assert_eq!(titles(&harness), ["Dogs (Live)"]);
}

#[test]
fn the_highlight_follows_a_track_to_its_new_album() {
    let (mut harness, music, _) = animals();
    harness.keys("right right down e down down down ctrl-u R e m i x enter");
    harness.library().add(
        music,
        dogs_edited(|track| track.album = Some("Remix".to_owned())),
    );
    written(&mut harness, 1, Vec::new());
    // Left behind, the Albums pane would still be on *Animals*, its tracks Pigs.
    harness.keys("a");
    assert_eq!(titles(&harness), ["Dogs"]);
    harness.keys("left a");
    assert_eq!(titles(&harness), ["Dogs", "Dogs"], "on the new album");
}

#[test]
fn a_failure_shows_in_the_toast_and_the_error_view() {
    let (mut harness, _, _) = animals();
    harness.keys("right right e x enter");
    let failure = Failed {
        location: "/music/Pink Floyd/Animals/01 Pigs on the Wing.flac".to_owned(),
        error: "Permission denied (os error 13)".to_owned(),
    };
    written(&mut harness, 1, vec![failure]);
    assert_eq!(
        harness.toast(),
        Some(("Wrote 1 of 2 files; 1 failed (press !)".to_owned(), true))
    );
    let errors: Vec<String> = harness
        .app()
        .state()
        .toasts
        .errors()
        .map(|error| error.text.clone())
        .collect();
    assert_eq!(
        errors,
        [
            "Couldn't write the tags of /music/Pink Floyd/Animals/01 Pigs on the Wing.flac: \
          Permission denied (os error 13)"
        ]
    );
}

#[test]
fn nothing_written_leaves_the_highlight_alone() {
    let (mut harness, music, _) = animals();
    harness.keys("right right down e down down down ctrl-u R e m i x enter");
    let failure = Failed {
        location: "/music/Pink Floyd/Animals/02 Dogs.flac".to_owned(),
        error: "Permission denied (os error 13)".to_owned(),
    };
    written(&mut harness, 0, vec![failure]);
    assert_eq!(
        harness.toast(),
        Some(("Couldn't write 1 file (press !)".to_owned(), true))
    );
    // A rescan later finds the album changed some other way: the highlight stays put.
    harness.library().add(
        music,
        dogs_edited(|track| track.album = Some("Remix".to_owned())),
    );
    library_event(&mut harness, LibraryEvent::Changed);
    harness.keys("a");
    assert_eq!(titles(&harness), ["Pigs on the Wing"]);
}

#[test]
fn the_artists_row_shows_only_for_a_track_whose_credits_differ() {
    let mut harness = AppHarness::new();
    let music = harness.library().source("Music", "/music");
    let mut lucky = library_track(
        "Daft Punk feat. Pharrell Williams",
        "Random Access Memories",
        8,
        "Get Lucky",
    );
    lucky.artists = vec!["Daft Punk".to_owned(), "Pharrell Williams".to_owned()];
    harness.library().add(music, lucky);
    harness.keys("right right e");
    let screen = harness.snapshot(100, 30);
    assert!(
        screen.contains("Artists       ▏Daft Punk; Pharrell Williams"),
        "{screen}"
    );
    harness.keys("down down ctrl-u T h o m a s enter");
    let [LibraryCommand::WriteTags(edits)] = &harness.library_commands()[..] else {
        panic!("no write");
    };
    let [TrackEdits::Track { edits, .. }] = &edits[..] else {
        panic!("not one track");
    };
    assert_eq!(edits, &[TagEdit::set(TagField::Artists, ["Thomas"])]);
}
