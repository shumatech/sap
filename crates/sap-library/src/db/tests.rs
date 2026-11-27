// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use rusqlite::params;

use super::*;

fn tables(db: &LibraryDb) -> Vec<String> {
    let mut statement = db
        .conn()
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name")
        .unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn pragma<T: rusqlite::types::FromSql>(db: &LibraryDb, name: &str) -> T {
    db.conn()
        .pragma_query_value(None, name, |row| row.get(0))
        .unwrap()
}

/// A source, an artist and an album, for tests that need a track's parents.
fn parents(db: &LibraryDb) {
    db.conn()
        .execute_batch(
            "INSERT INTO sources (id, kind, name, location, priority, added_at) \
             VALUES (1, 'folder', 'Music', '/music', 1, 0);
             INSERT INTO artists (id, key, name) VALUES (1, 'a', 'A');
             INSERT INTO albums (id, key, artist_id, title) VALUES (1, 'a b', 1, 'B');",
        )
        .unwrap();
}

fn insert_track(db: &LibraryDb, source: i64, locator: &str) -> rusqlite::Result<usize> {
    db.conn().execute(
        "INSERT INTO tracks (source_id, album_id, locator, directory, mtime, size, quality, \
         codec, bitrate_mode) VALUES (?1, 1, ?2, '/music', 0, 0, 0, 'flac', 'unknown')",
        params![source, locator],
    )
}

#[test]
fn the_migrations_are_valid() {
    migrations().validate().unwrap();
}

#[test]
fn a_new_database_has_the_whole_schema() {
    let db = LibraryDb::open_in_memory().unwrap();
    assert_eq!(db.schema_version().unwrap(), 6);
    assert_eq!(db.path(), None);
    assert_eq!(
        tables(&db),
        [
            "albums",
            "artists",
            "filter_history",
            "playlists",
            "sources",
            "track_artists",
            "track_genres",
            "tracks"
        ]
    );
    assert!(pragma::<bool>(&db, "foreign_keys"));
}

#[test]
fn opening_again_keeps_the_data_and_the_version() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("deep/er/library.db");
    {
        let db = LibraryDb::open(&path).unwrap();
        assert_eq!(db.path(), Some(path.as_path()));
        assert_eq!(pragma::<String>(&db, "journal_mode"), "wal");
        assert_eq!(pragma::<i64>(&db, "synchronous"), 1, "NORMAL");
        parents(&db);
    }
    let db = LibraryDb::open(&path).unwrap();
    assert_eq!(db.schema_version().unwrap(), 6);
    let sources: i64 = db
        .conn()
        .query_row("SELECT count(*) FROM sources", [], |row| row.get(0))
        .unwrap();
    assert_eq!(sources, 1);
    assert!(pragma::<bool>(&db, "foreign_keys"));
}

#[test]
fn a_database_from_a_newer_sap_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    LibraryDb::open(&path)
        .unwrap()
        .conn()
        .pragma_update(None, "user_version", 99)
        .unwrap();
    let error = LibraryDb::open(&path).unwrap_err();
    assert!(matches!(error, DbError::TooNew), "{error:?}");
    assert!(error.to_string().contains("newer version of sap"));
}

#[test]
fn a_file_that_isnt_a_database_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    fs::write(
        &path,
        "not a database, but long enough to have a header ".repeat(20),
    )
    .unwrap();
    assert!(matches!(
        LibraryDb::open(&path).unwrap_err(),
        DbError::Sqlite(_)
    ));
}

#[test]
fn an_uncreatable_directory_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("file");
    fs::write(&file, "").unwrap();
    let error = LibraryDb::open(&file.join("library.db")).unwrap_err();
    assert!(matches!(error, DbError::Directory { ref path, .. } if *path == file));
}

#[test]
fn foreign_keys_are_enforced() {
    let db = LibraryDb::open_in_memory().unwrap();
    parents(&db);
    assert!(insert_track(&db, 2, "/elsewhere/a.flac").is_err());
    insert_track(&db, 1, "/music/a.flac").unwrap();
    assert!(
        db.conn()
            .execute("DELETE FROM albums WHERE id = 1", [])
            .is_err(),
        "an album with tracks can't go"
    );
}

#[test]
fn removing_a_source_removes_its_tracks_and_credits() {
    let db = LibraryDb::open_in_memory().unwrap();
    parents(&db);
    insert_track(&db, 1, "/music/a.flac").unwrap();
    db.conn()
        .execute(
            "INSERT INTO track_artists (track_id, artist_id, position) VALUES (1, 1, 0)",
            [],
        )
        .unwrap();
    db.conn()
        .execute("DELETE FROM sources WHERE id = 1", [])
        .unwrap();
    let count = |table: &str| -> i64 {
        db.conn()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap()
    };
    assert_eq!(count("tracks"), 0);
    assert_eq!(count("track_artists"), 0);
    assert_eq!(count("artists"), 1, "artists are cleaned up by the writer");
}

#[test]
fn constraints_reject_bad_rows() {
    let db = LibraryDb::open_in_memory().unwrap();
    parents(&db);
    insert_track(&db, 1, "/music/a.flac").unwrap();
    assert!(
        insert_track(&db, 1, "/music/a.flac").is_err(),
        "locators are unique"
    );
    let rejected = |sql: &str| db.conn().execute(sql, []).is_err();
    assert!(rejected("UPDATE sources SET status = 'gone'"));
    assert!(rejected("UPDATE tracks SET preferred = 2"));
    assert!(rejected("UPDATE albums SET art_source = 'web'"));
    assert!(
        rejected("UPDATE tracks SET year = 'nineteen'"),
        "tables are strict"
    );
    assert!(rejected(
        "INSERT INTO sources (kind, name, location, priority, added_at) \
         VALUES ('folder', 'Again', '/music', 2, 0)"
    ));
    assert!(rejected(
        "INSERT INTO artists (key, name) VALUES ('a', 'a')"
    ));
}

#[test]
fn opened_playlists_move_into_the_playlists_table() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    migrations().to_version(&mut conn, 1).unwrap();
    conn.execute(
        "INSERT INTO external_playlists (path, added_at) VALUES ('/home/u/party.m3u', 5)",
        [],
    )
    .unwrap();
    migrations().to_latest(&mut conn).unwrap();
    let row: (String, String, Option<String>, i64) = conn
        .query_row(
            "SELECT kind, path, name, added_at FROM playlists",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        row,
        ("m3u".to_owned(), "/home/u/party.m3u".to_owned(), None, 5)
    );
}

#[test]
fn file_playlists_become_m3u_playlists() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    migrations().to_version(&mut conn, 2).unwrap();
    conn.execute(
        "INSERT INTO playlists (kind, path, added_at) VALUES \
         ('file', '/home/u/party.m3u', 5), ('other', NULL, 6)",
        [],
    )
    .unwrap();
    migrations().to_latest(&mut conn).unwrap();
    let mut statement = conn
        .prepare("SELECT kind, path FROM playlists ORDER BY id")
        .unwrap();
    let rows: Vec<(String, Option<String>)> = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        rows,
        [
            ("m3u".to_owned(), Some("/home/u/party.m3u".to_owned())),
            ("other".to_owned(), None),
        ]
    );
}

#[test]
fn replaygain_peaks_are_added_and_every_track_is_read_again() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    migrations().to_version(&mut conn, 3).unwrap();
    conn.execute_batch(
        "INSERT INTO sources (id, kind, name, location, priority, added_at) \
         VALUES (1, 'folder', 'Music', '/music', 1, 0);
         INSERT INTO artists (id, key, name) VALUES (1, 'a', 'A');
         INSERT INTO albums (id, key, artist_id, title) VALUES (1, 'a b', 1, 'B');",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO tracks (source_id, album_id, locator, directory, mtime, size, quality, \
         codec, bitrate_mode, rg_track_gain) \
         VALUES (1, 1, '/music/a.flac', '/music', 1700000000000000000, 1234, 0, 'flac', \
         'unknown', -6.5)",
        [],
    )
    .unwrap();
    migrations().to_latest(&mut conn).unwrap();
    let row: (i64, i64, Option<f64>, Option<f64>, Option<f64>) = conn
        .query_row(
            "SELECT mtime, size, rg_track_gain, rg_track_peak, rg_album_peak FROM tracks",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .unwrap();
    // No file has that mtime, so its change token never matches and the next scan reads it.
    assert_eq!(row, (-1, 1234, Some(-6.5), None, None));
}

#[test]
fn genres_are_split_into_their_own_rows_and_read_again() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    migrations().to_version(&mut conn, 4).unwrap();
    conn.execute_batch(
        "INSERT INTO sources (id, kind, name, location, priority, added_at) \
         VALUES (1, 'folder', 'Music', '/music', 1, 0);
         INSERT INTO artists (id, key, name) VALUES (1, 'a', 'A');
         INSERT INTO albums (id, key, artist_id, title) VALUES (1, 'a b', 1, 'B');",
    )
    .unwrap();
    for (id, genre) in [
        (1, Some("Rock; Classic Rock")),
        (2, Some("Metal;Heavy Metal; ;")),
        (3, Some("Hip-Hop/Rap")),
        (4, None),
    ] {
        conn.execute(
            "INSERT INTO tracks (id, source_id, album_id, locator, directory, mtime, size, \
             quality, codec, bitrate_mode, genre) \
             VALUES (?1, 1, 1, ?2, '/music', 1700000000000000000, 1234, 0, 'flac', 'unknown', ?3)",
            rusqlite::params![id, format!("/music/{id}.flac"), genre],
        )
        .unwrap();
    }
    migrations().to_version(&mut conn, 5).unwrap();
    let genres: Vec<(i64, i64, String)> = conn
        .prepare("SELECT track_id, position, name FROM track_genres ORDER BY track_id, position")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let genre = |track: i64, position: i64, name: &str| (track, position, name.to_owned());
    assert_eq!(
        genres,
        [
            genre(1, 0, "Rock"),
            genre(1, 1, "Classic Rock"),
            genre(2, 0, "Metal"),
            genre(2, 1, "Heavy Metal"),
            genre(3, 0, "Hip-Hop/Rap"),
        ]
    );
    let tracks: Vec<(Option<String>, i64)> = conn
        .prepare("SELECT genre, mtime FROM tracks ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let read_again = |genre: &str| (Some(genre.to_owned()), -1);
    assert_eq!(
        tracks,
        [
            read_again("Rock; Classic Rock"),
            read_again("Metal; Heavy Metal"),
            read_again("Hip-Hop/Rap"),
            (None, 1_700_000_000_000_000_000),
        ],
        "the joined form the reader stores; a track with a genre read again"
    );
}

#[test]
fn editions_get_their_columns_and_every_track_is_read_again() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    migrations().to_version(&mut conn, 5).unwrap();
    conn.execute_batch(
        "INSERT INTO sources (id, kind, name, location, priority, added_at) \
         VALUES (1, 'folder', 'Music', '/music', 1, 0);
         INSERT INTO artists (id, key, name) VALUES (1, 'iron maiden', 'Iron Maiden');
         INSERT INTO albums (id, key, artist_id, title) \
         VALUES (1, 'k1', 1, 'Fear  of the Dark'), (2, 'k2', 1, 'Don’t Look to the Eyes');
         INSERT INTO tracks (id, source_id, album_id, locator, directory, mtime, size, \
           quality, codec, bitrate_mode) \
         VALUES (1, 1, 1, '/music/1.flac', '/music', 1700000000000000000, 1, 0, 'flac', \
           'unknown');",
    )
    .unwrap();
    migrations().to_latest(&mut conn).unwrap();
    let albums: Vec<(String, String, Option<String>)> = conn
        .prepare("SELECT key, title_key, edition FROM albums ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        albums,
        [
            ("k1".to_owned(), "fear of the dark".to_owned(), None),
            ("k2".to_owned(), "don't look to the eyes".to_owned(), None),
        ],
        "keys kept, titles normalized as album identity normalizes them"
    );
    let track: (i64, Option<String>) = conn
        .query_row("SELECT mtime, edition FROM tracks", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    assert_eq!(track, (-1, None), "read again for its edition");
    let index: String = conn
        .query_row(
            "SELECT name FROM sqlite_schema WHERE type = 'index' AND tbl_name = 'albums' \
             AND sql LIKE '%title_key%'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(index, "albums_artist_title");
}
