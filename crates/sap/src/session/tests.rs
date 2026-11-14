// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::fs;
use std::time::Duration;

use tempfile::TempDir;

use super::*;

fn store() -> (TempDir, SessionStore) {
    let dir = TempDir::new().unwrap();
    // A directory that doesn't exist yet: saving makes it.
    let store = SessionStore::new(dir.path().join("state"));
    (dir, store)
}

#[test]
fn nothing_saved_is_the_defaults_without_a_warning() {
    let (_dir, store) = store();
    assert_eq!(
        store.load_preferences(),
        Loaded {
            value: Preferences::default(),
            warning: None
        }
    );
    assert_eq!(store.load_session().value, Session::default());
    assert_eq!(store.load_session().warning, None);
}

#[test]
fn what_is_saved_loads_again() {
    let (_dir, store) = store();
    let preferences = Preferences {
        volume: Some(35),
        repeat: Repeat::All,
        layout: Some(PlayerLayout::Expanded),
        artists: Some(ArtistsView::Track),
        preview: Some(false),
        styles: Styles {
            artists: Some(Style::Text),
            albums: Some(Style::Artwork),
            tracks: Some(Style::Details),
            queue: Some(Rows::TwoLine),
        },
    };
    let session = Session {
        display: Display::Inline,
        mode: Mode::Playlists,
        current: Some(3),
        position: Some(Duration::from_millis(83_250)),
        playlist_dir: Some("/home/u/Music/Playlists".into()),
        queue_cursor: Some(5),
        playlist: Some(7),
        source: Some(2),
        library: LibrarySession {
            filter: Some("genre=rock year>=1970".to_owned()),
            focus: Some(Pane::Albums),
            artist: Some(Picked::Row(12)),
            album: Some(Picked::All(AllEntry::All)),
            track: Some(101),
        },
    };
    store.save_preferences(&preferences).unwrap();
    store.save_session(&session).unwrap();
    assert_eq!(store.load_preferences().value, preferences);
    assert_eq!(store.load_session().value, session);

    // Human-readable, and saying who wrote it.
    let text = fs::read_to_string(store.session_file()).unwrap();
    assert!(text.starts_with("# Written by sap"), "{text}");
    assert!(text.contains("position = \"1m 23s 250ms\""), "{text}");
    assert!(text.contains("display = \"inline\""), "{text}");
    let text = fs::read_to_string(store.session_file()).unwrap();
    assert!(
        text.contains("[library]\nfilter = \"genre=rock year>=1970\""),
        "{text}"
    );
    assert!(text.contains("album = \"all\""), "the All entry: {text}");
    assert!(text.contains("artist = 12"), "{text}");
    let text = fs::read_to_string(store.preferences_file()).unwrap();
    assert!(text.contains("[styles]\nartists = \"text\""), "{text}");
    assert!(text.contains("queue = \"two_line\""), "{text}");
}

#[test]
fn saving_replaces_the_file_whole_and_leaves_nothing_else() {
    let (_dir, store) = store();
    store.save_session(&Session::default()).unwrap();
    store
        .save_session(&Session {
            current: Some(1),
            ..Session::default()
        })
        .unwrap();
    assert_eq!(store.load_session().value.current, Some(1));
    let files: Vec<String> = fs::read_dir(store.session_file().parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(files, ["session.toml"], "no temporary file is left");
}

#[test]
fn a_file_that_cannot_be_parsed_is_the_defaults_with_a_warning() {
    let (_dir, store) = store();
    store.save_preferences(&Preferences::default()).unwrap();
    fs::write(store.preferences_file(), "volume = \"loud\"\n").unwrap();
    let loaded = store.load_preferences();
    assert_eq!(loaded.value, Preferences::default());
    let warning = loaded.warning.expect("a warning");
    assert!(
        warning.starts_with("Couldn't read preferences.toml, so it starts afresh"),
        "{warning}"
    );

    fs::write(store.session_file(), "[[[").unwrap();
    assert!(store.load_session().warning.is_some());
}

#[test]
fn missing_and_unknown_keys_are_fine() {
    let (_dir, store) = store();
    fs::create_dir_all(store.session_file().parent().unwrap()).unwrap();
    fs::write(
        store.session_file(),
        "mode = \"queue\"\nfrom_a_newer_sap = 1\n[also_newer]\nx = 2\n",
    )
    .unwrap();
    assert_eq!(
        store.load_session(),
        Loaded {
            value: Session {
                mode: Mode::Queue,
                ..Session::default()
            },
            warning: None
        }
    );
}

#[test]
fn the_saved_layout_and_artists_start_only_when_the_config_says_last() {
    use ArtistsView::{Album, Track};
    use PlayerLayout::{Compact, Expanded};
    let saved = |layout, artists| Preferences {
        layout,
        artists,
        ..Preferences::default()
    };
    // (saved, the config, what starts)
    let layouts = [
        (Some(Expanded), StartLayout::Last, Expanded),
        (None, StartLayout::Last, Compact),
        (Some(Expanded), StartLayout::Compact, Compact),
        (Some(Compact), StartLayout::Expanded, Expanded),
        (None, StartLayout::Expanded, Expanded),
    ];
    for (layout, config, starts) in layouts {
        assert_eq!(
            saved(layout, None).layout_for(config),
            starts,
            "saved {layout:?}, config {config:?}"
        );
    }
    let artists = [
        (Some(Track), StartArtists::Last, Track),
        (None, StartArtists::Last, Album),
        (Some(Track), StartArtists::Album, Album),
        (Some(Album), StartArtists::Track, Track),
    ];
    for (artists, config, starts) in artists {
        assert_eq!(
            saved(None, artists).artists_for(config),
            starts,
            "saved {artists:?}, config {config:?}"
        );
    }
}

#[test]
fn preferences_saved_with_the_configs_values_still_load() {
    let (_dir, store) = store();
    fs::create_dir_all(store.preferences_file().parent().unwrap()).unwrap();
    // As saved before `"last"`: with the config's values in `[config]`.
    fs::write(
        store.preferences_file(),
        "volume = 40\nlayout = \"expanded\"\n\n[config]\nlayout = \"compact\"\nartists = \"album\"\n",
    )
    .unwrap();
    let loaded = store.load_preferences();
    assert_eq!(loaded.warning, None);
    assert_eq!(loaded.value.volume, Some(40));
    assert_eq!(loaded.value.layout, Some(PlayerLayout::Expanded));
}
