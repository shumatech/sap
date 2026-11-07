// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use super::*;

/// Rows of a query, as strings.
fn rows(library: &LibraryFixture, sql: &str) -> Vec<String> {
    let mut statement = library.db().conn().prepare(sql).unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn artists_and_albums_merge_across_sources_by_normalized_name() {
    let mut library = LibraryFixture::new();
    let music = library.source("Music", "/music");
    let nas = library.source("NAS", "/nas");
    library.add(
        music,
        track("/music/pf/wywh/1.flac")
            .artist("Pink Floyd")
            .album("Wish You Were Here")
            .title("Shine On")
            .year(1975),
    );
    library.add(
        nas,
        track("/nas/pf/wywh/1.mp3")
            .artist("pink  floyd")
            .album("wish you were here")
            .title("Shine On"),
    );
    library.add(
        nas,
        track("/nas/pf/animals/1.mp3")
            .artist("Pink Floyd")
            .album("Animals")
            .title("Pigs on the Wing"),
    );
    assert_eq!(library.count("sources"), 2);
    assert_eq!(library.count("tracks"), 3);
    assert_eq!(library.count("artists"), 1);
    assert_eq!(library.count("albums"), 2);
    assert_eq!(library.count("track_artists"), 3);
    assert_eq!(
        rows(&library, "SELECT name FROM artists"),
        ["Pink Floyd"],
        "the first spelling wins"
    );
    assert_eq!(
        rows(
            &library,
            "SELECT title || ' ' || coalesce(year, '-') FROM albums ORDER BY id"
        ),
        ["Wish You Were Here 1975", "Animals -"],
        "the first year found is kept"
    );
    assert_eq!(
        rows(&library, "SELECT location FROM sources ORDER BY priority"),
        ["/music", "/nas"]
    );
}

#[test]
fn tracks_store_their_tags_and_encoding() {
    let mut library = LibraryFixture::new();
    let music = library.source("Music", "/music");
    let id = library.add(
        music,
        track("/music/a/b/01.flac")
            .artist("A")
            .album("B")
            .title("T")
            .number(1)
            .disc(2)
            .seconds(300)
            .with(|track| track.audio.bitrate_kbps = Some(900)),
    );
    let row: (String, String, i64, i64, String, Option<i64>, String) = library
        .db()
        .conn()
        .query_row(
            "SELECT locator, directory, duration_ms, preferred, codec, bitrate_kbps, \
             identity_key FROM tracks WHERE id = ?1",
            [id.0],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(
        row,
        (
            "/music/a/b/01.flac".to_owned(),
            "/music/a/b".to_owned(),
            300_000,
            1,
            "flac".to_owned(),
            Some(900),
            "a\u{1F}b\u{1F}t".to_owned(),
        )
    );
    library.set_preferred(id, false);
    assert_eq!(
        rows(&library, "SELECT CAST(preferred AS TEXT) FROM tracks"),
        ["0"]
    );
}

#[test]
fn album_artists_follow_the_fallbacks() {
    let mut library = LibraryFixture::new();
    let music = library.source("Music", "/music");
    library.add(
        music,
        track("/music/now/1.flac")
            .artist("Daft Punk")
            .album("Now 100")
            .compilation(),
    );
    library.add(
        music,
        track("/music/ram/1.flac")
            .artist("Daft Punk feat. Pharrell Williams")
            .album_artist("Daft Punk")
            .album("Random Access Memories"),
    );
    library.add(music, track("/music/x/untagged.flac"));
    assert_eq!(
        rows(
            &library,
            "SELECT artists.name || ' / ' || albums.title FROM albums \
             JOIN artists ON artists.id = albums.artist_id ORDER BY albums.id"
        ),
        [
            "Various Artists / Now 100",
            "Daft Punk / Random Access Memories",
            " / x",
        ]
    );
}

#[test]
fn every_credited_artist_is_a_track_artist() {
    let mut library = LibraryFixture::new();
    let music = library.source("Music", "/music");
    library.add(
        music,
        track("/music/a.flac")
            .artists(&["Simon & Garfunkel", "Paul Simon"])
            .album("Live"),
    );
    library.add(
        music,
        track("/music/b.flac")
            .artist("The Who")
            .sort_names("Who, The", "Who, The")
            .album("Tommy"),
    );
    assert_eq!(
        rows(
            &library,
            "SELECT artists.name FROM track_artists \
             JOIN artists ON artists.id = artist_id ORDER BY track_id, position"
        ),
        ["Simon & Garfunkel", "Paul Simon", "The Who"]
    );
    assert_eq!(
        rows(
            &library,
            "SELECT name || ' = ' || coalesce(sort_name, '-') FROM artists ORDER BY id"
        ),
        [
            "Simon & Garfunkel; Paul Simon = -",
            "Simon & Garfunkel = -",
            "Paul Simon = -",
            "The Who = Who, The"
        ],
        "without an album artist, the album goes under the artist as shown"
    );
}
