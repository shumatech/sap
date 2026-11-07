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

use rusqlite::{OptionalExtension as _, params};
use sap_core::dedup::{QualityScore, TrackIdentity, normalize};
use sap_core::model::{AudioProperties, Codec, Locator, SourceId, Track, TrackId};
use tempfile::TempDir;

use crate::db::{DbError, LibraryDb, columns};
use crate::read::ReadConn;

/// The album artist of a compilation without an album artist tag (DESIGN.md §3.6).
pub const VARIOUS_ARTISTS: &str = "Various Artists";

/// Separates the parts of an album key.
const SEPARATOR: char = '\u{1F}';

/// When the fixture's sources were added.
const ADDED_AT: SystemTime = SystemTime::UNIX_EPOCH;

/// A library database in a temporary directory, filled through [`LibraryFixture::source`] and
/// [`LibraryFixture::add`]. Each method panics on a database error, which is a bug in the test.
#[derive(Debug)]
pub struct LibraryFixture {
    db: LibraryDb,
    sources: i64,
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
        Self {
            db,
            sources: 0,
            _dir: dir,
        }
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
        self.sources += 1;
        ok(self.db.conn().execute(
            "INSERT INTO sources (kind, name, location, priority, added_at) \
             VALUES ('folder', ?1, ?2, ?3, ?4)",
            params![name, location, self.sources, columns::time_ns(ADDED_AT)],
        ));
        SourceId(self.db.conn().last_insert_rowid())
    }

    /// Adds a track from `source`, with its album, album artist and credited artists
    /// (`track.artists`). Artists and albums are shared by normalized name across sources. The album artist is the album artist
    /// tag, then *Various Artists* for a compilation, then the track artist. The track is
    /// preferred.
    pub fn add(&mut self, source: SourceId, track: impl Into<Track>) -> TrackId {
        let track = track.into();
        let conn = self.db.conn();
        let (album_artist, album_artist_sort) = match &track.album_artist {
            Some(name) => (name.as_str(), track.sort_album_artist.as_deref()),
            None if track.compilation => (VARIOUS_ARTISTS, None),
            None => (
                track.artist.as_deref().unwrap_or_default(),
                track.sort_artist.as_deref(),
            ),
        };
        let artist_id = self.artist(album_artist, album_artist_sort);
        let title = track.display_album().unwrap_or_default();
        let album_key = format!(
            "{}{SEPARATOR}{}",
            normalize(album_artist),
            normalize(&title)
        );
        let album_id: i64 = ok(conn.query_row(
            "INSERT INTO albums (key, artist_id, title, sort_title, year, mb_release_group_id) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
             ON CONFLICT (key) DO UPDATE SET year = coalesce(albums.year, excluded.year) \
             RETURNING id",
            params![
                album_key,
                artist_id,
                title,
                track.sort_album,
                track.year,
                track.musicbrainz.release_group,
            ],
            |row| row.get(0),
        ));

        let Locator::File(path) = &track.locator;
        let identity = TrackIdentity::of(&track);
        let directory = path.parent().map(columns::path_text).transpose();
        ok(conn.execute(
            "INSERT INTO tracks (source_id, album_id, locator, directory, mtime, size, \
             identity_key, recording_id, quality, title, artist, album_artist, album, genre, \
             year, track_no, track_total, disc_no, disc_total, compilation, sort_artist, \
             sort_album_artist, sort_album, sort_title, mb_release_id, mb_release_group_id, \
             rg_track_gain, rg_album_gain, duration_ms, codec, bitrate_mode, bitrate_kbps, \
             sample_rate, bit_depth, channels, has_embedded_art) \
             VALUES (?1, ?2, ?3, ?4, 0, 0, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, \
             ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31, \
             ?32, ?33, ?34)",
            params![
                source.0,
                album_id,
                ok(columns::path_text(path)),
                ok(directory).unwrap_or_default(),
                identity.key,
                identity.recording,
                QualityScore::of(&track.audio).as_i64(),
                track.title,
                track.artist,
                track.album_artist,
                track.album,
                track.genre,
                track.year,
                track.track_no,
                track.track_total,
                track.disc_no,
                track.disc_total,
                track.compilation,
                track.sort_artist,
                track.sort_album_artist,
                track.sort_album,
                track.sort_title,
                track.musicbrainz.release,
                track.musicbrainz.release_group,
                track.replay_gain.track,
                track.replay_gain.album,
                track.duration.map(columns::duration_ms),
                columns::codec_text(&track.audio.codec),
                columns::bitrate_mode_text(track.audio.bitrate_mode),
                track.audio.bitrate_kbps,
                track.audio.sample_rate,
                track.audio.bit_depth,
                track.audio.channels.map(columns::channels_text),
                track.has_embedded_art,
            ],
        ));
        let track_id = conn.last_insert_rowid();

        let credited: Vec<&str> = track.artists.iter().map(String::as_str).collect();
        let sort = (credited.len() == 1)
            .then_some(track.sort_artist.as_deref())
            .flatten();
        for (position, name) in (0_i64..).zip(credited) {
            let artist_id = self.artist(name, sort);
            ok(self.db.conn().execute(
                "INSERT INTO track_artists (track_id, artist_id, position) VALUES (?1, ?2, ?3)",
                params![track_id, artist_id, position],
            ));
        }
        TrackId(track_id)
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
            "external_playlists",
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

    /// The artist row for `name`, adding it if needed. A sort name fills in one that's missing.
    fn artist(&self, name: &str, sort_name: Option<&str>) -> i64 {
        let conn = self.db.conn();
        let key = normalize(name);
        let existing: Option<i64> = ok(conn
            .query_row("SELECT id FROM artists WHERE key = ?1", [&key], |row| {
                row.get(0)
            })
            .optional());
        if let Some(id) = existing {
            ok(conn.execute(
                "UPDATE artists SET sort_name = coalesce(sort_name, ?2) WHERE id = ?1",
                params![id, sort_name],
            ));
            return id;
        }
        ok(conn.execute(
            "INSERT INTO artists (key, name, sort_name) VALUES (?1, ?2, ?3)",
            params![key, name, sort_name],
        ));
        conn.last_insert_rowid()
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

    /// Several credited artists, each its own tag value. The artist tag is the first.
    pub fn artists(mut self, names: &[&str]) -> Self {
        self.0.artists = names.iter().map(|&name| name.to_owned()).collect();
        self.0.artist = names.first().map(|&name| name.to_owned());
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

    /// The title.
    pub fn title(mut self, title: &str) -> Self {
        self.0.title = Some(title.to_owned());
        self
    }

    /// The genre.
    pub fn genre(mut self, genre: &str) -> Self {
        self.0.genre = Some(genre.to_owned());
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
