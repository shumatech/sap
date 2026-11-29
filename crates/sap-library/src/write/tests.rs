// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::time::Duration;

use super::*;
use crate::album::{AlbumArtist, VARIOUS_ARTISTS};
use crate::fixture::track;

fn token(size: u64, seconds: u64) -> ChangeToken {
    ChangeToken {
        size,
        modified: SystemTime::UNIX_EPOCH + Duration::from_secs(seconds),
    }
}

/// `track` under `artist`, dated by its own year, as if alone in its directory.
fn album(track: &Track, artist: &str) -> TrackAlbum {
    TrackAlbum {
        artist: AlbumArtist {
            name: artist.to_owned(),
            sort_name: None,
        },
        year: track.year,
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
        .put_track(music, &one, token(1234, 7), &album(&one, VARIOUS_ARTISTS))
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
        .genres(&["Rock", "Blues"])
        .into();
    let first = write
        .put_track(music, &before, token(1, 1), &album(&before, "A"))
        .unwrap();
    let after: Track = track("/music/a/1.flac")
        .artist("C")
        .album("New")
        .title("After")
        .genre("Jazz")
        .into();
    let second = write
        .put_track(music, &after, token(2, 2), &album(&after, "C"))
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
    assert_eq!(
        rows(&db, "SELECT name FROM track_genres ORDER BY position"),
        ["Jazz"],
        "and the old genres"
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
        .put_track(music, &flac, token(1, 1), &album(&flac, "Pink Floyd"))
        .unwrap();
    write
        .put_track(
            nas,
            &mp3,
            token(1, 1),
            &TrackAlbum {
                artist: AlbumArtist {
                    name: "pink  floyd".to_owned(),
                    sort_name: Some("Pink Floyd".to_owned()),
                },
                year: None,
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
            write.put_track(music, &bad, token(1, 1), &album(&bad, "")),
            Err(DbError::NotUtf8(_))
        ));
    }
}

#[test]
fn the_upsert_names_every_column_once() {
    let sql = upsert_track_sql();
    assert!(sql.contains("?39)"), "{sql}");
    assert!(!sql.contains("?40"));
    assert!(
        !sql.contains("locator = excluded"),
        "the conflict key isn't updated"
    );
    assert!(sql.contains("album_id = excluded.album_id"));
}

/// Adds sources named after their locations, in order.
fn sources(db: &mut LibraryDb, locations: &[&str]) -> Vec<SourceId> {
    let write = db.write().unwrap();
    let ids = locations
        .iter()
        .map(|location| {
            write
                .add_source("folder", location, location, SystemTime::UNIX_EPOCH)
                .unwrap()
        })
        .collect();
    write.commit().unwrap();
    ids
}

#[test]
fn removing_a_source_removes_its_tracks_and_orphans() {
    let mut db = LibraryDb::open_in_memory().unwrap();
    let ids = sources(&mut db, &["/a", "/b", "/c"]);
    let write = db.write().unwrap();
    let shared: Track = track("/a/x/1.flac").artist("Shared").album("X").into();
    let only_b: Track = track("/b/y/1.flac")
        .artists(&["Only B", "Guest"])
        .album("Y")
        .genres(&["Rock", "Blues"])
        .into();
    let shared_b: Track = track("/b/x/1.flac").artist("Shared").album("X").into();
    write
        .put_track(ids[0], &shared, token(1, 1), &album(&shared, "Shared"))
        .unwrap();
    write
        .put_track(ids[1], &only_b, token(1, 1), &album(&only_b, "Only B"))
        .unwrap();
    write
        .put_track(ids[1], &shared_b, token(1, 1), &album(&shared_b, "Shared"))
        .unwrap();
    write.remove_source(ids[1]).unwrap();
    write.commit().unwrap();
    assert_eq!(rows(&db, "SELECT locator FROM tracks"), ["/a/x/1.flac"]);
    assert_eq!(rows(&db, "SELECT title FROM albums"), ["X"]);
    assert_eq!(rows(&db, "SELECT name FROM artists"), ["Shared"]);
    assert_eq!(
        rows(&db, "SELECT CAST(count(*) AS TEXT) FROM track_artists"),
        ["1"],
        "the removed tracks' credits went with them"
    );
    assert_eq!(
        rows(&db, "SELECT CAST(count(*) AS TEXT) FROM track_genres"),
        ["0"],
        "and their genres"
    );
    assert_eq!(
        rows(
            &db,
            "SELECT location || ' ' || priority FROM sources ORDER BY priority"
        ),
        ["/a 1", "/c 2"]
    );
}

#[test]
fn merging_moves_tracks_and_takes_the_best_priority() {
    let mut db = LibraryDb::open_in_memory().unwrap();
    let ids = sources(
        &mut db,
        &["/media/music", "/other", "/media/downloads", "/media"],
    );
    let write = db.write().unwrap();
    let music: Track = track("/media/music/a/1.flac").artist("A").album("A").into();
    let download: Track = track("/media/downloads/b/1.flac")
        .artist("B")
        .album("B")
        .into();
    let kept = write
        .put_track(ids[0], &music, token(1, 1), &album(&music, "A"))
        .unwrap();
    write
        .put_track(ids[2], &download, token(1, 1), &album(&download, "B"))
        .unwrap();
    write.merge_sources(ids[3], &[ids[0], ids[2]]).unwrap();
    write.commit().unwrap();
    assert_eq!(
        rows(
            &db,
            "SELECT location || ' ' || priority FROM sources ORDER BY priority"
        ),
        ["/media 1", "/other 2"]
    );
    assert_eq!(
        rows(
            &db,
            &format!(
                "SELECT CAST(count(*) AS TEXT) FROM tracks WHERE source_id = {}",
                ids[3].0
            )
        ),
        ["2"]
    );
    assert_eq!(
        rows(
            &db,
            &format!("SELECT CAST(id AS TEXT) FROM tracks WHERE id = {}", kept.0)
        ),
        [kept.0.to_string()],
        "rows are moved, not re-added"
    );
}

#[test]
fn sources_are_renamed_and_an_empty_name_is_the_location() {
    let mut db = LibraryDb::open_in_memory().unwrap();
    let ids = sources(&mut db, &["/a"]);
    let write = db.write().unwrap();
    write.rename_source(ids[0], "  Music  ").unwrap();
    write.commit().unwrap();
    assert_eq!(rows(&db, "SELECT name FROM sources"), ["Music"]);
    let write = db.write().unwrap();
    write.rename_source(ids[0], " ").unwrap();
    write.commit().unwrap();
    assert_eq!(rows(&db, "SELECT name FROM sources"), ["/a"]);
}

#[test]
fn reordering_sources_reranks_their_copies() {
    let mut db = LibraryDb::open_in_memory().unwrap();
    let ids = sources(&mut db, &["/a", "/b", "/c", "/d"]);
    let write = db.write().unwrap();
    // Equal copies: priority decides.
    for (index, root) in [(0, "/a"), (2, "/c")] {
        let copy: Track = track(&format!("{root}/x/1.flac"))
            .artist("X")
            .album("X")
            .title("T")
            .into();
        write
            .put_track(ids[index], &copy, token(1, 1), &album(&copy, "X"))
            .unwrap();
    }
    write.commit().unwrap();
    let preferred = "SELECT locator FROM tracks WHERE preferred = 1";
    assert_eq!(rows(&db, preferred), ["/a/x/1.flac"]);

    let write = db.write().unwrap();
    write.reorder_sources(&[ids[2], ids[1]]).unwrap();
    write.commit().unwrap();
    assert_eq!(
        rows(
            &db,
            "SELECT location || ' ' || priority FROM sources ORDER BY priority"
        ),
        ["/c 1", "/b 2", "/a 3", "/d 4"],
        "the rest follow in their order"
    );
    assert_eq!(rows(&db, preferred), ["/c/x/1.flac"]);
}

/// A track to write: path, album artist, album, year and release group.
type Written<'a> = (&'a str, &'a str, &'a str, Option<i32>, Option<&'a str>);

/// Writes each track to source 1, then lists the albums as `title year (tracks)`, sorted.
fn albums_after(tracks: &[Written<'_>]) -> Vec<String> {
    let mut db = LibraryDb::open_in_memory().unwrap();
    let source = sources(&mut db, &["/m"])[0];
    let write = db.write().unwrap();
    for (path, album_artist, title, year, group) in tracks {
        let mut written: Track = track(path)
            .artist(album_artist)
            .album(title)
            .title(path)
            .into();
        written.year = *year;
        written.musicbrainz.release_group = group.map(str::to_owned);
        write
            .put_track(
                source,
                &written,
                token(1, 1),
                &album(&written, album_artist),
            )
            .unwrap();
    }
    write.commit().unwrap();
    let mut albums = rows(
        &db,
        "SELECT albums.title || ' ' || coalesce(albums.year, '-') || ' (' || count(tracks.id) || ')' \
         FROM albums JOIN tracks ON tracks.album_id = albums.id GROUP BY albums.id",
    );
    albums.sort();
    albums
}

#[test]
fn albums_by_different_artists_stay_apart() {
    assert_eq!(
        albums_after(&[
            ("/m/a/1.flac", "Queen", "Greatest Hits", Some(1981), None),
            ("/m/b/1.flac", "ABBA", "Greatest Hits", Some(1975), None),
            ("/m/c/1.flac", "Queen", "Greatest Hits", Some(1981), None),
        ]),
        ["Greatest Hits 1975 (1)", "Greatest Hits 1981 (2)"]
    );
}

#[test]
fn albums_of_different_years_stay_apart() {
    assert_eq!(
        albums_after(&[
            (
                "/m/1/1.flac",
                "Peter Gabriel",
                "Peter Gabriel",
                Some(1977),
                None
            ),
            (
                "/m/2/1.flac",
                "Peter Gabriel",
                "Peter Gabriel",
                Some(1978),
                None
            ),
            (
                "/m/3/1.flac",
                "Peter Gabriel",
                "Peter Gabriel",
                Some(1980),
                None
            ),
            (
                "/m/4/1.flac",
                "Peter Gabriel",
                "Peter Gabriel",
                Some(1982),
                None
            ),
            (
                "/m/3/2.mp3",
                "peter gabriel",
                "PETER GABRIEL",
                Some(1980),
                None
            ),
        ]),
        [
            "Peter Gabriel 1977 (1)",
            "Peter Gabriel 1978 (1)",
            "Peter Gabriel 1980 (2)",
            "Peter Gabriel 1982 (1)"
        ]
    );
}

#[test]
fn copies_without_a_year_join_their_album() {
    assert_eq!(
        albums_after(&[
            ("/m/flac/1.flac", "Pink Floyd", "Animals", Some(1977), None),
            ("/m/mp3/1.mp3", "Pink Floyd", "Animals", None, None),
        ]),
        ["Animals 1977 (2)"]
    );
    assert_eq!(
        albums_after(&[
            ("/m/mp3/1.mp3", "Pink Floyd", "Animals", None, None),
            ("/m/flac/1.flac", "Pink Floyd", "Animals", Some(1977), None),
        ]),
        ["Animals 1977 (2)"],
        "the album takes the year"
    );
    assert_eq!(
        albums_after(&[
            (
                "/m/1/1.flac",
                "Peter Gabriel",
                "Peter Gabriel",
                Some(1978),
                None
            ),
            (
                "/m/2/1.flac",
                "Peter Gabriel",
                "Peter Gabriel",
                Some(1977),
                None
            ),
            ("/m/x/1.mp3", "Peter Gabriel", "Peter Gabriel", None, None),
        ]),
        ["Peter Gabriel 1977 (1)", "Peter Gabriel 1978 (2)"],
        "with several to choose from, the first added"
    );
}

#[test]
fn release_groups_merge_and_separate() {
    assert_eq!(
        albums_after(&[
            (
                "/m/a/1.flac",
                "The Beatles",
                "Abbey Road",
                Some(1969),
                Some("rg-1")
            ),
            (
                "/m/b/1.flac",
                "The Beatles",
                "Abbey Road (Remastered 2009)",
                Some(1969),
                Some("rg-1")
            ),
        ]),
        ["Abbey Road 1969 (2)"],
        "one release group is one album, whatever the titles"
    );
    assert_eq!(
        albums_after(&[
            ("/m/a/1.flac", "X", "Same", Some(2000), Some("rg-1")),
            ("/m/b/1.flac", "X", "Same", Some(2000), Some("rg-2")),
            ("/m/c/1.flac", "X", "Same", Some(2000), None),
        ]),
        ["Same 2000 (1)", "Same 2000 (2)"],
        "different release groups stay apart; a copy without one joins the first"
    );
    assert_eq!(
        albums_after(&[
            (
                "/m/a/1.flac",
                "The Beatles",
                "Abbey Road",
                Some(1969),
                Some("rg-1")
            ),
            (
                "/m/b/1.flac",
                "Beatles",
                "Abbey Road",
                Some(1969),
                Some("rg-1")
            ),
        ]),
        ["Abbey Road 1969 (1)", "Abbey Road 1969 (1)"],
        "a release group under two album artists is two albums, one for each"
    );
}

#[test]
fn a_retagged_album_artist_moves_its_album() {
    let mut db = LibraryDb::open_in_memory().unwrap();
    let write = db.write().unwrap();
    let music = write
        .add_source("folder", "Music", "/music", SystemTime::UNIX_EPOCH)
        .unwrap();
    let tagged = |artist: &str| -> Track {
        let mut tagged: Track = track("/music/rhcp/1.m4a")
            .artist(artist)
            .album("Freaky Styley")
            .year(1985)
            .into();
        tagged.musicbrainz.release_group = Some("rg-1".to_owned());
        tagged
    };
    let before = tagged("The Red Hot Chili Peppers");
    write
        .put_track(
            music,
            &before,
            token(1, 1),
            &album(&before, "The Red Hot Chili Peppers"),
        )
        .unwrap();
    let after = tagged("Red Hot Chili Peppers");
    write
        .put_track(
            music,
            &after,
            token(2, 2),
            &album(&after, "Red Hot Chili Peppers"),
        )
        .unwrap();
    write.remove_orphans().unwrap();
    write.commit().unwrap();
    assert_eq!(
        rows(
            &db,
            "SELECT artists.name || ': ' || albums.title || ' ' || albums.mb_release_group_id \
             FROM albums JOIN artists ON artists.id = albums.artist_id"
        ),
        ["Red Hot Chili Peppers: Freaky Styley rg-1"],
        "the old album and its artist went with the old tag"
    );
    assert_eq!(
        rows(&db, "SELECT name FROM artists"),
        ["Red Hot Chili Peppers"]
    );
}

#[test]
fn filters_are_remembered_newest_first_up_to_the_limit() {
    let mut db = LibraryDb::open_in_memory().unwrap();
    let at = |seconds| SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
    let write = db.write().unwrap();
    write.remember_filter("rush", at(1)).unwrap();
    write.remember_filter("floyd", at(2)).unwrap();
    write.remember_filter("rush", at(3)).unwrap();
    write.commit().unwrap();
    let history = "SELECT query FROM filter_history ORDER BY used_at DESC";
    assert_eq!(
        rows(&db, history),
        ["rush", "floyd"],
        "used again: to the front"
    );

    let write = db.write().unwrap();
    for n in 0..FILTER_HISTORY_LIMIT {
        write
            .remember_filter(&format!("year={n}"), at(10 + n.unsigned_abs()))
            .unwrap();
    }
    write.commit().unwrap();
    let kept = rows(&db, history);
    assert_eq!(kept.len(), 100);
    assert_eq!(kept[0], "year=99");
    assert_eq!(kept[99], "year=0", "the oldest went");
}

/// Puts `path` as album `title` (none: untagged) by album artist `A` in 2000, with release
/// group `group` and sort title `sort`.
fn put_titled(
    write: &WriteConn<'_>,
    source: SourceId,
    path: &str,
    title: Option<&str>,
    group: Option<&str>,
    sort: Option<&str>,
) {
    let mut builder = track(path).artist("A").year(2000);
    if let Some(title) = title {
        builder = builder.album(title);
    }
    let mut written: Track = builder.into();
    written.musicbrainz.release_group = group.map(str::to_owned);
    written.sort_album = sort.map(str::to_owned);
    write
        .put_track(source, &written, token(1, 1), &album(&written, "A"))
        .unwrap();
}

/// Each album as `id title (sort title) key`, the key's separators shown as `|`.
fn titled(db: &LibraryDb) -> Vec<String> {
    rows(
        db,
        "SELECT id || ' ' || title || ' (' || coalesce(sort_title, '-') || ') ' || \
         replace(key, char(31), '|') FROM albums ORDER BY id",
    )
}

#[test]
fn an_album_retitled_on_every_track_takes_the_new_title() {
    let mut db = LibraryDb::open_in_memory().unwrap();
    let source = sources(&mut db, &["/m"])[0];
    let write = db.write().unwrap();
    for path in ["/m/a/1.flac", "/m/a/2.flac"] {
        put_titled(&write, source, path, Some("Abbey Road"), Some("rg-1"), None);
    }
    write.retitle_albums().unwrap();
    write.commit().unwrap();
    let before = titled(&db);
    assert_eq!(before, ["1 Abbey Road (-) a|abbey road|2000|rg-1"]);

    let write = db.write().unwrap();
    put_titled(
        &write,
        source,
        "/m/a/1.flac",
        Some("Abbey Road (2019 Mix)"),
        Some("rg-1"),
        None,
    );
    write.retitle_albums().unwrap();
    write.commit().unwrap();
    assert_eq!(titled(&db), before, "a track still carries the old title");

    let write = db.write().unwrap();
    put_titled(
        &write,
        source,
        "/m/a/2.flac",
        Some("Abbey Road (2019 Mix)"),
        Some("rg-1"),
        Some("Abbey Road 2019"),
    );
    write.retitle_albums().unwrap();
    write.commit().unwrap();
    let key = normalize("Abbey Road (2019 Mix)");
    assert_eq!(
        titled(&db),
        [format!(
            "1 Abbey Road (2019 Mix) (Abbey Road 2019) a|{key}|2000|rg-1"
        )],
        "the same album, retitled, with the new title's sort title and key"
    );
}

#[test]
fn a_title_fixed_in_case_alone_is_taken_too() {
    let mut db = LibraryDb::open_in_memory().unwrap();
    let source = sources(&mut db, &["/m"])[0];
    let write = db.write().unwrap();
    put_titled(
        &write,
        source,
        "/m/a/1.flac",
        Some("freaky styley"),
        None,
        None,
    );
    put_titled(
        &write,
        source,
        "/m/a/1.flac",
        Some("Freaky Styley"),
        None,
        None,
    );
    write.retitle_albums().unwrap();
    write.commit().unwrap();
    assert_eq!(titled(&db), ["1 Freaky Styley (-) a|freaky styley|2000|"]);
}

#[test]
fn copies_under_two_titles_keep_the_first_while_it_has_tracks() {
    let mut db = LibraryDb::open_in_memory().unwrap();
    let [first, second] = sources(&mut db, &["/m", "/n"])[..] else {
        unreachable!()
    };
    let write = db.write().unwrap();
    put_titled(
        &write,
        first,
        "/m/a/1.flac",
        Some("Abbey Road"),
        Some("rg-1"),
        None,
    );
    put_titled(
        &write,
        second,
        "/n/a/1.flac",
        Some("Abbey Road (Remastered 2009)"),
        Some("rg-1"),
        None,
    );
    write.retitle_albums().unwrap();
    write.commit().unwrap();
    assert_eq!(titled(&db), ["1 Abbey Road (-) a|abbey road|2000|rg-1"]);

    let write = db.write().unwrap();
    write.remove_source(first).unwrap();
    write.commit().unwrap();
    let key = normalize("Abbey Road (Remastered 2009)");
    assert_eq!(
        titled(&db),
        [format!(
            "1 Abbey Road (Remastered 2009) (-) a|{key}|2000|rg-1"
        )],
        "removing the source of the first copy leaves the other's title"
    );
}

#[test]
fn an_untagged_albums_directory_name_is_its_title() {
    let mut db = LibraryDb::open_in_memory().unwrap();
    let source = sources(&mut db, &["/m"])[0];
    let write = db.write().unwrap();
    put_titled(&write, source, "/m/Loose/1.flac", None, None, None);
    write.retitle_albums().unwrap();
    write.commit().unwrap();
    assert_eq!(titled(&db), ["1 Loose (-) a|loose|2000|"]);
}

#[test]
fn a_retitled_album_keeps_its_key_when_another_album_has_the_new_one() {
    let mut db = LibraryDb::open_in_memory().unwrap();
    let source = sources(&mut db, &["/m"])[0];
    let write = db.write().unwrap();
    put_titled(
        &write,
        source,
        "/m/a/1.flac",
        Some("Old"),
        Some("rg-1"),
        None,
    );
    write
        .tx
        .execute(
            "INSERT INTO albums (key, artist_id, title, title_key) \
             SELECT ?1, artist_id, 'Other', 'other' FROM albums",
            [format!("a{SEPARATOR}new{SEPARATOR}2000{SEPARATOR}rg-1")],
        )
        .unwrap();
    put_titled(
        &write,
        source,
        "/m/a/1.flac",
        Some("New"),
        Some("rg-1"),
        None,
    );
    write.retitle_albums().unwrap();
    write.commit().unwrap();
    assert_eq!(
        titled(&db),
        ["1 New (-) a|old|2000|rg-1", "2 Other (-) a|new|2000|rg-1"]
    );
}

#[test]
fn the_most_common_title_wins_and_the_first_on_a_tie() {
    let tracks = |titles: &[(&str, Option<&str>)]| -> Vec<(String, Option<String>)> {
        titles
            .iter()
            .map(|(title, sort)| ((*title).to_owned(), sort.map(str::to_owned)))
            .collect()
    };
    let titled =
        |title: &str, sort: Option<&str>| Some((title.to_owned(), sort.map(str::to_owned)));
    assert_eq!(most_common_title("Old", Vec::new()), None, "no tracks");
    assert_eq!(
        most_common_title("Old", tracks(&[("New", None), ("Old", None)])),
        None,
        "a track carries it still"
    );
    assert_eq!(
        most_common_title(
            "Old",
            tracks(&[("B", None), ("C", None), ("C", Some("C sort"))])
        ),
        titled("C", Some("C sort"))
    );
    assert_eq!(
        most_common_title("Old", tracks(&[("B", None), ("C", Some("C sort"))])),
        titled("B", None),
        "a tie goes to the first added"
    );
}

/// A track of Iron Maiden's *Fear of the Dark* to write: path, edition, release group and title.
type Edition<'a> = (&'a str, Option<&'a str>, Option<&'a str>, &'a str);

/// Puts each track, of recording `r1` when titled *Wasting Love*, in source 1.
fn put_editions(write: &WriteConn<'_>, source: SourceId, tracks: &[Edition<'_>]) {
    for &(path, edition, group, title) in tracks {
        let mut written: Track = track(path)
            .artist("Iron Maiden")
            .album("Fear of the Dark")
            .title(title)
            .year(1992)
            .into();
        written.edition = edition.map(str::to_owned);
        written.musicbrainz.release_group = group.map(str::to_owned);
        if title == "Wasting Love" {
            written.musicbrainz.recording = Some("r1".to_owned());
        }
        write
            .put_track(
                source,
                &written,
                token(1, 1),
                &album(&written, "Iron Maiden"),
            )
            .unwrap();
    }
}

/// Each album as `title [edition] title_key (tracks)`, sorted.
fn editions(db: &LibraryDb) -> Vec<String> {
    let mut albums = rows(
        db,
        "SELECT al.title || ' [' || coalesce(al.edition, '-') || '] ' || al.title_key || \
           ' (' || count(t.id) || ')' \
         FROM albums al JOIN tracks t ON t.album_id = al.id GROUP BY al.id",
    );
    albums.sort();
    albums
}

#[test]
fn each_edition_is_an_album_of_its_own() {
    for group in [Some("rg-1"), None] {
        let mut db = LibraryDb::open_in_memory().unwrap();
        let source = sources(&mut db, &["/m"])[0];
        let write = db.write().unwrap();
        put_editions(
            &write,
            source,
            &[
                ("/m/orig/1.flac", None, group, "Wasting Love"),
                (
                    "/m/2015/1.flac",
                    Some("2015 Remaster"),
                    group,
                    "Wasting Love",
                ),
                (
                    "/m/2015/2.flac",
                    Some("2015 Remaster"),
                    group,
                    "Fear of the Dark",
                ),
                (
                    "/m/2015 mp3/1.mp3",
                    Some("2015  remaster"),
                    group,
                    "Fear of the Dark",
                ),
            ],
        );
        write.commit().unwrap();
        assert_eq!(
            editions(&db),
            [
                "Fear of the Dark [-] fear of the dark (1)",
                "Fear of the Dark [2015 Remaster] fear of the dark (3)",
            ],
            "{group:?}: the original apart, the remaster's copies together"
        );
        assert_eq!(
            rows(
                &db,
                "SELECT locator FROM tracks WHERE preferred = 1 ORDER BY locator"
            ),
            ["/m/2015/1.flac", "/m/2015/2.flac", "/m/orig/1.flac"],
            "{group:?}: one recording, but both editions show it; the MP3 is a copy"
        );
    }
}

#[test]
fn an_album_with_an_edition_has_it_at_the_end_of_its_key() {
    let mut db = LibraryDb::open_in_memory().unwrap();
    let source = sources(&mut db, &["/m"])[0];
    let write = db.write().unwrap();
    put_editions(
        &write,
        source,
        &[
            ("/m/orig/1.flac", None, Some("rg-1"), "Wasting Love"),
            (
                "/m/2015/1.flac",
                Some("2015 Remaster"),
                Some("rg-1"),
                "Wasting Love",
            ),
        ],
    );
    write.commit().unwrap();
    assert_eq!(
        rows(
            &db,
            "SELECT replace(key, char(31), '|') FROM albums ORDER BY id"
        ),
        [
            "iron maiden|fear of the dark|1992|rg-1",
            "iron maiden|fear of the dark|1992|rg-1|2015 remaster",
        ],
        "without an edition, the key it always had"
    );
}

#[test]
fn a_retagged_edition_moves_its_track() {
    let mut db = LibraryDb::open_in_memory().unwrap();
    let source = sources(&mut db, &["/m"])[0];
    let write = db.write().unwrap();
    put_editions(
        &write,
        source,
        &[
            ("/m/fotd/1.flac", None, Some("rg-1"), "Wasting Love"),
            ("/m/fotd/2.flac", None, Some("rg-1"), "Fear of the Dark"),
        ],
    );
    write.commit().unwrap();
    let write = db.write().unwrap();
    put_editions(
        &write,
        source,
        &[
            (
                "/m/fotd/1.flac",
                Some("Expanded Edition"),
                Some("rg-1"),
                "Wasting Love",
            ),
            (
                "/m/fotd/2.flac",
                Some("Expanded Edition"),
                Some("rg-1"),
                "Fear of the Dark",
            ),
        ],
    );
    write.remove_orphans().unwrap();
    write.commit().unwrap();
    assert_eq!(
        editions(&db),
        ["Fear of the Dark [Expanded Edition] fear of the dark (2)"],
        "the album without an edition went"
    );
}

#[test]
fn an_edition_respelled_on_every_track_takes_the_new_spelling() {
    let mut db = LibraryDb::open_in_memory().unwrap();
    let source = sources(&mut db, &["/m"])[0];
    let write = db.write().unwrap();
    let fotd = |edition| {
        [
            ("/m/fotd/1.flac", Some(edition), None, "Wasting Love"),
            ("/m/fotd/2.flac", Some(edition), None, "Fear of the Dark"),
            ("/m/fotd/3.flac", Some(edition), None, "Childhood's End"),
        ]
    };
    put_editions(&write, source, &fotd("2015 remaster"));
    write.commit().unwrap();
    let key = rows(&db, "SELECT key FROM albums");

    let write = db.write().unwrap();
    put_editions(&write, source, &fotd("2015 Remaster")[..2]);
    write.retitle_albums().unwrap();
    write.commit().unwrap();
    assert_eq!(
        editions(&db),
        ["Fear of the Dark [2015 remaster] fear of the dark (3)"],
        "a track still carries the old spelling"
    );

    let write = db.write().unwrap();
    put_editions(&write, source, &fotd("2015 Remaster")[2..]);
    write.retitle_albums().unwrap();
    write.commit().unwrap();
    assert_eq!(
        editions(&db),
        ["Fear of the Dark [2015 Remaster] fear of the dark (3)"]
    );
    assert_eq!(rows(&db, "SELECT key FROM albums"), key, "the key stays");
}

#[test]
fn a_retitled_album_takes_its_title_key_too() {
    let mut db = LibraryDb::open_in_memory().unwrap();
    let source = sources(&mut db, &["/m"])[0];
    let write = db.write().unwrap();
    put_titled(
        &write,
        source,
        "/m/a/1.flac",
        Some("Abbey Road"),
        Some("rg-1"),
        None,
    );
    write.commit().unwrap();
    let write = db.write().unwrap();
    put_titled(
        &write,
        source,
        "/m/a/1.flac",
        Some("Abbey  ROAD!"),
        Some("rg-1"),
        None,
    );
    write.retitle_albums().unwrap();
    write.commit().unwrap();
    assert_eq!(
        rows(&db, "SELECT title || ' ' || title_key FROM albums"),
        ["Abbey  ROAD! abbey road!"]
    );
}
