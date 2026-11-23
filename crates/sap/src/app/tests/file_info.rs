// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! File info from the Library and the Queue, through the app against a real library (DESIGN.md
//! §3.6c). Reading the file is faked: the tests answer what the app asked to read.

use std::time::SystemTime;

use sap_core::model::{Container, FileInfo, TagFormat};
use sap_core::ports::InspectError;

use super::*;

/// Pink Floyd's *Animals*, as `animals` in the tag tests: the Library starts on Pink Floyd.
fn animals() -> AppHarness {
    let mut harness = AppHarness::new();
    let music = harness.library().source("Music", "/music");
    for (number, title) in [(1, "Pigs on the Wing"), (2, "Dogs")] {
        harness
            .library()
            .add(music, library_track("Pink Floyd", "Animals", number, title));
    }
    harness
}

fn dogs() -> Locator {
    Locator::File("/music/Pink Floyd/Animals/02 Dogs.flac".into())
}

/// What `track`'s file holds, `size` bytes, modified when the library fixture records every
/// file as modified.
fn info(track: Track, size: u64) -> FileInfo {
    FileInfo {
        track,
        container: Container::Flac,
        brand: None,
        size,
        modified: Some(SystemTime::UNIX_EPOCH),
        tag_formats: vec![TagFormat::VorbisComments],
        fields: Vec::new(),
        pictures: Vec::new(),
        other: Vec::new(),
    }
}

fn answer(harness: &mut AppHarness, locator: Locator, read: Result<FileInfo, InspectError>) {
    harness.event(AppEvent::Inspected {
        locator,
        read: read.map(Box::new),
    });
}

#[test]
fn i_in_the_tracks_pane_reads_the_highlighted_file() {
    let mut harness = animals();
    harness.keys("right right down I");
    assert_eq!(harness.inspections(), [dogs()]);
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("File info"), "{screen}");
    assert!(screen.contains("Reading…"), "{screen}");
    assert!(
        screen.contains("/music/Pink Floyd/Animals/02 Dogs.flac"),
        "{screen}"
    );
    assert!(screen.contains("↑↓ scroll"), "the dialog's keys: {screen}");

    // The size and time the library recorded: nothing changed.
    let dogs_track = library_track("Pink Floyd", "Animals", 2, "Dogs");
    answer(&mut harness, dogs(), Ok(info(dogs_track, 0)));
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("Vorbis comments"), "{screen}");
    assert!(screen.contains("Title"), "the tags: {screen}");
    assert!(!screen.contains("Changed since the last scan"), "{screen}");

    harness.keys("I");
    let screen = harness.snapshot(100, 30);
    assert!(!screen.contains("File info"), "I closes it: {screen}");
}

#[test]
fn a_file_changed_since_the_scan_says_so() {
    let mut harness = animals();
    harness.keys("right right down I");
    let dogs_track = library_track("Pink Floyd", "Animals", 2, "Dogs");
    answer(&mut harness, dogs(), Ok(info(dogs_track, 4096)));
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("Changed since the last scan"), "{screen}");
}

#[test]
fn a_file_that_cant_be_read_says_why() {
    let mut harness = animals();
    harness.keys("right right down I");
    answer(
        &mut harness,
        dogs(),
        Err(InspectError("couldn't read it: gone".to_owned())),
    );
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("couldn't read it: gone"), "{screen}");
}

#[test]
fn an_answer_for_another_file_or_after_closing_is_dropped() {
    let mut harness = animals();
    harness.keys("right right down I");
    let pigs = Locator::File("/music/Pink Floyd/Animals/01 Pigs on the Wing.flac".into());
    let pigs_track = library_track("Pink Floyd", "Animals", 1, "Pigs on the Wing");
    answer(&mut harness, pigs, Ok(info(pigs_track, 0)));
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("Reading…"), "{screen}");

    harness.keys("esc");
    let dogs_track = library_track("Pink Floyd", "Animals", 2, "Dogs");
    answer(&mut harness, dogs(), Ok(info(dogs_track, 0)));
    let screen = harness.snapshot(100, 30);
    assert!(!screen.contains("File info"), "{screen}");
}

#[test]
fn i_does_nothing_on_the_artists_and_albums_panes() {
    let mut harness = animals();
    harness.keys("I right I");
    assert_eq!(harness.inspections(), []);
    let screen = harness.snapshot(100, 30);
    assert!(!screen.contains("File info"), "{screen}");
}

#[test]
fn i_in_the_queue_reads_the_cursors_entry_in_or_out_of_the_library() {
    let mut harness = animals();
    let dogs_track = library_track("Pink Floyd", "Animals", 2, "Dogs");
    let loose = track("Loose", 200);
    let loose_file = loose.locator.clone();
    harness
        .app_mut()
        .play(vec![dogs_track.clone(), loose.clone()], None);
    harness.keys("2 I");
    assert_eq!(harness.inspections(), [dogs()]);
    answer(&mut harness, dogs(), Ok(info(dogs_track, 4096)));
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("Changed since the last scan"), "{screen}");

    harness.keys("esc down I");
    assert_eq!(harness.inspections(), std::slice::from_ref(&loose_file));
    answer(&mut harness, loose_file, Ok(info(loose, 4096)));
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("Vorbis comments"), "{screen}");
    assert!(
        !screen.contains("Changed since the last scan"),
        "the library has no record of a file outside it: {screen}"
    );
}
