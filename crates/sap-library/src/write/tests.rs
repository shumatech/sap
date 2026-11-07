// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::time::Duration;

use super::*;
use crate::album_artist::VARIOUS_ARTISTS;
use crate::fixture::track;

fn token(size: u64, seconds: u64) -> ChangeToken {
    ChangeToken {
        size,
        modified: SystemTime::UNIX_EPOCH + Duration::from_secs(seconds),
    }
}

fn artist(name: &str) -> AlbumArtist {
    AlbumArtist {
        name: name.to_owned(),
        sort_name: None,
    }
}

/// Rows of a query, as strings.
fn rows(db: &LibraryDb, sql: &str) -> Vec<String> {
    let mut statement = db.conn().prepare(sql).unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn sources_are_added_in_order() {
    let mut db = LibraryDb::open_in_memory().unwrap();
    let write = db.write().unwrap();
    let music = write
        .add_source("folder", "Music", "/music", SystemTime::UNIX_EPOCH)
        .unwrap();
    let nas = write
        .add_source("folder", "NAS", "/nas", SystemTime::UNIX_EPOCH)
        .unwrap();
    assert!(
        write
            .add_source("folder", "Again", "/music", SystemTime::UNIX_EPOCH)
            .is_err(),
        "a location is one source"
    );
    write
        .set_scanned(nas, SystemTime::UNIX_EPOCH + Duration::from_secs(5))
        .unwrap();
    write.commit().unwrap();
    assert_ne!(music, nas);
    assert_eq!(
        rows(
            &db,
            "SELECT name || ' ' || priority || ' ' || coalesce(last_scan_at, '-') \
             FROM sources ORDER BY id"
        ),
        ["Music 1 -", "NAS 2 5000000000"]
    );
}

#[test]
fn nothing_is_saved_without_commit() {
    let mut db = LibraryDb::open_in_memory().unwrap();
    let write = db.write().unwrap();
    write
        .add_source("folder", "Music", "/music", SystemTime::UNIX_EPOCH)
        .unwrap();
    drop(write);
    assert_eq!(rows(&db, "SELECT name FROM sources"), Vec::<String>::new());
}

#[test]
fn tracks_are_written_with_their_change_token() {
    let mut db = LibraryDb::open_in_memory().unwrap();
    let write = db.write().unwrap();
    let music = write
        .add_source("folder", "Music", "/music", SystemTime::UNIX_EPOCH)
        .unwrap();
    let one: Track = track("/music/a/1.flac")
        .artists(&["Simon & Garfunkel", "Paul Simon"])
        .album("Live")
        .title("One")
        .into();
    write
        .put_track(music, &one, token(1234, 7), &artist(VARIOUS_ARTISTS))
        .unwrap();
    write.commit().unwrap();
    assert_eq!(
        rows(
            &db,
            "SELECT locator || ' ' || directory || ' ' || size || ' ' || mtime FROM tracks"
        ),
        ["/music/a/1.flac /music/a 1234 7000000000"]
    );
    assert_eq!(
        rows(
            &db,
            "SELECT artists.name || ' / ' || albums.title FROM albums \
             JOIN artists ON artists.id = albums.artist_id"
        ),
        ["Various Artists / Live"]
    );
    assert_eq!(
        rows(
            &db,
            "SELECT artists.name FROM track_artists \
             JOIN artists ON artists.id = artist_id ORDER BY position"
        ),
        ["Simon & Garfunkel", "Paul Simon"]
    );
}

#[test]
fn a_track_is_replaced_by_locator() {
    let mut db = LibraryDb::open_in_memory().unwrap();
    let write = db.write().unwrap();
    let music = write
        .add_source("folder", "Music", "/music", SystemTime::UNIX_EPOCH)
        .unwrap();
    let before: Track = track("/music/a/1.flac")
        .artists(&["A", "B"])
        .album("Old")
        .title("Before")
        .into();
    let first = write
        .put_track(music, &before, token(1, 1), &artist("A"))
        .unwrap();
    let after: Track = track("/music/a/1.flac")
        .artist("C")
        .album("New")
        .title("After")
        .into();
    let second = write
        .put_track(music, &after, token(2, 2), &artist("C"))
        .unwrap();
    write.commit().unwrap();
    assert_eq!(first, second, "the row is kept");
    assert_eq!(
        rows(&db, "SELECT title || ' ' || size FROM tracks"),
        ["After 2"]
    );
    assert_eq!(
        rows(
            &db,
            "SELECT artists.name FROM track_artists JOIN artists ON artists.id = artist_id"
        ),
        ["C"],
        "the old credits are gone"
    );
}

#[test]
fn artists_and_albums_are_shared_by_normalized_name() {
    let mut db = LibraryDb::open_in_memory().unwrap();
    let write = db.write().unwrap();
    let music = write
        .add_source("folder", "Music", "/music", SystemTime::UNIX_EPOCH)
        .unwrap();
    let nas = write
        .add_source("folder", "NAS", "/nas", SystemTime::UNIX_EPOCH)
        .unwrap();
    let flac: Track = track("/music/pf/1.flac")
        .artist("Pink Floyd")
        .album("Animals")
        .year(1977)
        .into();
    let mp3: Track = track("/nas/pf/1.mp3")
        .artist("pink  floyd")
        .sort_names("Pink Floyd", "Pink Floyd")
        .album("ANIMALS")
        .into();
    write
        .put_track(music, &flac, token(1, 1), &artist("Pink Floyd"))
        .unwrap();
    write
        .put_track(
            nas,
            &mp3,
            token(1, 1),
            &AlbumArtist {
                name: "pink  floyd".to_owned(),
                sort_name: Some("Pink Floyd".to_owned()),
            },
        )
        .unwrap();
    write.commit().unwrap();
    assert_eq!(
        rows(
            &db,
            "SELECT name || ' = ' || coalesce(sort_name, '-') FROM artists"
        ),
        ["Pink Floyd = Pink Floyd"],
        "the first spelling, with the sort name filled in later"
    );
    assert_eq!(
        rows(&db, "SELECT title || ' ' || year FROM albums"),
        ["Animals 1977"]
    );
}

#[test]
fn paths_that_arent_utf8_are_refused() {
    #[cfg(unix)]
    {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt as _;
        use std::path::PathBuf;

        let mut db = LibraryDb::open_in_memory().unwrap();
        let write = db.write().unwrap();
        let music = write
            .add_source("folder", "Music", "/music", SystemTime::UNIX_EPOCH)
            .unwrap();
        let mut bad: Track = track("/music/x.flac").into();
        bad.locator = Locator::File(PathBuf::from(OsStr::from_bytes(b"/music/\xFF.flac")));
        assert!(matches!(
            write.put_track(music, &bad, token(1, 1), &artist("")),
            Err(DbError::NotUtf8(_))
        ));
    }
}

#[test]
fn the_upsert_names_every_column_once() {
    let sql = upsert_track_sql();
    assert!(sql.contains("?35)"), "{sql}");
    assert!(!sql.contains("?36"));
    assert!(
        !sql.contains("locator = excluded"),
        "the conflict key isn't updated"
    );
    assert!(sql.contains("album_id = excluded.album_id"));
}
