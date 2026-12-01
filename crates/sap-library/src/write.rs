// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! [`WriteConn`]: changes to the library, in one transaction.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::time::SystemTime;

use rusqlite::{OptionalExtension as _, Transaction, TransactionBehavior, params};
use sap_core::dedup::{QualityScore, TrackIdentity, edition_key, normalize};
use sap_core::model::{
    ArtistId, Locator, PlaylistId, PlaylistKind, SourceId, SourceStatus, Track, TrackId,
};
use sap_core::ports::ChangeToken;
use sap_core::text::fold;

use crate::album::TrackAlbum;
use crate::db::{DbError, LibraryDb, columns};
use crate::dedup::{self, Touched};
use crate::read::{TRACK_COLUMN_COUNT, TRACK_COLUMNS, credits, playlist_kind_text, track_from_row};

/// How many filters the Library remembers.
pub(crate) const FILTER_HISTORY_LIMIT: i64 = 100;

/// A track row as a rescan compares it with the listing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stored {
    /// The row.
    pub id: TrackId,
    /// The size and mtime when it was read.
    pub token: ChangeToken,
}

/// Separates the parts of an album key.
const SEPARATOR: char = '\u{1F}';

/// The `tracks` columns [`WriteConn::put_track`] writes, after `source_id` and `album_id`.
const WRITTEN_COLUMNS: [&str; 37] = [
    "locator",
    "directory",
    "mtime",
    "size",
    "identity_key",
    "recording_id",
    "quality",
    "title",
    "artist",
    "album_artist",
    "album",
    "edition",
    "genre",
    "year",
    "track_no",
    "track_total",
    "disc_no",
    "disc_total",
    "compilation",
    "sort_artist",
    "sort_album_artist",
    "sort_album",
    "sort_title",
    "mb_release_id",
    "mb_release_group_id",
    "rg_track_gain",
    "rg_album_gain",
    "rg_track_peak",
    "rg_album_peak",
    "duration_ms",
    "codec",
    "bitrate_mode",
    "bitrate_kbps",
    "sample_rate",
    "bit_depth",
    "channels",
    "search",
];

impl LibraryDb {
    /// Starts a transaction for changes. Nothing is saved until [`WriteConn::commit`].
    ///
    /// The write lock is taken at the start (`BEGIN IMMEDIATE`), waiting for another writer's
    /// transaction to end. A transaction that took it later, on its first write after reading,
    /// would fail at once instead of waiting if another connection had committed meanwhile.
    ///
    /// # Errors
    ///
    /// SQLite can't start the transaction, or another writer holds the lock past the busy
    /// timeout.
    pub fn write(&mut self) -> Result<WriteConn<'_>, DbError> {
        Ok(WriteConn {
            tx: self
                .conn_mut()
                .transaction_with_behavior(TransactionBehavior::Immediate)?,
            touched: RefCell::new(Touched::default()),
        })
    }
}

/// Changes to the library in one transaction, from [`LibraryDb::write`]. Dropping it without
/// [`WriteConn::commit`] discards them. Changes to tracks are recorded so that committing
/// re-ranks the duplicates they affect (DESIGN.md §3.10).
#[derive(Debug)]
pub struct WriteConn<'db> {
    tx: Transaction<'db>,
    touched: RefCell<Touched>,
}

impl WriteConn<'_> {
    /// Adds a source after the existing ones.
    ///
    /// # Errors
    ///
    /// The location is already a source, or SQLite fails.
    pub fn add_source(
        &self,
        kind: &str,
        name: &str,
        location: &str,
        added_at: SystemTime,
    ) -> Result<SourceId, DbError> {
        let id = self.tx.query_row(
            "INSERT INTO sources (kind, name, location, priority, added_at) \
             VALUES (?1, ?2, ?3, (SELECT coalesce(max(priority), 0) + 1 FROM sources), ?4) \
             RETURNING id",
            params![kind, name, location, columns::time_ns(added_at)],
            |row| row.get(0),
        )?;
        Ok(SourceId(id))
    }

    /// Records when `source` was last scanned in full.
    ///
    /// # Errors
    ///
    /// SQLite fails.
    pub fn set_scanned(&self, source: SourceId, at: SystemTime) -> Result<(), DbError> {
        self.tx.execute(
            "UPDATE sources SET last_scan_at = ?2 WHERE id = ?1",
            params![source.0, columns::time_ns(at)],
        )?;
        Ok(())
    }

    /// Adds `track` from `source`, or replaces the row with the same locator, in `album` as its
    /// directory resolved it. Its album, album artist and credited artists (`track.artists`) are
    /// added as needed; artists and albums are
    /// shared by normalized name across sources. A new track is preferred; a replaced one keeps
    /// its flag until duplicates are re-ranked.
    ///
    /// # Errors
    ///
    /// The track's path isn't UTF-8, or SQLite fails.
    pub fn put_track(
        &self,
        source: SourceId,
        track: &Track,
        token: ChangeToken,
        album: &TrackAlbum,
    ) -> Result<TrackId, DbError> {
        let album_artist = &album.artist;
        let artist_id = self.artist(&album_artist.name, album_artist.sort_name.as_deref())?;
        let album_id = self.album(artist_id, &album_artist.name, album.year, track)?;

        let Locator::File(path) = &track.locator;
        let identity = TrackIdentity::of(track);
        let directory = path.parent().map(columns::path_text).transpose()?;
        // A replaced row's old group loses a copy, and its new group gains one.
        self.touch_where("t.locator = ?1", columns::path_text(path)?)?;
        let track_id: i64 = self.tx.prepare_cached(&upsert_track_sql())?.query_row(
            params![
                source.0,
                album_id,
                columns::path_text(path)?,
                directory.unwrap_or_default(),
                columns::time_ns(token.modified),
                i64::try_from(token.size).unwrap_or(i64::MAX),
                identity.key,
                identity.recording,
                QualityScore::of(&track.audio).as_i64(),
                track.title,
                track.artist,
                track.album_artist,
                track.album,
                track.edition,
                columns::genres_text(&track.genres),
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
                track.replay_gain.track_peak,
                track.replay_gain.album_peak,
                track.duration.map(columns::duration_ms),
                columns::codec_text(&track.audio.codec),
                columns::bitrate_mode_text(track.audio.bitrate_mode),
                track.audio.bitrate_kbps,
                track.audio.sample_rate,
                track.audio.bit_depth,
                track.audio.channels.map(columns::channels_text),
                search_text(track, &album_artist.name),
            ],
            |row| row.get(0),
        )?;
        // The row itself too, in case it lost its key and so its group.
        self.touched.borrow_mut().add_key(identity.key);
        self.touched.borrow_mut().add_track(TrackId(track_id));

        self.tx
            .prepare_cached("DELETE FROM track_artists WHERE track_id = ?1")?
            .execute([track_id])?;
        // A sort tag names one artist, so it only applies when one is credited.
        let sort = (track.artists.len() == 1)
            .then_some(track.sort_artist.as_deref())
            .flatten();
        for (position, name) in (0_i64..).zip(&track.artists) {
            let artist_id = self.artist(name, sort)?;
            self.tx
                .prepare_cached(
                    "INSERT INTO track_artists (track_id, artist_id, position) VALUES (?1, ?2, ?3)",
                )?
                .execute(params![track_id, artist_id, position])?;
        }
        self.tx
            .prepare_cached("DELETE FROM track_genres WHERE track_id = ?1")?
            .execute([track_id])?;
        for (position, name) in (0_i64..).zip(&track.genres) {
            self.tx
                .prepare_cached(
                    "INSERT INTO track_genres (track_id, position, name) VALUES (?1, ?2, ?3)",
                )?
                .execute(params![track_id, position, name])?;
        }
        Ok(TrackId(track_id))
    }

    /// A source's status.
    ///
    /// # Errors
    ///
    /// There's no such source, or SQLite fails.
    pub fn status(&self, source: SourceId) -> Result<SourceStatus, DbError> {
        let text: String = self.tx.query_row(
            "SELECT status FROM sources WHERE id = ?1",
            [source.0],
            |row| row.get(0),
        )?;
        columns::status_from(&text)
    }

    /// Sets a source's status.
    ///
    /// # Errors
    ///
    /// SQLite fails.
    pub fn set_status(&self, source: SourceId, status: SourceStatus) -> Result<(), DbError> {
        self.tx.execute(
            "UPDATE sources SET status = ?2 WHERE id = ?1",
            params![source.0, columns::status_text(status)],
        )?;
        Ok(())
    }

    /// Removes a source with its tracks, then the albums and artists left without any. Files are
    /// never touched.
    ///
    /// # Errors
    ///
    /// SQLite fails.
    pub fn remove_source(&self, source: SourceId) -> Result<(), DbError> {
        self.touch_where("t.source_id = ?1", source.0)?;
        // Its files may have held the art of albums and artists that stay.
        self.forget_source_art(source)?;
        // Tracks and their credits go with it (`ON DELETE CASCADE`).
        self.tx
            .execute("DELETE FROM sources WHERE id = ?1", [source.0])?;
        self.retitle_albums()?;
        self.remove_orphans()?;
        self.renumber_priorities()
    }

    /// Merges sources nested inside `into` (DESIGN.md §3.9): their tracks move to it unchanged,
    /// since a track's locator doesn't depend on its source, so nothing is re-read; then they're
    /// removed, and `into` takes the best priority among them all. Scan `into` afterwards for the
    /// files outside them.
    ///
    /// # Errors
    ///
    /// SQLite fails.
    pub fn merge_sources(&self, into: SourceId, from: &[SourceId]) -> Result<(), DbError> {
        let list: Vec<String> = from.iter().map(|id| id.0.to_string()).collect();
        let list = format!("[{}]", list.join(","));
        self.tx.execute(
            "UPDATE sources SET priority = (SELECT min(priority) FROM sources \
               WHERE id = ?1 OR id IN (SELECT value FROM json_each(?2))) \
             WHERE id = ?1",
            params![into.0, list],
        )?;
        self.tx.execute(
            "UPDATE tracks SET source_id = ?1 \
             WHERE source_id IN (SELECT value FROM json_each(?2))",
            params![into.0, list],
        )?;
        self.tx.execute(
            "DELETE FROM sources WHERE id IN (SELECT value FROM json_each(?2)) AND id != ?1",
            params![into.0, list],
        )?;
        // The source priorities of these copies changed.
        self.touch_where("t.source_id = ?1", into.0)?;
        // Art is now also searched for up to the top of `into`.
        self.forget_source_art(into)?;
        self.renumber_priorities()
    }

    /// Marks sources left `scanning` by a sap that was killed or crashed as `ok`, and returns
    /// how many there were.
    ///
    /// # Errors
    ///
    /// SQLite fails.
    pub fn reset_interrupted_scans(&self) -> Result<usize, DbError> {
        Ok(self.tx.execute(
            "UPDATE sources SET status = 'ok' WHERE status = 'scanning'",
            [],
        )?)
    }

    /// Renames a source. An empty name (after trimming) goes back to its location.
    ///
    /// # Errors
    ///
    /// SQLite fails.
    pub fn rename_source(&self, source: SourceId, name: &str) -> Result<(), DbError> {
        self.tx.execute(
            "UPDATE sources SET name = CASE WHEN ?2 = '' THEN location ELSE ?2 END WHERE id = ?1",
            params![source.0, name.trim()],
        )?;
        Ok(())
    }

    /// Remembers a filter the Library used at `at` (DESIGN.md §3.6): one used before moves to the
    /// front. Only the newest [`FILTER_HISTORY_LIMIT`] are kept.
    ///
    /// # Errors
    ///
    /// SQLite fails.
    pub fn remember_filter(&self, query: &str, at: SystemTime) -> Result<(), DbError> {
        self.tx.execute(
            "INSERT INTO filter_history (query, used_at) VALUES (?1, ?2) \
             ON CONFLICT (query) DO UPDATE SET used_at = excluded.used_at",
            params![query, columns::time_ns(at)],
        )?;
        self.tx.execute(
            "DELETE FROM filter_history WHERE id NOT IN \
             (SELECT id FROM filter_history ORDER BY used_at DESC, id DESC LIMIT ?1)",
            [FILTER_HISTORY_LIMIT],
        )?;
        Ok(())
    }

    /// Lists the playlist file at `path`, wherever it is, as the kind its extension names (an
    /// M3U, unless it's a `.flt`). Adding it again changes nothing. Returns its id, and whether
    /// it's new to the list.
    ///
    /// # Errors
    ///
    /// SQLite fails, or `path` isn't UTF-8.
    pub fn add_playlist_file(
        &self,
        path: &Path,
        at: SystemTime,
    ) -> Result<(PlaylistId, bool), DbError> {
        let text = columns::path_text(path)?;
        let kind = PlaylistKind::of(path).unwrap_or_default();
        let inserted = self.tx.execute(
            "INSERT INTO playlists (kind, path, added_at) VALUES (?1, ?2, ?3) \
             ON CONFLICT (path) DO NOTHING",
            params![playlist_kind_text(kind), text, columns::time_ns(at)],
        )?;
        let id = self
            .tx
            .query_row("SELECT id FROM playlists WHERE path = ?1", [text], |row| {
                row.get(0)
            })?;
        Ok((PlaylistId(id), inserted > 0))
    }

    /// Points the playlist `playlist` at its file's new path, after a rename.
    ///
    /// # Errors
    ///
    /// SQLite fails (another row has that path), or `path` isn't UTF-8.
    pub fn move_playlist_file(&self, playlist: PlaylistId, path: &Path) -> Result<(), DbError> {
        self.tx.execute(
            "UPDATE playlists SET path = ?2 WHERE id = ?1",
            params![playlist.0, columns::path_text(path)?],
        )?;
        Ok(())
    }

    /// Takes a playlist off the list. Its file, if it has one, stays.
    ///
    /// # Errors
    ///
    /// SQLite fails.
    pub fn remove_playlist(&self, playlist: PlaylistId) -> Result<(), DbError> {
        self.tx
            .execute("DELETE FROM playlists WHERE id = ?1", [playlist.0])?;
        Ok(())
    }

    /// Puts the sources in `order`, highest priority first; sources it leaves out follow in
    /// their current order. The duplicates of every source whose priority changed are re-ranked,
    /// since priority breaks ties between copies (DESIGN.md §3.10).
    ///
    /// # Errors
    ///
    /// SQLite fails.
    pub fn reorder_sources(&self, order: &[SourceId]) -> Result<(), DbError> {
        let before = self.priorities()?;
        let count = i64::try_from(before.len()).unwrap_or(i64::MAX);
        let mut statement = self
            .tx
            .prepare_cached("UPDATE sources SET priority = ?2 WHERE id = ?1")?;
        for (id, priority) in &before {
            let position = order.iter().position(|source| source.0 == *id);
            let priority = match position {
                Some(position) => i64::try_from(position).unwrap_or(i64::MAX),
                None => count + priority,
            };
            statement.execute(params![id, priority])?;
        }
        self.renumber_priorities()?;
        for (id, priority) in self.priorities()? {
            if before.get(&id) != Some(&priority) {
                self.touch_where("t.source_id = ?1", id)?;
            }
        }
        Ok(())
    }

    /// Every source's priority, by id.
    fn priorities(&self) -> Result<HashMap<i64, i64>, DbError> {
        let mut statement = self.tx.prepare_cached("SELECT id, priority FROM sources")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Numbers the sources' priorities 1, 2, 3… in their current order.
    fn renumber_priorities(&self) -> Result<(), DbError> {
        self.tx.execute_batch(
            "WITH ranked AS (SELECT id, row_number() OVER (ORDER BY priority, id) AS rank \
                             FROM sources) \
             UPDATE sources SET priority = ranked.rank FROM ranked WHERE ranked.id = sources.id;",
        )?;
        Ok(())
    }

    /// Every track row of `source`, by locator.
    ///
    /// # Errors
    ///
    /// SQLite fails, or a stored time is corrupt.
    pub fn stored(&self, source: SourceId) -> Result<HashMap<String, Stored>, DbError> {
        let mut statement = self
            .tx
            .prepare_cached("SELECT id, locator, size, mtime FROM tracks WHERE source_id = ?1")?;
        let mut rows = statement.query([source.0])?;
        let mut stored = HashMap::new();
        while let Some(row) = rows.next()? {
            let size: i64 = row.get(2)?;
            stored.insert(
                row.get(1)?,
                Stored {
                    id: TrackId(row.get(0)?),
                    token: ChangeToken {
                        size: size.unsigned_abs(),
                        modified: columns::time_from(row.get(3)?),
                    },
                },
            );
        }
        Ok(stored)
    }

    /// The full tracks of `source` in one directory, with their change tokens and credits.
    ///
    /// # Errors
    ///
    /// SQLite fails, or a row is corrupt.
    pub fn directory_tracks(
        &self,
        source: SourceId,
        directory: &str,
    ) -> Result<Vec<(Track, ChangeToken)>, DbError> {
        let mut statement = self.tx.prepare_cached(&format!(
            "SELECT {TRACK_COLUMNS}, t.size, t.mtime FROM tracks t \
             WHERE t.source_id = ?1 AND t.directory = ?2"
        ))?;
        let mut rows = statement.query(params![source.0, directory])?;
        let mut tracks = Vec::new();
        while let Some(row) = rows.next()? {
            let size: i64 = row.get(TRACK_COLUMN_COUNT)?;
            let token = ChangeToken {
                size: size.unsigned_abs(),
                modified: columns::time_from(row.get(TRACK_COLUMN_COUNT + 1)?),
            };
            tracks.push((track_from_row(row)?, token));
        }
        let mut credited = credits(
            &self.tx,
            tracks
                .iter()
                .filter_map(|(track, _)| track.id.map(|id| id.0)),
        )?;
        for (track, _) in &mut tracks {
            if let Some(names) = track.id.and_then(|id| credited.remove(&id.0)) {
                track.artists = names;
            }
        }
        Ok(tracks)
    }

    /// `tracks` and every other copy of each (DESIGN.md §3.10), in id order.
    ///
    /// # Errors
    ///
    /// SQLite fails.
    pub(crate) fn with_copies(&self, tracks: &[TrackId]) -> Result<Vec<TrackId>, DbError> {
        let mut statement = self.tx.prepare_cached(
            "SELECT id FROM tracks WHERE id IN (SELECT value FROM json_each(?1)) \
             OR copy_group IN (SELECT copy_group FROM tracks \
               WHERE id IN (SELECT value FROM json_each(?1)) AND copy_group IS NOT NULL) \
             ORDER BY id",
        )?;
        let rows = statement.query_map([id_list(tracks)], |row| row.get(0).map(TrackId))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// An artist's key (its normalized name) and every track that might carry its name: those on
    /// albums under it, and those crediting it. `None` when there's no such artist.
    ///
    /// # Errors
    ///
    /// SQLite fails.
    pub(crate) fn artist_tracks(
        &self,
        artist: ArtistId,
    ) -> Result<Option<(String, Vec<TrackId>)>, DbError> {
        artist_tracks(&self.tx, artist)
    }

    /// Where each of `tracks` is: its source, directory and locator, in id order.
    ///
    /// # Errors
    ///
    /// SQLite fails.
    pub(crate) fn places(&self, tracks: &[TrackId]) -> Result<Vec<Place>, DbError> {
        let mut statement = self.tx.prepare_cached(
            "SELECT id, source_id, directory, locator FROM tracks \
             WHERE id IN (SELECT value FROM json_each(?1)) ORDER BY id",
        )?;
        let rows = statement.query_map([id_list(tracks)], |row| {
            Ok(Place {
                track: TrackId(row.get(0)?),
                source: SourceId(row.get(1)?),
                directory: row.get(2)?,
                locator: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Where the track at `locator` (as stored) is, if the library has it.
    ///
    /// # Errors
    ///
    /// SQLite fails.
    pub(crate) fn place_at(&self, locator: &str) -> Result<Option<Place>, DbError> {
        Ok(self
            .tx
            .prepare_cached(
                "SELECT id, source_id, directory, locator FROM tracks WHERE locator = ?1 \
                 ORDER BY id LIMIT 1",
            )?
            .query_row([locator], |row| {
                Ok(Place {
                    track: TrackId(row.get(0)?),
                    source: SourceId(row.get(1)?),
                    directory: row.get(2)?,
                    locator: row.get(3)?,
                })
            })
            .optional()?)
    }

    /// Deletes tracks, with their credits.
    ///
    /// # Errors
    ///
    /// SQLite fails.
    pub fn remove_tracks(&self, ids: &[TrackId]) -> Result<(), DbError> {
        let list: Vec<String> = ids.iter().map(|id| id.0.to_string()).collect();
        let list = format!("[{}]", list.join(","));
        self.touch_where("t.id IN (SELECT value FROM json_each(?1))", list.as_str())?;
        self.tx
            .prepare_cached("DELETE FROM tracks WHERE id IN (SELECT value FROM json_each(?1))")?
            .execute([list])?;
        Ok(())
    }

    /// Deletes albums without tracks, then artists with neither albums nor credits.
    ///
    /// # Errors
    ///
    /// SQLite fails.
    pub fn remove_orphans(&self) -> Result<(), DbError> {
        self.tx.execute_batch(
            "DELETE FROM albums WHERE NOT EXISTS \
               (SELECT 1 FROM tracks WHERE tracks.album_id = albums.id); \
             DELETE FROM artists WHERE NOT EXISTS \
               (SELECT 1 FROM albums WHERE albums.artist_id = artists.id) \
               AND NOT EXISTS (SELECT 1 FROM track_artists ta WHERE ta.artist_id = artists.id);",
        )?;
        Ok(())
    }

    /// Retitles each album whose title none of its tracks carries any more (DESIGN.md §4.7):
    /// copies join an album whatever their titles when they share a release group, and by
    /// normalized title otherwise, so the first copy's title would stay after every track was
    /// retitled. The album takes the most common of its tracks' titles, the first added on a
    /// tie, with that title's sort title; its key follows unless another album has it. It keeps
    /// its id. Called once its tracks are all put, not per track, so an album isn't renamed
    /// halfway through a directory. An album's edition, which its tracks share normalized,
    /// takes their most common spelling the same way.
    ///
    /// # Errors
    ///
    /// SQLite fails.
    pub fn retitle_albums(&self) -> Result<(), DbError> {
        // No track's album tag is the title. An untagged track's album is its directory's name,
        // which is checked below.
        let candidates = self
            .tx
            .prepare_cached(
                "SELECT a.id, a.title, ar.key, a.year, a.mb_release_group_id, a.edition \
                 FROM albums a \
                 JOIN artists ar ON ar.id = a.artist_id \
                 WHERE NOT EXISTS \
                   (SELECT 1 FROM tracks t WHERE t.album_id = a.id AND t.album = a.title)",
            )?
            .query_map([], |row| {
                Ok(Retitle {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    artist_key: row.get(2)?,
                    year: row.get(3)?,
                    group: row.get(4)?,
                    edition: row.get(5)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for album in candidates {
            let tracks = self
                .tx
                .prepare_cached(
                    "SELECT album, directory, sort_album FROM tracks WHERE album_id = ?1 \
                     ORDER BY id",
                )?
                .query_map([album.id], |row| {
                    let tagged: Option<String> = row.get(0)?;
                    let directory: String = row.get(1)?;
                    let title = tagged.unwrap_or_else(|| directory_name(&directory));
                    Ok((title, row.get::<_, Option<String>>(2)?))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let Some((title, sort_title)) = most_common_title(&album.title, tracks) else {
                continue;
            };
            let base = format!("{}{SEPARATOR}{}", album.artist_key, normalize(&title));
            self.tx
                .prepare_cached(
                    "UPDATE albums SET title = ?2, sort_title = ?3, title_key = ?5, \
                     key = CASE WHEN EXISTS (SELECT 1 FROM albums WHERE key = ?4 AND id <> ?1) \
                                THEN key ELSE ?4 END \
                     WHERE id = ?1",
                )?
                .execute(params![
                    album.id,
                    title,
                    sort_title,
                    album_key(
                        &base,
                        album.year,
                        album.group.as_deref(),
                        &edition_key(album.edition.as_deref())
                    ),
                    normalize(&title),
                ])?;
        }
        // An edition follows its tracks the same way. Every track of an album has its edition
        // normalized, so the key stays.
        self.tx.execute_batch(
            "UPDATE albums SET edition = \
               (SELECT t.edition FROM tracks t WHERE t.album_id = albums.id \
                GROUP BY t.edition ORDER BY count(*) DESC, min(t.id) LIMIT 1) \
             WHERE edition IS NOT NULL \
               AND NOT EXISTS (SELECT 1 FROM tracks t \
                               WHERE t.album_id = albums.id AND t.edition = albums.edition) \
               AND EXISTS (SELECT 1 FROM tracks t WHERE t.album_id = albums.id);",
        )?;
        Ok(())
    }

    /// The album `track` belongs to (DESIGN.md §4.7), added if needed. `year` is the album's,
    /// its directory's latest track year, not the track's own.
    ///
    /// Either way the album is of the track's edition (normalized; no edition is one of them), so
    /// an original and its remaster are two albums.
    ///
    /// 1. The album with its MusicBrainz release group, under the same album artist: a release
    ///    group joins copies whatever their titles, but an album stays with its artist, so a
    ///    retagged album artist moves the album.
    /// 2. Otherwise an album with the same normalized album artist and title whose year agrees
    ///    (equal, or unknown on either side, preferring equal) and whose release group doesn't
    ///    differ. Different known years stay apart, so same-titled albums by one artist don't
    ///    merge, while a copy without a year joins its album.
    ///
    /// A found album fills in a year or release group it lacked.
    fn album(
        &self,
        artist_id: i64,
        artist: &str,
        year: Option<i32>,
        track: &Track,
    ) -> Result<i64, DbError> {
        let title = track.display_album().unwrap_or_default();
        let base = format!("{}{SEPARATOR}{}", normalize(artist), normalize(&title));
        let group = track.musicbrainz.release_group.as_deref();
        let edition = edition_key(track.edition.as_deref());
        let album_match = |row: &rusqlite::Row<'_>| -> rusqlite::Result<AlbumMatch> {
            Ok(AlbumMatch {
                id: row.get(0)?,
                year: row.get(1)?,
                group: row.get(2)?,
                edition: edition_key(row.get::<_, Option<String>>(3)?.as_deref()),
            })
        };

        let mut found: Option<AlbumMatch> = None;
        if let Some(group) = group {
            found = self
                .tx
                .prepare_cached(
                    "SELECT id, year, mb_release_group_id, edition FROM albums \
                     WHERE mb_release_group_id = ?1 AND artist_id = ?2 ORDER BY id",
                )?
                .query_map(params![group, artist_id], album_match)?
                .collect::<Result<Vec<AlbumMatch>, _>>()?
                .into_iter()
                .find(|album| album.edition == edition);
        }
        if found.is_none() {
            // Every key that starts with `base` and the separator: the separator sorts just
            // below a space.
            let mut statement = self.tx.prepare_cached(
                "SELECT id, year, mb_release_group_id, edition FROM albums \
                 WHERE key >= ?1 AND key < ?2 ORDER BY id",
            )?;
            let candidates = statement
                .query_map(
                    params![format!("{base}{SEPARATOR}"), format!("{base} ")],
                    album_match,
                )?
                .collect::<Result<Vec<AlbumMatch>, _>>()?;
            let compatible = |album: &&AlbumMatch| {
                album.edition == edition
                    && album.year.zip(year).is_none_or(|(a, b)| a == b)
                    && album
                        .group
                        .as_deref()
                        .zip(group)
                        .is_none_or(|(a, b)| a == b)
            };
            found = candidates
                .iter()
                .filter(compatible)
                .find(|album| album.year.is_some() && album.year == year)
                .or_else(|| candidates.iter().find(compatible))
                .cloned();
        }

        if let Some(album) = found {
            let year = album.year.or(year);
            let group = album.group.as_deref().or(group);
            if year != album.year || group != album.group.as_deref() {
                self.tx
                    .prepare_cached(
                        "UPDATE albums SET year = ?2, mb_release_group_id = ?3, \
                         key = CASE WHEN EXISTS (SELECT 1 FROM albums WHERE key = ?4) \
                                    THEN key ELSE ?4 END \
                         WHERE id = ?1",
                    )?
                    .execute(params![
                        album.id,
                        year,
                        group,
                        album_key(&base, year, group, &edition)
                    ])?;
            }
            return Ok(album.id);
        }
        Ok(self
            .tx
            .prepare_cached(
                "INSERT INTO albums \
                   (key, artist_id, title, title_key, sort_title, year, mb_release_group_id, \
                    edition) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) RETURNING id",
            )?
            .query_row(
                params![
                    album_key(&base, year, group, &edition),
                    artist_id,
                    title,
                    normalize(&title),
                    track.sort_album,
                    year,
                    group,
                    track.edition,
                ],
                |row| row.get(0),
            )?)
    }

    /// Forgets the art found for the albums and artists of the tracks in `directory` of
    /// `source` (DESIGN.md §3.6), to be searched for again: a scan calls it when it rewrites a
    /// directory, before and after, so albums leaving the directory and albums entering it are
    /// both covered.
    ///
    /// # Errors
    ///
    /// SQLite fails.
    pub fn forget_directory_art(&self, source: SourceId, directory: &str) -> Result<(), DbError> {
        self.forget_art_where(
            "t.source_id = ?1 AND t.directory = ?2",
            &[&source.0, &directory],
        )
    }

    /// Forgets the art found for every album and artist of `source`, to be searched for again:
    /// every scan calls it at the end, since a cover or an artist image can come or go without
    /// any track changing (DESIGN.md §3.6).
    ///
    /// # Errors
    ///
    /// SQLite fails.
    pub fn forget_source_art(&self, source: SourceId) -> Result<(), DbError> {
        self.forget_art_where("t.source_id = ?1", &[&source.0])
    }

    /// Forgets the art found for the albums and artists of the tracks matching `condition` (on
    /// `tracks t`, with `params`).
    fn forget_art_where(
        &self,
        condition: &str,
        params: &[&dyn rusqlite::ToSql],
    ) -> Result<(), DbError> {
        self.tx
            .prepare_cached(&format!(
                "UPDATE albums SET art_path = NULL, art_source = NULL \
                 WHERE art_source IS NOT NULL \
                   AND id IN (SELECT t.album_id FROM tracks t WHERE {condition})"
            ))?
            .execute(params)?;
        self.tx
            .prepare_cached(&format!(
                "UPDATE artists SET image_path = NULL WHERE image_path IS NOT NULL AND ( \
                   id IN (SELECT al.artist_id FROM albums al \
                          JOIN tracks t ON t.album_id = al.id WHERE {condition}) \
                   OR id IN (SELECT ta.artist_id FROM track_artists ta \
                             JOIN tracks t ON t.id = ta.track_id WHERE {condition}))"
            ))?
            .execute(params)?;
        Ok(())
    }

    /// Saves the changes.
    ///
    /// # Errors
    ///
    /// SQLite can't commit.
    pub fn commit(self) -> Result<(), DbError> {
        dedup::rerank(&self.tx, &self.touched.take())?;
        Ok(self.tx.commit()?)
    }

    /// Records the identities of the tracks matching `condition` (on `tracks t`, with `?1`
    /// bound to `value`) as touched.
    fn touch_where(&self, condition: &str, value: impl rusqlite::ToSql) -> Result<(), DbError> {
        let mut statement = self.tx.prepare_cached(&format!(
            "SELECT DISTINCT t.identity_key FROM tracks t WHERE {condition}"
        ))?;
        let mut rows = statement.query([value])?;
        let mut touched = self.touched.borrow_mut();
        while let Some(row) = rows.next()? {
            touched.add_key(row.get(0)?);
        }
        Ok(())
    }

    /// The artist row for `name`, adding it if needed. A sort name fills in one that's missing.
    fn artist(&self, name: &str, sort_name: Option<&str>) -> Result<i64, DbError> {
        Ok(self
            .tx
            .prepare_cached(
                "INSERT INTO artists (key, name, sort_name) VALUES (?1, ?2, ?3) \
                 ON CONFLICT (key) DO UPDATE SET sort_name = coalesce(sort_name, excluded.sort_name) \
                 RETURNING id",
            )?
            .query_row(params![normalize(name), name, sort_name], |row| row.get(0))?)
    }
}

/// What a bare word in the filter matches: the title, the track artist and every credited one,
/// the album artist as tagged and as resolved, the album and the edition, each folded and joined
/// by the separator, which folding removes from the fields themselves.
fn search_text(track: &Track, album_artist: &str) -> String {
    let album = track.display_album().unwrap_or_default();
    let fields = [track.title.as_deref(), track.artist.as_deref()]
        .into_iter()
        .chain(track.artists.iter().map(|artist| Some(artist.as_str())))
        .chain([
            track.album_artist.as_deref(),
            Some(album_artist),
            Some(album.as_ref()),
            track.edition.as_deref(),
        ])
        .flatten()
        .map(fold)
        .filter(|field| !field.is_empty())
        .collect::<Vec<_>>();
    fields.join(&SEPARATOR.to_string())
}

/// An album that may need retitling, with what its key is made of.
struct Retitle {
    id: i64,
    title: String,
    artist_key: String,
    year: Option<i32>,
    group: Option<String>,
    edition: Option<String>,
}

/// The title an album of `tracks` (each track's album title and sort title, in the order they
/// were added) takes in place of `current`: none while a track still carries `current` or
/// there are no tracks, else the most common, the first on a tie, with the first sort title
/// given alongside it.
fn most_common_title(
    current: &str,
    tracks: Vec<(String, Option<String>)>,
) -> Option<(String, Option<String>)> {
    if tracks.is_empty() || tracks.iter().any(|(title, _)| title == current) {
        return None;
    }
    let mut counted: Vec<(String, usize, Option<String>)> = Vec::new();
    for (title, sort_title) in tracks {
        match counted.iter_mut().find(|(seen, ..)| *seen == title) {
            Some((_, count, sort)) => {
                *count += 1;
                if sort.is_none() {
                    *sort = sort_title;
                }
            }
            None => counted.push((title, 1, sort_title)),
        }
    }
    let mut best: Option<(String, usize, Option<String>)> = None;
    for entry in counted {
        if best.as_ref().is_none_or(|(_, count, _)| entry.1 > *count) {
            best = Some(entry);
        }
    }
    best.map(|(title, _, sort_title)| (title, sort_title))
}

/// The last component of the directory `path`, as [`Track::display_album`] names an untagged
/// track's album.
fn directory_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// An album row as a lookup sees it.
#[derive(Debug, Clone)]
struct AlbumMatch {
    id: i64,
    year: Option<i32>,
    group: Option<String>,
    /// The normalized edition, empty for none.
    edition: String,
}

/// An album's unique key: the normalized artist and title, then the year and release group,
/// which keep apart albums that share the rest, then the normalized `edition` when there is
/// one. An album with no edition has the key it had before editions.
fn album_key(base: &str, year: Option<i32>, group: Option<&str>, edition: &str) -> String {
    let year = year.map(|year| year.to_string()).unwrap_or_default();
    let mut key = format!(
        "{base}{SEPARATOR}{year}{SEPARATOR}{}",
        group.unwrap_or_default()
    );
    if !edition.is_empty() {
        key.push(SEPARATOR);
        key.push_str(edition);
    }
    key
}

/// `INSERT … ON CONFLICT (locator) DO UPDATE` for every column in [`WRITTEN_COLUMNS`].
fn upsert_track_sql() -> String {
    let columns = WRITTEN_COLUMNS.join(", ");
    let values: Vec<String> = (1..=WRITTEN_COLUMNS.len() + 2)
        .map(|n| format!("?{n}"))
        .collect();
    let updates: Vec<String> = ["source_id", "album_id"]
        .iter()
        .chain(&WRITTEN_COLUMNS[1..])
        .map(|column| format!("{column} = excluded.{column}"))
        .collect();
    format!(
        "INSERT INTO tracks (source_id, album_id, {columns}) VALUES ({}) \
         ON CONFLICT (locator) DO UPDATE SET {} RETURNING id",
        values.join(", "),
        updates.join(", ")
    )
}

#[cfg(test)]
mod tests;

/// Where a track is, for writing its tags.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    /// The track.
    pub track: TrackId,
    /// Its source.
    pub source: SourceId,
    /// Its directory, as stored.
    pub directory: String,
    /// Its locator, as stored.
    pub locator: String,
}

/// Track ids as a JSON array, for `json_each`.
pub(crate) fn id_list(tracks: &[TrackId]) -> String {
    let ids: Vec<String> = tracks.iter().map(|id| id.0.to_string()).collect();
    format!("[{}]", ids.join(","))
}

/// `artist`'s key and its tracks, copies included: those on albums under it, and those crediting
/// it. `None` when there's no such artist.
pub(crate) fn artist_tracks(
    conn: &rusqlite::Connection,
    artist: ArtistId,
) -> Result<Option<(String, Vec<TrackId>)>, DbError> {
    let key: Option<String> = conn
        .prepare_cached("SELECT key FROM artists WHERE id = ?1")?
        .query_row([artist.0], |row| row.get(0))
        .optional()?;
    let Some(key) = key else {
        return Ok(None);
    };
    let mut statement = conn.prepare_cached(
        "SELECT t.id FROM tracks t JOIN albums al ON al.id = t.album_id \
           WHERE al.artist_id = ?1 \
         UNION SELECT track_id FROM track_artists WHERE artist_id = ?1 \
         ORDER BY 1",
    )?;
    let rows = statement.query_map([artist.0], |row| row.get(0).map(TrackId))?;
    Ok(Some((key, rows.collect::<Result<_, _>>()?)))
}
