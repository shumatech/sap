// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Writing tags through the service (DESIGN.md §4.11).

use std::os::unix::fs::PermissionsExt as _;

use rusqlite::{Connection, OptionalExtension as _};
use sap_core::dedup::normalize;
use sap_core::model::{ArtistId, TagEdit, TagField, TrackId};

use super::*;
use crate::art::{ArtResolver, ArtSettings};
use crate::tags::{TagReader, TagWriter};
use sap_core::model::{AlbumId, ArtKey, Locator};
use sap_core::ports::ArtProvider as _;

impl Harness {
    /// Copies `fixture` to `relative` and writes `edits` to it, as another tagger would have.
    fn tagged(&self, fixture: &str, relative: &str, edits: &[TagEdit]) {
        self.copy(fixture, relative);
        TagWriter::new().write(&self.path(relative), edits).unwrap();
    }

    /// Adds the music folder as a source and waits for its scan.
    fn scanned(&self) {
        self.add("", false);
        self.until_scanned();
    }

    fn db(&self) -> Connection {
        Connection::open(&self.db).unwrap()
    }

    /// The track whose file is at `relative`.
    fn track(&self, relative: &str) -> TrackId {
        let locator = self.path(relative).display().to_string();
        TrackId(
            self.db()
                .query_row(
                    "SELECT id FROM tracks WHERE locator = ?1",
                    [locator],
                    |row| row.get(0),
                )
                .unwrap(),
        )
    }

    /// The artist named `name`, as the library groups names.
    fn artist(&self, name: &str) -> Option<ArtistId> {
        self.db()
            .query_row(
                "SELECT id FROM artists WHERE key = ?1",
                [normalize(name)],
                |row| row.get(0).map(ArtistId),
            )
            .optional()
            .unwrap()
    }

    /// Each track as `title / album / album's artist`, by title.
    fn rows(&self) -> Vec<String> {
        let db = self.db();
        let mut statement = db
            .prepare(
                "SELECT t.title, al.title, ar.name FROM tracks t \
                 JOIN albums al ON al.id = t.album_id JOIN artists ar ON ar.id = al.artist_id \
                 ORDER BY t.title",
            )
            .unwrap();
        statement
            .query_map([], |row| {
                Ok(format!(
                    "{} / {} / {}",
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?
                ))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn count(&self, table: &str) -> i64 {
        self.db()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap()
    }

    /// Sends `edits` and returns the events up to the tag write's end and its `changed`.
    fn write(&self, edits: Vec<TrackEdits>) -> Vec<String> {
        self.send(LibraryCommand::WriteTags(edits));
        let written = std::cell::Cell::new(false);
        self.until(|event| {
            let done = written.get() && event == "changed" || event.starts_with("wrote 0");
            written.set(written.get() || event.starts_with("wrote"));
            done
        })
    }

    /// Sends a reread of the files at `relative` and returns the events up to its end and its
    /// `changed`.
    fn reread(&self, relative: &[&str]) -> Vec<String> {
        let locators = relative
            .iter()
            .map(|relative| Locator::File(self.path(relative)))
            .collect();
        self.send(LibraryCommand::Reread(locators));
        let read = std::cell::Cell::new(false);
        self.until(|event| {
            let done = read.get() && event == "changed" || event.starts_with("reread 0");
            read.set(read.get() || event.starts_with("reread"));
            done
        })
    }

    /// The file at `relative`, read.
    fn file(&self, relative: &str) -> Track {
        TagReader::new().read(&self.path(relative)).unwrap()
    }
}

fn set(field: TagField, value: &str) -> TagEdit {
    TagEdit::set(field, [value])
}

/// Two tracks of one album.
fn album(harness: &Harness) {
    for (number, title) in [("1", "One"), ("2", "Two")] {
        harness.tagged(
            "audio/same-song.flac",
            &format!("Band/Album/{number}.flac"),
            &[
                set(TagField::Title, title),
                set(TagField::TrackNumber, number),
                set(TagField::Album, "Album"),
                set(TagField::Artist, "Band"),
                set(TagField::AlbumArtist, "Band"),
            ],
        );
    }
}

#[test]
fn an_edit_reaches_the_file_and_the_row() {
    let harness = Harness::new();
    album(&harness);
    harness.scanned();
    let (albums, artists) = (harness.count("albums"), harness.count("artists"));
    let one = harness.track("Band/Album/1.flac");
    let events = harness.write(vec![TrackEdits::Track {
        track: one,
        edits: vec![set(TagField::Title, "Uno")],
    }]);
    assert_eq!(events, ["wrote 1 failed []", "changed"]);
    assert_eq!(
        harness.file("Band/Album/1.flac").title.as_deref(),
        Some("Uno")
    );
    assert_eq!(harness.rows(), ["Two / Album / Band", "Uno / Album / Band"]);
    assert_eq!(
        harness.track("Band/Album/1.flac"),
        one,
        "the row is the same row"
    );
    assert_eq!(
        (harness.count("albums"), harness.count("artists")),
        (albums, artists)
    );

    // The library has the file's new size and time: a rescan doesn't read it again.
    harness.send(LibraryCommand::Rescan {
        source: None,
        mode: ScanMode::Incremental,
    });
    let events = harness.until_scanned();
    assert!(
        events.contains(&"finished 1 +0 ~0 -0 =2".to_owned()),
        "{events:?}"
    );
}

#[test]
fn an_album_retitled_on_every_track_is_a_new_album() {
    let harness = Harness::new();
    album(&harness);
    harness.scanned();
    let edits = ["Band/Album/1.flac", "Band/Album/2.flac"]
        .map(|file| TrackEdits::Track {
            track: harness.track(file),
            edits: vec![set(TagField::Album, "Renamed")],
        })
        .to_vec();
    harness.write(edits);
    assert_eq!(
        harness.rows(),
        ["One / Renamed / Band", "Two / Renamed / Band"]
    );
    assert_eq!(harness.count("albums"), 1, "the old album is gone");
}

/// Gives the file at `relative` a MusicBrainz release group, as a tagger would.
fn grouped(harness: &Harness, relative: &str, group: &str) {
    use lofty::config::WriteOptions;
    use lofty::file::{AudioFile as _, TaggedFileExt as _};
    use lofty::tag::ItemKey;

    let path = harness.path(relative);
    let mut file = lofty::read_from_path(&path).unwrap();
    let tag = file.primary_tag_mut().unwrap();
    tag.insert_text(ItemKey::MusicBrainzReleaseGroupId, group.to_owned());
    file.save_to_path(&path, WriteOptions::default()).unwrap();
}

#[test]
fn an_album_artist_edited_on_a_release_group_moves_the_album() {
    let harness = Harness::new();
    album(&harness);
    for file in ["Band/Album/1.flac", "Band/Album/2.flac"] {
        grouped(&harness, file, "rg-1");
    }
    harness.scanned();
    let edits = ["Band/Album/1.flac", "Band/Album/2.flac"]
        .map(|file| TrackEdits::Track {
            track: harness.track(file),
            edits: vec![set(TagField::AlbumArtist, "The Band")],
        })
        .to_vec();
    harness.write(edits);
    assert_eq!(
        harness.rows(),
        ["One / Album / The Band", "Two / Album / The Band"]
    );
    assert_eq!(harness.count("albums"), 1, "the old album is gone");
    assert!(
        harness.artist("The Band").is_some(),
        "and the album artist is the new one, while Band stays as the tracks' own artist"
    );
}

#[test]
fn an_album_retitled_on_a_release_group_takes_the_new_title() {
    let harness = Harness::new();
    album(&harness);
    for file in ["Band/Album/1.flac", "Band/Album/2.flac"] {
        grouped(&harness, file, "rg-1");
    }
    harness.scanned();
    let album_id = |harness: &Harness| -> i64 {
        harness
            .db()
            .query_row("SELECT id FROM albums", [], |row| row.get(0))
            .unwrap()
    };
    let before = album_id(&harness);

    // Edited in sap.
    let edits = ["Band/Album/1.flac", "Band/Album/2.flac"]
        .map(|file| TrackEdits::Track {
            track: harness.track(file),
            edits: vec![set(TagField::Album, "Renamed")],
        })
        .to_vec();
    harness.write(edits);
    assert_eq!(
        harness.rows(),
        ["One / Renamed / Band", "Two / Renamed / Band"]
    );
    assert_eq!(album_id(&harness), before, "the same album");

    // Then by another tagger, found by a rescan.
    for file in ["Band/Album/1.flac", "Band/Album/2.flac"] {
        let path = harness.path(file);
        TagWriter::new()
            .write(&path, &[set(TagField::Album, "Renamed Again")])
            .unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_000_000_000))
            .unwrap();
    }
    harness.send(LibraryCommand::Rescan {
        source: None,
        mode: ScanMode::Incremental,
    });
    harness.until_scanned();
    assert_eq!(
        harness.rows(),
        ["One / Renamed Again / Band", "Two / Renamed Again / Band"]
    );
    assert_eq!(album_id(&harness), before);
}

#[test]
fn a_tracks_copies_get_its_edits() {
    let harness = Harness::new();
    // The same song twice: the FLAC is shown, the MP3 is its copy.
    harness.copy("audio/same-song.flac", "FLAC/song.flac");
    harness.copy("audio/same-song-320.mp3", "MP3/song.mp3");
    harness.scanned();
    let shown: i64 = harness
        .db()
        .query_row(
            "SELECT count(*) FROM tracks WHERE preferred = 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(shown, 1, "they're copies");
    harness.write(vec![TrackEdits::Track {
        track: harness.track("FLAC/song.flac"),
        edits: vec![set(TagField::Title, "Renamed")],
    }]);
    for file in ["FLAC/song.flac", "MP3/song.mp3"] {
        assert_eq!(
            harness.file(file).title.as_deref(),
            Some("Renamed"),
            "{file}"
        );
    }
}

/// Beyonce three ways, Jay-Z once.
fn artists(harness: &Harness) {
    let tracks: [(&str, &[TagEdit]); 4] = [
        (
            "A/1.flac",
            &[
                set(TagField::Title, "Halo"),
                set(TagField::AlbumArtist, "Beyonce"),
                set(TagField::Artist, "Beyonce"),
                set(TagField::Album, "I Am"),
            ],
        ),
        (
            "B/2.flac",
            &[
                set(TagField::Title, "Irreplaceable"),
                TagEdit::remove(TagField::AlbumArtist),
                set(TagField::Artist, "beyonce"),
                set(TagField::Album, "B'Day"),
            ],
        ),
        (
            "C/3.flac",
            &[
                set(TagField::Title, "Deja Vu"),
                TagEdit::remove(TagField::AlbumArtist),
                set(TagField::Artist, "Beyonce feat. Jay-Z"),
                TagEdit::set(TagField::Artists, ["Beyonce", "Jay-Z"]),
                set(TagField::Album, "Single"),
            ],
        ),
        (
            "D/4.flac",
            &[
                set(TagField::Title, "Encore"),
                set(TagField::AlbumArtist, "Jay-Z"),
                set(TagField::Artist, "Jay-Z"),
                set(TagField::Album, "The Black Album"),
            ],
        ),
    ];
    for (file, edits) in tracks {
        harness.tagged("audio/same-song.flac", file, edits);
    }
}

#[test]
fn a_rename_replaces_whole_values_across_the_library() {
    let harness = Harness::new();
    artists(&harness);
    harness.scanned();
    let beyonce = harness.artist("Beyonce").unwrap();
    let events = harness.write(vec![TrackEdits::Rename {
        artist: beyonce,
        name: "Beyoncé".to_owned(),
    }]);
    assert_eq!(events, ["wrote 3 failed []", "changed"]);
    let halo = harness.file("A/1.flac");
    assert_eq!(
        (halo.album_artist.as_deref(), halo.artist.as_deref()),
        (Some("Beyoncé"), Some("Beyoncé"))
    );
    assert_eq!(harness.file("B/2.flac").artist.as_deref(), Some("Beyoncé"));
    let deja_vu = harness.file("C/3.flac");
    assert_eq!(
        deja_vu.artist.as_deref(),
        Some("Beyonce feat. Jay-Z"),
        "a joint credit stays"
    );
    assert_eq!(deja_vu.artists, ["Beyoncé", "Jay-Z"]);
    assert_eq!(harness.file("D/4.flac").artist.as_deref(), Some("Jay-Z"));
    assert!(harness.artist("Beyonce").is_none(), "the old name is gone");
    assert_eq!(
        harness.rows(),
        [
            "Deja Vu / Single / Beyonce feat. Jay-Z",
            "Encore / The Black Album / Jay-Z",
            "Halo / I Am / Beyoncé",
            "Irreplaceable / B'Day / Beyoncé",
        ]
    );
}

#[test]
fn renaming_to_another_artists_name_merges_them() {
    let harness = Harness::new();
    artists(&harness);
    harness.scanned();
    harness.write(vec![TrackEdits::Rename {
        artist: harness.artist("Jay-Z").unwrap(),
        name: "beyonce".to_owned(),
    }]);
    let rows = harness.rows();
    assert!(
        rows.contains(&"Encore / The Black Album / Beyonce".to_owned()),
        "{rows:?}"
    );
    assert!(harness.artist("Jay-Z").is_none());
}

#[test]
fn a_file_that_cant_be_written_is_reported_and_the_rest_are_written() {
    let harness = Harness::new();
    album(&harness);
    harness.tagged(
        "audio/same-song.flac",
        "Band/Album/3.flac",
        &[
            set(TagField::Title, "Three"),
            set(TagField::TrackNumber, "3"),
            set(TagField::Album, "Album"),
            set(TagField::Artist, "Band"),
            set(TagField::AlbumArtist, "Band"),
        ],
    );
    harness.scanned();
    let locked = harness.path("Band/Album/2.flac");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o444)).unwrap();
    let edits = ["1", "2", "3"]
        .map(|number| TrackEdits::Track {
            track: harness.track(&format!("Band/Album/{number}.flac")),
            edits: vec![set(TagField::Genre, "Edited")],
        })
        .to_vec();
    let events = harness.write(edits);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(events.len(), 2, "{events:?}");
    assert!(
        events[0].starts_with("wrote 2 failed [\"2.flac: couldn't write"),
        "{events:?}"
    );
    let genres: Vec<Option<String>> = ["1", "2", "3"]
        .iter()
        .map(|number| {
            harness
                .db()
                .query_row(
                    "SELECT genre FROM tracks WHERE id = ?1",
                    [harness.track(&format!("Band/Album/{number}.flac")).0],
                    |row| row.get(0),
                )
                .unwrap()
        })
        .collect();
    assert_eq!(
        genres,
        [
            Some("Edited".to_owned()),
            Some("Test".to_owned()),
            Some("Edited".to_owned())
        ]
    );
}

#[test]
fn a_tag_write_waits_for_the_scan_before_it_and_isnt_cancelled() {
    let harness = Harness::new();
    album(&harness);
    harness.scanned();
    let one = harness.track("Band/Album/1.flac");
    harness.send(LibraryCommand::Rescan {
        source: None,
        mode: ScanMode::Full,
    });
    // Running, so the cancel below can't drop it from the queue before it starts.
    harness.until(|event| event.starts_with("started"));
    harness.send(LibraryCommand::WriteTags(vec![TrackEdits::Track {
        track: one,
        edits: vec![set(TagField::Title, "Uno")],
    }]));
    harness.send(LibraryCommand::Cancel);
    let events = harness.until(|event| event.starts_with("wrote"));
    assert!(
        events.iter().any(|event| event.starts_with("finished 1")),
        "the scan ends, cancelled or not, before the write: {events:?}"
    );
    assert_eq!(events.last().map(String::as_str), Some("wrote 1 failed []"));
}

#[test]
fn a_file_changed_outside_sap_is_read_again() {
    let harness = Harness::new();
    album(&harness);
    harness.scanned();
    let token = |harness: &Harness| -> (i64, i64) {
        harness
            .db()
            .query_row(
                "SELECT size, mtime FROM tracks WHERE title = 'One' OR title = 'Uno'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap()
    };
    // Another tagger. A time of its own shows the row takes the file's.
    let path = harness.path("Band/Album/1.flac");
    TagWriter::new()
        .write(&path, &[set(TagField::Title, "Uno")])
        .unwrap();
    let modified = std::time::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    assert!(
        harness.rows().contains(&"One / Album / Band".to_owned()),
        "not yet"
    );
    let events = harness.reread(&["Band/Album/1.flac"]);
    assert_eq!(events, ["reread 1 failed []", "changed"]);
    assert_eq!(harness.rows(), ["Two / Album / Band", "Uno / Album / Band"]);
    let size = i64::try_from(fs::metadata(&path).unwrap().len()).unwrap();
    assert_eq!(
        token(&harness),
        (size, 1_000_000_000_000_000_000),
        "the file's size and time, in nanoseconds"
    );
}

#[test]
fn a_scan_a_tag_write_and_a_reread_each_replace_a_tracks_genres() {
    let harness = Harness::new();
    album(&harness);
    let path = harness.path("Band/Album/1.flac");
    TagWriter::new()
        .write(&path, &[set(TagField::Genre, "Rock;Blues")])
        .unwrap();
    harness.scanned();
    let one = harness.track("Band/Album/1.flac");
    let genres = |harness: &Harness| -> Vec<String> {
        let db = harness.db();
        let mut statement = db
            .prepare("SELECT name FROM track_genres WHERE track_id = ?1 ORDER BY position")
            .unwrap();
        statement
            .query_map([one.0], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(genres(&harness), ["Rock", "Blues"], "scanned");

    harness.write(vec![TrackEdits::Track {
        track: one,
        edits: vec![TagEdit::set(TagField::Genre, ["Jazz", "Funk"])],
    }]);
    assert_eq!(genres(&harness), ["Jazz", "Funk"], "written");

    TagWriter::new()
        .write(&path, &[set(TagField::Genre, "Soul")])
        .unwrap();
    harness.reread(&["Band/Album/1.flac"]);
    assert_eq!(genres(&harness), ["Soul"], "read again");
}

#[test]
fn art_added_beside_an_album_or_above_it_is_found_after_a_reread() {
    let harness = Harness::new();
    album(&harness);
    harness.scanned();
    let cache = tempfile::tempdir().unwrap();
    let resolver = ArtResolver::open(&harness.db, cache.path(), ArtSettings::default()).unwrap();
    let album_id: AlbumId = harness
        .db()
        .query_row("SELECT id FROM albums", [], |row| row.get(0).map(AlbumId))
        .unwrap();
    let band = ArtKey::Artist(harness.artist("Band").unwrap());
    let album = ArtKey::Album(album_id);
    // The files' embedded art, and no artist image.
    let embedded = resolver.load(&album).unwrap();
    assert!(embedded.is_some());
    assert_eq!(resolver.load(&band).unwrap(), None);
    // A command fetches a cover and an artist image: what was found stays until the reread.
    harness.copy("images/wide.jpg", "Band/Album/cover.jpg");
    harness.copy("images/tall.png", "Band/artist.png");
    assert_eq!(resolver.load(&album).unwrap(), embedded, "remembered");
    assert_eq!(resolver.load(&band).unwrap(), None, "remembered");
    assert_eq!(
        harness.reread(&["Band/Album/2.flac"]),
        ["reread 1 failed []", "changed"]
    );
    let cover = resolver.load(&album).unwrap();
    assert!(cover.is_some() && cover != embedded, "the cover file");
    assert!(resolver.load(&band).unwrap().is_some(), "the artist image");
}

#[test]
fn a_file_thats_gone_fails_and_the_others_are_read() {
    let harness = Harness::new();
    album(&harness);
    harness.scanned();
    fs::remove_file(harness.path("Band/Album/1.flac")).unwrap();
    let events = harness.reread(&[
        "Band/Album/1.flac",
        "Band/Album/2.flac",
        "Band/Elsewhere.flac",
    ]);
    assert_eq!(events.len(), 2, "{events:?}");
    assert!(
        events[0].starts_with(
            "reread 1 failed [\"Elsewhere.flac: it isn't in the library\", \"1.flac: "
        ),
        "{events:?}"
    );
    assert_eq!(events[1], "changed");
    assert_eq!(harness.count("tracks"), 2, "the row stays until a rescan");
}

#[test]
fn a_reread_waits_for_the_scan_before_it_and_isnt_cancelled() {
    let harness = Harness::new();
    album(&harness);
    harness.scanned();
    harness.send(LibraryCommand::Rescan {
        source: None,
        mode: ScanMode::Full,
    });
    // Running, so the cancel below can't drop it from the queue before it starts.
    harness.until(|event| event.starts_with("started"));
    harness.send(LibraryCommand::Reread(vec![Locator::File(
        harness.path("Band/Album/1.flac"),
    )]));
    harness.send(LibraryCommand::Cancel);
    let events = harness.until(|event| event.starts_with("reread"));
    assert!(
        events.iter().any(|event| event.starts_with("finished 1")),
        "the scan ends, cancelled or not, before the reread: {events:?}"
    );
    assert_eq!(
        events.last().map(String::as_str),
        Some("reread 1 failed []")
    );
}

/// Each album as `title [edition] (tracks)`, sorted.
fn editions(harness: &Harness) -> Vec<String> {
    let db = harness.db();
    let mut statement = db
        .prepare(
            "SELECT al.title || ' [' || coalesce(al.edition, '-') || '] (' || count(t.id) || ')' \
             FROM albums al JOIN tracks t ON t.album_id = al.id GROUP BY al.id \
             ORDER BY 1",
        )
        .unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn an_edited_edition_splits_its_album_and_the_albums_moves_it() {
    let harness = Harness::new();
    album(&harness);
    for file in ["Band/Album/1.flac", "Band/Album/2.flac"] {
        grouped(&harness, file, "rg-1");
    }
    harness.scanned();

    // One track's edition: it leaves for an album of its own.
    harness.write(vec![TrackEdits::Track {
        track: harness.track("Band/Album/2.flac"),
        edits: vec![set(TagField::Edition, "2015 Remaster")],
    }]);
    assert_eq!(
        harness.file("Band/Album/2.flac").edition.as_deref(),
        Some("2015 Remaster")
    );
    assert_eq!(
        editions(&harness),
        ["Album [-] (1)", "Album [2015 Remaster] (1)"]
    );

    // The album's: both tracks move, and the emptied album goes.
    let edits = ["Band/Album/1.flac", "Band/Album/2.flac"]
        .map(|file| TrackEdits::Track {
            track: harness.track(file),
            edits: vec![set(TagField::Edition, "Deluxe Edition")],
        })
        .to_vec();
    harness.write(edits);
    assert_eq!(editions(&harness), ["Album [Deluxe Edition] (2)"]);

    // Removed from both: back to an album without one.
    let edits = ["Band/Album/1.flac", "Band/Album/2.flac"]
        .map(|file| TrackEdits::Track {
            track: harness.track(file),
            edits: vec![TagEdit::remove(TagField::Edition)],
        })
        .to_vec();
    harness.write(edits);
    assert_eq!(editions(&harness), ["Album [-] (2)"]);
    assert_eq!(harness.file("Band/Album/1.flac").edition, None);
}
