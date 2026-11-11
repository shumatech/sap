// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Playing playlists, through the app against a real playlist store and library (DESIGN.md
//! §3.8).

use std::fs::{self, File};
use std::time::SystemTime;

use tempfile::TempDir;

use super::*;

/// The app with Rush's *Moving Pictures* in the library, its files in the folder returned, and
/// *Road Trip* in the playlist directory, changed 3½ days ago: two of its tracks, a stream
/// between them, and a file that's gone.
fn playlist_harness() -> (AppHarness, TempDir) {
    let mut harness = AppHarness::new();
    let folder = TempDir::new().unwrap();
    let music = harness
        .library()
        .source("Music", folder.path().to_str().unwrap());
    let album = folder.path().join("Rush/Moving Pictures");
    fs::create_dir_all(&album).unwrap();
    let mut paths = Vec::new();
    for (number, title) in [(1, "Tom Sawyer"), (2, "Red Barchetta"), (3, "YYZ")] {
        let path = album.join(format!("{number:02} {title}.flac"));
        File::create(&path).unwrap();
        let mut track = library_track("Rush", "Moving Pictures", number, title);
        track.locator = Locator::File(path.clone());
        harness.library().add(music, track);
        paths.push(path);
    }
    let text = format!(
        "#EXTM3U\n{}\n#EXTINF:-1,Radio\nhttp://example.com/stream\n{}\n\
         #EXTINF:200,Nobody - Gone\n/nowhere/Gone.flac\n",
        paths[0].display(),
        paths[2].display()
    );
    let playlist = harness.playlist_dir().join("Road Trip.m3u8");
    fs::write(&playlist, text).unwrap();
    let write = harness.library().write();
    write
        .add_playlist_file(&playlist, SystemTime::now())
        .unwrap();
    write.commit().unwrap();
    let modified = SystemTime::now() - Duration::from_hours(84);
    File::options()
        .write(true)
        .open(&playlist)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    (harness, folder)
}

#[test]
fn enter_replaces_the_queue_with_the_playlist_and_plays_it() {
    let (mut harness, _music) = playlist_harness();
    harness.queue(vec![track("Limelight", 259)]);
    harness.keys("3 enter");
    assert_eq!(
        titles(&harness),
        ["Tom Sawyer", "YYZ", "Nobody - Gone"],
        "the stream is left out, the gone file kept"
    );
    assert_eq!(told(&harness)[0], "load 01 Tom Sawyer");
    assert_eq!(harness.player().status().state, PlayState::Playing);
    insta::assert_snapshot!(harness.snapshot(100, 16));

    harness.keys("2 u");
    assert_eq!(titles(&harness), ["Limelight"], "undone in the Queue");
}

#[test]
fn a_shift_a_and_i_add_the_playlist_without_playing() {
    let (mut harness, _music) = playlist_harness();
    harness.queue(vec![track("Limelight", 259)]);
    harness.keys("3 a");
    assert_eq!(
        titles(&harness),
        ["Limelight", "Tom Sawyer", "YYZ", "Nobody - Gone"]
    );
    assert!(told(&harness).is_empty(), "nothing plays");
    harness.keys("2 u 3 A");
    assert_eq!(
        titles(&harness),
        ["Tom Sawyer", "YYZ", "Nobody - Gone", "Limelight"]
    );
    harness.keys("2 u end enter 3 i");
    assert_eq!(
        titles(&harness),
        ["Limelight", "Tom Sawyer", "YYZ", "Nobody - Gone"],
        "after the current track"
    );
}

#[test]
fn enter_in_the_preview_plays_from_that_entry() {
    let (mut harness, _music) = playlist_harness();
    harness.keys("3 right down down enter");
    assert_eq!(told(&harness)[0], "load 03 YYZ");
    harness.keys("left right down enter");
    assert_eq!(
        told(&harness)[0],
        "load 03 YYZ",
        "the stream can't play: the next entry does"
    );
}
