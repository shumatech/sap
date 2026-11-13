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

#[test]
fn w_saves_the_queue_as_a_new_playlist_that_is_then_listed() {
    let (mut harness, _music) = playlist_harness();
    harness.keys("3 enter 2 w S u m m e r enter");
    let saved = harness.playlist_dir().join("Summer.m3u8");
    let text = fs::read_to_string(&saved).unwrap();
    assert_eq!(
        text.lines().filter(|line| !line.starts_with('#')).count(),
        3,
        "the files queued, the gone one too: {text}"
    );
    assert!(text.contains("01 Tom Sawyer.flac") && text.contains("/nowhere/Gone.flac"));
    assert_eq!(
        harness.toast(),
        Some(("Saved 3 tracks as Summer".to_owned(), false))
    );
    assert_eq!(serve(&mut harness), [LibraryCommand::AddPlaylists(saved)]);
    harness.keys("3");
    let screen = harness.snapshot(100, 16);
    assert!(
        screen.contains("▌Summer"),
        "the cursor goes to it: {screen}"
    );
}

#[test]
fn w_replaces_or_appends_to_a_playlist_after_asking() {
    let (mut harness, _music) = playlist_harness();
    let road_trip = harness.playlist_dir().join("Road Trip.m3u8");
    let entries = |path: &Path| {
        fs::read_to_string(path)
            .unwrap()
            .lines()
            .filter(|line| !line.starts_with('#'))
            .count()
    };
    harness.queue(vec![track("Limelight", 259)]);
    harness.keys("2 w down enter");
    let screen = harness.snapshot(100, 16);
    assert!(
        screen.contains("Replace its 4 tracks with the 1 queued track"),
        "{screen}"
    );
    harness.keys("a");
    assert_eq!(entries(&road_trip), 5, "appended");
    assert_eq!(
        harness.toast(),
        Some(("Added 1 track to Road Trip".to_owned(), false))
    );
    harness.keys("3");
    let screen = harness.snapshot(100, 16);
    assert!(screen.contains("5 tracks"), "read again: {screen}");

    harness.keys("2 w down enter r");
    assert_eq!(entries(&road_trip), 1, "replaced");
    assert_eq!(
        harness.toast(),
        Some(("Saved 1 track to Road Trip".to_owned(), false))
    );
    assert_eq!(harness.library_commands(), [], "still the same playlist");
}

#[test]
fn saving_over_a_file_that_is_not_listed_asks_then_lists_it() {
    let (mut harness, _music) = playlist_harness();
    let old = harness.playlist_dir().join("Old.m3u");
    fs::write(&old, "/nowhere/old.mp3\n").unwrap();
    harness.queue(vec![track("Limelight", 259)]);
    harness.keys("2 w O l d enter");
    let screen = harness.snapshot(100, 16);
    assert!(screen.contains("Update \"Old.m3u\"?"), "{screen}");
    assert_eq!(
        fs::read_to_string(&old).unwrap(),
        "/nowhere/old.mp3\n",
        "not yet"
    );
    harness.keys("a");
    let text = fs::read_to_string(&old).unwrap();
    assert!(
        text.contains("/nowhere/old.mp3") && text.contains("Limelight"),
        "{text}"
    );
    assert_eq!(serve(&mut harness), [LibraryCommand::AddPlaylists(old)]);
}

/// Lists a filter playlist called `name` in the playlist directory, holding `text`.
fn add_filters(harness: &mut AppHarness, name: &str, text: &str) {
    let path = harness.playlist_dir().join(format!("{name}.flt"));
    fs::write(&path, text).unwrap();
    let write = harness.library().write();
    write.add_playlist_file(&path, SystemTime::now()).unwrap();
    write.commit().unwrap();
}

#[test]
fn enter_on_a_filter_playlist_queues_what_its_lines_match_each_once() {
    let (mut harness, _music) = playlist_harness();
    add_filters(&mut harness, "Rush", "title=YYZ\nartist=Rush\n");
    harness.keys("3 down enter");
    assert_eq!(
        titles(&harness),
        ["YYZ", "Tom Sawyer", "Red Barchetta"],
        "YYZ from the first line isn't queued again by the second"
    );
    assert_eq!(told(&harness)[0], "load 03 YYZ");
}

#[test]
fn enter_on_a_filter_line_plays_from_its_first_track_and_skipped_lines_say_why() {
    let (mut harness, _music) = playlist_harness();
    add_filters(
        &mut harness,
        "Rush",
        "# a comment isn't numbered\ntitle=YYZ\nyeer>1970\nartist=Rush\n",
    );
    harness.keys("3 down right down down enter");
    assert_eq!(titles(&harness), ["YYZ", "Tom Sawyer", "Red Barchetta"]);
    assert_eq!(
        told(&harness)[0],
        "load 01 Tom Sawyer",
        "the third line's first"
    );
    assert_eq!(
        harness.toast(),
        Some((
            "Rush: line 2 skipped: unknown field 'yeer' — did you mean 'year'?".to_owned(),
            true
        ))
    );

    harness.keys("left");
    harness.queue(Vec::new());
    harness.keys("right down enter");
    assert_eq!(
        told(&harness)[0],
        "load 01 Tom Sawyer",
        "a line that adds nothing plays from the next one's first"
    );
}

#[test]
fn a_filter_playlist_that_matches_nothing_says_so_and_queues_nothing() {
    let (mut harness, _music) = playlist_harness();
    harness.queue(vec![track("Limelight", 259)]);
    add_filters(&mut harness, "Jazz", "genre=jazz\n");
    harness.keys("3 a");
    assert_eq!(titles(&harness), ["Limelight"]);
    assert_eq!(
        harness.toast(),
        Some(("Jazz matches no tracks".to_owned(), false))
    );
}

#[test]
fn appending_a_filter_playlist_says_how_many_were_added_then_what_was_skipped() {
    let (mut harness, _music) = playlist_harness();
    harness.queue(vec![track("Limelight", 259)]);
    add_filters(&mut harness, "Rush", "artist=Rush\nyeer>1970\n");
    harness.keys("3 down a");
    assert_eq!(
        titles(&harness),
        ["Limelight", "Tom Sawyer", "Red Barchetta", "YYZ"]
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
        ["Rush: line 2 skipped: unknown field 'yeer' — did you mean 'year'?"]
    );
}

/// Types `text`, a key a character.
fn type_text(harness: &mut AppHarness, text: &str) {
    for c in text.chars() {
        harness.event(AppEvent::Key(sap_ui::keymap::KeyChord::char(c)));
    }
}

/// Filters the Library by `filter`, the panes focused after. The filter's `RememberFilter` is
/// dropped.
fn filter_library(harness: &mut AppHarness, filter: &str) {
    harness.keys("1 tab");
    type_text(harness, filter);
    harness.keys("enter");
    harness.library_commands();
}

#[test]
fn w_in_the_library_saves_the_filter_as_a_new_filter_playlist_that_is_then_listed() {
    let (mut harness, _music) = playlist_harness();
    filter_library(&mut harness, "artist=Rush");
    harness.keys("w");
    type_text(&mut harness, "Rush");
    harness.keys("enter");
    let saved = harness.playlist_dir().join("Rush.flt");
    assert_eq!(
        fs::read_to_string(&saved).unwrap(),
        format!("{}\nartist=Rush\n", sap_core::playlist::FILTERS_HEADER)
    );
    assert_eq!(
        harness.toast(),
        Some(("Saved the filter as Rush".to_owned(), false))
    );
    assert_eq!(serve(&mut harness), [LibraryCommand::AddPlaylists(saved)]);
    harness.keys("3 down");
    let screen = harness.snapshot(100, 16);
    assert!(screen.contains("1 filter · 3 tracks"), "{screen}");
}

#[test]
fn w_in_the_library_appends_a_filter_once_or_replaces_after_asking() {
    let (mut harness, _music) = playlist_harness();
    add_filters(&mut harness, "Rush", "title=YYZ\n");
    let rush = harness.playlist_dir().join("Rush.flt");
    filter_library(&mut harness, "artist=Rush");
    harness.keys("w down enter");
    let screen = harness.snapshot(100, 16);
    assert!(
        screen.contains("Append this filter as the 2nd"),
        "only the filter playlist is offered: {screen}"
    );
    harness.keys("a");
    assert_eq!(
        fs::read_to_string(&rush).unwrap(),
        "title=YYZ\nartist=Rush\n"
    );
    assert_eq!(
        harness.toast(),
        Some(("Added the filter to Rush".to_owned(), false))
    );

    harness.keys("w down enter a");
    assert_eq!(
        fs::read_to_string(&rush).unwrap(),
        "title=YYZ\nartist=Rush\n"
    );
    assert_eq!(
        harness.toast(),
        Some(("Rush already has that filter".to_owned(), false))
    );

    harness.keys("w down enter r");
    assert_eq!(
        fs::read_to_string(&rush).unwrap(),
        format!("{}\nartist=Rush\n", sap_core::playlist::FILTERS_HEADER)
    );
    assert_eq!(
        harness.toast(),
        Some(("Saved the filter to Rush".to_owned(), false))
    );
}

#[test]
fn w_in_the_library_with_no_filter_says_so() {
    let (mut harness, _music) = playlist_harness();
    harness.keys("1 w");
    assert_eq!(
        harness.toast(),
        Some((
            "No filter to save: Tab to the filter bar and type one".to_owned(),
            false
        ))
    );
}

#[test]
fn e_edits_a_line_in_the_library_and_w_saves_over_it_then_shows_it() {
    let (mut harness, _music) = playlist_harness();
    add_filters(&mut harness, "Rush", "# mine\ntitle=YYZ\nartist=Rush\n");
    let rush = harness.playlist_dir().join("Rush.flt");
    harness.keys("3 down right down e");
    assert_eq!(harness.app().state().ui.mode, ManagerMode::Library);
    let screen = harness.snapshot(100, 16);
    assert!(screen.contains("Editing ▏artist=Rush"), "{screen}");
    assert!(screen.contains("line 2 of 2 · Rush"), "{screen}");

    // The filter bar has focus, the cursor at the end of the line.
    type_text(&mut harness, " title=Tom");
    harness.keys("enter 2 1");
    let screen = harness.snapshot(100, 16);
    assert!(
        screen.contains("Editing ▏artist=Rush title=Tom"),
        "a mode switch keeps the editing: {screen}"
    );
    assert!(screen.contains("w save line  Esc stop editing"), "{screen}");
    harness.keys("w enter");
    assert_eq!(
        fs::read_to_string(&rush).unwrap(),
        "# mine\ntitle=YYZ\nartist=Rush title=Tom\n"
    );
    assert_eq!(
        harness.toast(),
        Some(("Saved line 2 of Rush".to_owned(), false))
    );
    assert_eq!(harness.app().state().ui.mode, ManagerMode::Playlists);
    let screen = harness.snapshot(100, 16);
    assert!(
        screen.contains("▌2  artist=Rush title=Tom"),
        "on the line: {screen}"
    );

    harness.keys("1");
    let screen = harness.snapshot(100, 16);
    assert!(
        screen.contains("Filter ▏artist=Rush title=Tom"),
        "done: {screen}"
    );
}

#[test]
fn a_line_that_changed_on_disk_is_not_saved_over_and_the_editing_goes_on() {
    let (mut harness, _music) = playlist_harness();
    add_filters(&mut harness, "Rush", "title=YYZ\nartist=Rush\n");
    let rush = harness.playlist_dir().join("Rush.flt");
    harness.keys("3 down right down e");
    fs::write(&rush, "title=YYZ\nartist=Yes\n").unwrap();
    harness.keys("enter w enter");
    assert_eq!(
        fs::read_to_string(&rush).unwrap(),
        "title=YYZ\nartist=Yes\n"
    );
    assert_eq!(
        harness.toast(),
        Some((
            "Couldn't save line 2 of Rush: the file has changed since (line 2 isn't what it was)"
                .to_owned(),
            true
        ))
    );
    assert_eq!(harness.app().state().ui.mode, ManagerMode::Library);
    let screen = harness.snapshot(100, 16);
    assert!(screen.contains("Editing ▏artist=Rush"), "{screen}");
}

/// Road Trip's file's entries, by their paths' file names.
fn road_trip_files(harness: &AppHarness) -> Vec<String> {
    fs::read_to_string(harness.playlist_dir().join("Road Trip.m3u8"))
        .unwrap()
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| line.rsplit('/').next().unwrap_or(line).to_owned())
        .collect()
}

const ROAD_TRIP_FILES: [&str; 4] = ["01 Tom Sawyer.flac", "stream", "03 YYZ.flac", "Gone.flac"];

#[test]
fn d_deletes_a_track_held_until_the_cursor_leaves_the_playlist() {
    let (mut harness, _music) = playlist_harness();
    add_filters(&mut harness, "Rush", "artist=Rush\n");
    harness.keys("3 right d");
    assert_eq!(
        harness.toast(),
        Some((
            "Deleted 1 Tom Sawyer — Rush from Road Trip · u undo".to_owned(),
            false
        ))
    );
    assert_eq!(
        road_trip_files(&harness),
        ROAD_TRIP_FILES,
        "not written yet"
    );
    let screen = harness.snapshot(100, 16);
    assert!(screen.contains("Road Trip ●"), "{screen}");
    assert!(screen.contains("3 tracks"), "{screen}");
    assert!(titles(&harness).is_empty(), "the queue isn't touched");

    harness.keys("left down");
    assert_eq!(
        road_trip_files(&harness),
        ["stream", "03 YYZ.flac", "Gone.flac"]
    );
    let screen = harness.snapshot(100, 16);
    assert!(!screen.contains("●"), "{screen}");
}

#[test]
fn held_deletes_are_written_when_the_playlists_view_goes_or_sap_quits() {
    let (mut harness, _music) = playlist_harness();
    harness.keys("3 right d d 2");
    assert_eq!(
        road_trip_files(&harness),
        ["03 YYZ.flac", "Gone.flac"],
        "a mode switch"
    );
    harness.keys("3 right end d");
    let screen = harness.snapshot(100, 16);
    assert!(
        screen.contains("▌1  YYZ"),
        "the cursor on the new last line: {screen}"
    );
    assert_eq!(
        road_trip_files(&harness),
        ["03 YYZ.flac", "Gone.flac"],
        "held"
    );
    harness.keys("ctrl-z");
    assert_eq!(road_trip_files(&harness), ["03 YYZ.flac"], "suspending");
    harness.keys("3 right d");
    harness.keys("q");
    assert!(harness.app().state().quit);
    assert!(road_trip_files(&harness).is_empty(), "quitting");
}

#[test]
fn held_deletes_over_a_file_changed_on_disk_are_dropped_and_say_so() {
    let (mut harness, _music) = playlist_harness();
    harness.keys("3 right d");
    let road_trip = harness.playlist_dir().join("Road Trip.m3u8");
    fs::write(&road_trip, "/nowhere/Other.flac\n").unwrap();
    harness.keys("1");
    assert_eq!(
        fs::read_to_string(&road_trip).unwrap(),
        "/nowhere/Other.flac\n"
    );
    assert_eq!(
        harness.toast(),
        Some((
            "Road Trip changed on disk; your change wasn't saved".to_owned(),
            true
        ))
    );
}

#[test]
fn deleting_a_filter_moves_the_line_being_edited_or_ends_its_editing() {
    let (mut harness, _music) = playlist_harness();
    add_filters(&mut harness, "Rush", "title=YYZ\nartist=Rush\ntitle=Tom\n");
    let rush = harness.playlist_dir().join("Rush.flt");
    // Out of the filter bar, back to the preview, and the line before the one being edited.
    harness.keys("3 down right down e enter 3 up d");
    assert_eq!(
        harness.toast(),
        Some(("Deleted 1 title=YYZ from Rush · u undo".to_owned(), false))
    );
    harness.keys("1");
    assert_eq!(
        fs::read_to_string(&rush).unwrap(),
        "artist=Rush\ntitle=Tom\n"
    );
    let screen = harness.snapshot(100, 16);
    assert!(screen.contains("line 1 of 2 · Rush"), "{screen}");
    harness.keys("tab");
    type_text(&mut harness, " year<1990");
    harness.keys("enter w enter");
    assert_eq!(
        fs::read_to_string(&rush).unwrap(),
        "artist=Rush year<1990\ntitle=Tom\n",
        "saved over the line where it is now"
    );

    harness.keys("e enter 3 d 1");
    let screen = harness.snapshot(100, 16);
    assert!(
        screen.contains("Filter ▏artist=Rush year<1990"),
        "deleting the line ends its editing: {screen}"
    );
}

#[test]
fn u_undoes_deletes_and_the_history_outlasts_the_write() {
    let (mut harness, _music) = playlist_harness();
    add_filters(&mut harness, "Rush", "artist=Rush\n");
    harness.keys("3 right d d");
    let screen = harness.snapshot(100, 16);
    assert!(screen.contains("u undo"), "the help bar: {screen}");
    harness.keys("down u");
    assert_eq!(
        harness.toast(),
        Some(("Restored 1 Radio · u undo".to_owned(), false))
    );
    let screen = harness.snapshot(100, 16);
    assert!(screen.contains("▌1  ! Radio"), "the cursor on it: {screen}");
    harness.keys("u");
    assert_eq!(
        harness.toast(),
        Some(("Restored 1 Tom Sawyer — Rush".to_owned(), false))
    );
    let screen = harness.snapshot(100, 16);
    assert!(!screen.contains("●"), "back as the file is: {screen}");
    assert!(!screen.contains("u undo"), "nothing more: {screen}");
    harness.keys("u");
    assert_eq!(
        harness.toast(),
        Some(("Restored 1 Tom Sawyer — Rush".to_owned(), false)),
        "no new toast"
    );

    harness.keys("d left down");
    assert_eq!(
        road_trip_files(&harness),
        ["stream", "03 YYZ.flac", "Gone.flac"],
        "written"
    );
    harness.keys("up right u");
    let screen = harness.snapshot(100, 16);
    assert!(screen.contains("Road Trip ●"), "held again: {screen}");
    harness.keys("left down");
    assert_eq!(road_trip_files(&harness), ROAD_TRIP_FILES, "and written");
}

#[test]
fn u_puts_back_a_line_saved_over() {
    let (mut harness, _music) = playlist_harness();
    add_filters(&mut harness, "Rush", "title=YYZ\nartist=Rush\n");
    let rush = harness.playlist_dir().join("Rush.flt");
    harness.keys("3 down right down e");
    type_text(&mut harness, " year<1990");
    harness.keys("enter w enter");
    assert_eq!(
        fs::read_to_string(&rush).unwrap(),
        "title=YYZ\nartist=Rush year<1990\n"
    );
    harness.keys("u");
    assert_eq!(
        harness.toast(),
        Some(("Restored 2 artist=Rush".to_owned(), false))
    );
    harness.keys("1");
    assert_eq!(
        fs::read_to_string(&rush).unwrap(),
        "title=YYZ\nartist=Rush\n"
    );
}
