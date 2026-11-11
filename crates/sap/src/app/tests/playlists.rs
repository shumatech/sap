// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Playing playlists, through the app against a real playlist store and library (DESIGN.md
//! §3.8).

use std::fs::{self, File};
use std::time::SystemTime;

use sap_core::model::PlaylistId;
use sap_library::LibraryCommand;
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

/// Does what the library service does with the playlist commands sent since the last call,
/// against the harness's library, and reports it to the app. Returns the commands.
fn serve(harness: &mut AppHarness) -> Vec<LibraryCommand> {
    let commands = harness.library_commands();
    for command in &commands {
        let write = harness.library().write();
        let events = match command {
            LibraryCommand::AddPlaylists(from) => {
                let files = if from.is_dir() {
                    sap_library::playlists::playlist_files(from)
                } else {
                    vec![from.clone()]
                };
                let added: Vec<_> = files
                    .iter()
                    .map(|file| write.add_playlist_file(file, SystemTime::now()).unwrap())
                    .collect();
                let new = added.iter().filter(|(_, new)| *new).count();
                vec![
                    LibraryEvent::Changed,
                    LibraryEvent::PlaylistsAdded {
                        from: from.clone(),
                        playlists: added.into_iter().map(|(id, _)| id).collect(),
                        new,
                    },
                ]
            }
            LibraryCommand::MovePlaylist { playlist, path } => {
                write.move_playlist_file(*playlist, path).unwrap();
                vec![LibraryEvent::Changed]
            }
            LibraryCommand::RemovePlaylist(playlist) => {
                write.remove_playlist(*playlist).unwrap();
                vec![LibraryEvent::Changed]
            }
            other => panic!("not a playlist command: {other:?}"),
        };
        write.commit().unwrap();
        for event in events {
            harness.event(AppEvent::Library(event));
        }
    }
    commands
}

#[test]
fn o_lists_a_playlist_from_anywhere_and_the_cursor_goes_to_it() {
    let (mut harness, _music) = playlist_harness();
    let downloads = TempDir::new().unwrap();
    let summer = downloads.path().join("summer-mix.m3u");
    fs::write(&summer, "#EXTM3U\n").unwrap();
    harness
        .app_mut()
        .screen_mut()
        .set_playlist_dir(Some(downloads.path().to_owned()));
    harness.keys("3 o end enter");
    assert_eq!(
        serve(&mut harness),
        [LibraryCommand::AddPlaylists(summer.clone())]
    );
    let screen = harness.snapshot(100, 16);
    assert!(screen.contains("▌↗ summer-mix.m3u"), "{screen}");

    // Opening it again lists it once, and says so.
    harness.keys("o end enter");
    serve(&mut harness);
    let screen = harness.snapshot(100, 16);
    assert!(screen.contains("2 playlists"), "{screen}");
    assert!(
        screen.contains("summer-mix.m3u is already listed"),
        "{screen}"
    );
}

#[test]
fn opening_a_folder_lists_every_playlist_under_it_skipping_those_listed() {
    let (mut harness, _music) = playlist_harness();
    let dir = harness.playlist_dir().to_owned();
    fs::create_dir_all(dir.join("Old")).unwrap();
    fs::write(dir.join("Old/Commute.m3u"), "#EXTM3U\n").unwrap();
    fs::write(dir.join("Workout.m3u8"), "#EXTM3U\n").unwrap();
    harness
        .app_mut()
        .screen_mut()
        .set_playlist_dir(Some(dir.clone()));
    // `./` is the folder itself; the cursor starts past it.
    harness.keys("3 o home enter");
    assert_eq!(serve(&mut harness), [LibraryCommand::AddPlaylists(dir)]);
    let screen = harness.snapshot(160, 16);
    assert!(screen.contains("3 playlists"), "{screen}");
    assert!(
        screen.contains("Added 2 playlists from"),
        "Road Trip was listed already: {screen}"
    );
    assert!(screen.contains("(1 already listed)"), "{screen}");
}

#[test]
fn n_renames_the_file_and_its_row_follows_it() {
    let (mut harness, _music) = playlist_harness();
    let dir = harness.playlist_dir().to_owned();
    harness.keys("3 n ctrl-u A l o n g enter");
    assert!(!dir.join("Road Trip.m3u8").exists());
    assert!(dir.join("Along.m3u8").is_file(), "the extension is kept");
    assert_eq!(
        serve(&mut harness),
        [LibraryCommand::MovePlaylist {
            playlist: PlaylistId(1),
            path: dir.join("Along.m3u8"),
        }]
    );
    let screen = harness.snapshot(100, 16);
    assert!(screen.contains("▌Along"), "{screen}");
    assert!(screen.contains("4 tracks"), "still read: {screen}");
}

#[test]
fn d_takes_a_playlist_off_the_list_and_keeps_its_file() {
    let (mut harness, _music) = playlist_harness();
    harness.keys("3 d y");
    assert_eq!(
        serve(&mut harness),
        [LibraryCommand::RemovePlaylist(PlaylistId(1))]
    );
    assert!(harness.playlist_dir().join("Road Trip.m3u8").is_file());
    let screen = harness.snapshot(100, 16);
    assert!(screen.contains("No playlists yet"), "{screen}");
}
