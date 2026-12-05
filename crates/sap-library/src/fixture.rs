// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! [`LibraryFixture`]: a library database built row by row for tests, without scanning files.
//!
//! ```
//! use sap_library::fixture::{LibraryFixture, track};
//!
//! let mut library = LibraryFixture::new();
//! let music = library.source("Music", "/music");
//! library.add(
//!     music,
//!     track("/music/Pink Floyd/Animals/02 Dogs.flac")
//!         .artist("Pink Floyd")
//!         .album("Animals")
//!         .title("Dogs")
//!         .year(1977)
//!         .number(2),
//! );
//! assert_eq!(library.count("tracks"), 1);
//! ```

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use rusqlite::params;
use sap_core::model::{AudioProperties, Codec, Locator, SourceId, Track, TrackId};
use sap_core::ports::ChangeToken;
use tempfile::TempDir;

mod synthetic;

pub use synthetic::{SYNTHETIC_SOURCES, SyntheticArt};

use crate::album;
pub use crate::album::VARIOUS_ARTISTS;
use crate::db::{DbError, LibraryDb};
use crate::read::ReadConn;
use crate::sources::FOLDER_KIND;
use crate::write::WriteConn;

/// When the fixture's sources were added.
const ADDED_AT: SystemTime = SystemTime::UNIX_EPOCH;

/// A library database in a temporary directory, filled through [`LibraryFixture::source`] and
/// [`LibraryFixture::add`]. Each method panics on a database error, which is a bug in the test.
#[derive(Debug)]
pub struct LibraryFixture {
    db: LibraryDb,
    _dir: TempDir,
}

impl Default for LibraryFixture {
    fn default() -> Self {
        Self::new()
    }
}

/// Panics with the database error, for the fixture's methods.
fn ok<T>(result: Result<T, impl Into<DbError>>) -> T {
    result.unwrap_or_else(|error| panic!("library fixture: {}", error.into()))
}

impl LibraryFixture {
    /// An empty library.
    #[must_use]
    pub fn new() -> Self {
        let dir = ok(tempfile::tempdir().map_err(|source| DbError::Directory {
            path: std::env::temp_dir(),
            source,
        }));
        let db = ok(LibraryDb::open(&dir.path().join("library.db")));
        Self { db, _dir: dir }
    }

    /// A library that starts as a copy of the database saved at `path` (by
    /// [`LibraryFixture::save`]), so changing it leaves the saved one as it was.
    #[must_use]
    pub fn copy_of(path: &Path) -> Self {
        let dir = ok(tempfile::tempdir().map_err(|source| DbError::Directory {
            path: std::env::temp_dir(),
            source,
        }));
        let file = dir.path().join("library.db");
        ok(
            std::fs::copy(path, &file).map_err(|source| DbError::Directory {
                path: path.to_owned(),
                source,
            }),
        );
        let db = ok(LibraryDb::open(&file));
        Self { db, _dir: dir }
    }

    /// Saves the database, whole, to the new file `path`: for [`LibraryFixture::copy_of`].
    pub fn save(&self, path: &Path) {
        ok(self
            .db
            .conn()
            .execute("VACUUM INTO ?1", [path.to_string_lossy().as_ref()]));
    }

    /// The database.
    #[must_use]
    pub fn db(&self) -> &LibraryDb {
        &self.db
    }

    /// A read connection that ignores `The` when sorting, like the default config.
    #[must_use]
    pub fn reader(&self) -> ReadConn {
        ok(ReadConn::open(self.path(), vec!["The".to_owned()]))
    }

    /// The database file, for opening more connections.
    #[must_use]
    pub fn path(&self) -> &Path {
        self.db.path().unwrap_or_else(|| Path::new(""))
    }

    /// Adds a folder source, after the ones before it.
    pub fn source(&mut self, name: &str, location: &str) -> SourceId {
        let write = ok(self.db.write());
        let id = ok(write.add_source(FOLDER_KIND, name, location, ADDED_AT));
        ok(write.commit());
        id
    }

    /// Adds a track from `source` through [`WriteConn::put_track`], as a scan of a directory
    /// holding only this track would: the album artist is the album artist tag, then *Various
    /// Artists* for a compilation, then the track artist. The track is preferred.
    pub fn add(&mut self, source: SourceId, track: impl Into<Track>) -> TrackId {
        let track = track.into();
        let album = album::resolve(std::slice::from_ref(&track)).remove(0);
        let token = ChangeToken {
            size: 0,
            modified: SystemTime::UNIX_EPOCH,
        };
        let write = ok(self.db.write());
        let id = ok(write.put_track(source, &track, token, &album));
        ok(write.commit());
        id
    }

    /// Adds `tracks` as the scanner adds a folder: their album worked out from all of them, so
    /// its year is the newest of theirs.
    pub fn add_album(&mut self, source: SourceId, tracks: &[Track]) -> Vec<TrackId> {
        let albums = album::resolve(tracks);
        let token = ChangeToken {
            size: 0,
            modified: SystemTime::UNIX_EPOCH,
        };
        let write = ok(self.db.write());
        let ids = tracks
            .iter()
            .zip(&albums)
            .map(|(track, album)| ok(write.put_track(source, track, token, album)))
            .collect();
        ok(write.commit());
        ids
    }

    /// A write transaction, for changes the fixture doesn't wrap. Committing it re-ranks the
    /// duplicates it touched.
    pub fn write(&mut self) -> WriteConn<'_> {
        ok(self.db.write())
    }

    /// Marks a copy as preferred or as a hidden alternate.
    pub fn set_preferred(&mut self, track: TrackId, preferred: bool) {
        ok(self.db.conn().execute(
            "UPDATE tracks SET preferred = ?2 WHERE id = ?1",
            params![track.0, preferred],
        ));
    }

    /// How many rows `table` has.
    ///
    /// # Panics
    ///
    /// `table` isn't one of the library's tables.
    #[must_use]
    pub fn count(&self, table: &str) -> u64 {
        let tables = [
            "sources",
            "artists",
            "albums",
            "tracks",
            "track_artists",
            "track_genres",
            "playlists",
            "filter_history",
        ];
        assert!(tables.contains(&table), "no table {table:?}");
        let count: i64 =
            ok(self
                .db
                .conn()
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get(0)
                }));
        count.unsigned_abs()
    }
}

/// Starts a fixture track: a FLAC file at `path` with no tags.
pub fn track(path: &str) -> TrackBuilder {
    TrackBuilder(Track::untagged(
        Locator::File(PathBuf::from(path)),
        AudioProperties::new(Codec::Flac),
    ))
}

/// Sets a fixture track's tags. Becomes a [`Track`] with `into`.
#[derive(Debug, Clone)]
#[must_use]
pub struct TrackBuilder(Track);

impl From<TrackBuilder> for Track {
    fn from(builder: TrackBuilder) -> Self {
        builder.0
    }
}

impl TrackBuilder {
    /// The track artist, credited alone.
    pub fn artist(mut self, name: &str) -> Self {
        self.0.artist = Some(name.to_owned());
        self.0.artists = vec![name.to_owned()];
        self
    }

    /// Several credited artists, each its own tag value. The artist shown is all of them joined
    /// with `; `, as the tag reader does.
    pub fn artists(mut self, names: &[&str]) -> Self {
        self.0.artists = names.iter().map(|&name| name.to_owned()).collect();
        self.0.artist = (!names.is_empty()).then(|| names.join("; "));
        self
    }

    /// The album artist.
    pub fn album_artist(mut self, name: &str) -> Self {
        self.0.album_artist = Some(name.to_owned());
        self
    }

    /// The album.
    pub fn album(mut self, title: &str) -> Self {
        self.0.album = Some(title.to_owned());
        self
    }

    /// The edition.
    pub fn edition(mut self, edition: &str) -> Self {
        self.0.edition = Some(edition.to_owned());
        self
    }

    /// The title.
    pub fn title(mut self, title: &str) -> Self {
        self.0.title = Some(title.to_owned());
        self
    }

    /// The genre.
    pub fn genre(mut self, genre: &str) -> Self {
        self.0.genres = vec![genre.to_owned()];
        self
    }

    /// Several genres.
    pub fn genres(mut self, genres: &[&str]) -> Self {
        self.0.genres = genres.iter().map(|&genre| genre.to_owned()).collect();
        self
    }

    /// The year.
    pub fn year(mut self, year: i32) -> Self {
        self.0.year = Some(year);
        self
    }

    /// The track number.
    pub fn number(mut self, number: u32) -> Self {
        self.0.track_no = Some(number);
        self
    }

    /// The disc number.
    pub fn disc(mut self, disc: u32) -> Self {
        self.0.disc_no = Some(disc);
        self
    }

    /// The length in seconds.
    pub fn seconds(mut self, seconds: u64) -> Self {
        self.0.duration = Some(Duration::from_secs(seconds));
        self
    }

    /// The compilation flag.
    pub fn compilation(mut self) -> Self {
        self.0.compilation = true;
        self
    }

    /// The artist and album artist sort tags.
    pub fn sort_names(mut self, artist: &str, album_artist: &str) -> Self {
        self.0.sort_artist = Some(artist.to_owned());
        self.0.sort_album_artist = Some(album_artist.to_owned());
        self
    }

    /// The encoding.
    pub fn audio(mut self, audio: AudioProperties) -> Self {
        self.0.audio = audio;
        self
    }

    /// Any other change.
    pub fn with(mut self, change: impl FnOnce(&mut Track)) -> Self {
        change(&mut self.0);
        self
    }
}

#[cfg(test)]
mod tests;
