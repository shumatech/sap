// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! [`ReadConn`]: the UI thread's read-only connection, implementing [`LibraryRead`].
//!
//! Queries select the rows; sorting happens here, by [`SortKey`] (natural order, case and accents
//! folded) and ignored articles (DESIGN.md §3.6), so it follows `library.ignore_articles` without
//! touching the database.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rusqlite::types::Value;
use rusqlite::{Connection, OpenFlags, OptionalExtension as _, Row, params_from_iter};
use sap_core::dedup::normalize;
use sap_core::model::{
    AlbumId, AlbumRow, ArtistId, ArtistRow, AudioProperties, Locator, MusicBrainzIds, PlaylistId,
    PlaylistKind, ReplayGain, SourceId, SourceRow, Track, TrackId, TrackRow,
};
use sap_core::ports::{
    ArtistNamed, ArtistScope, ArtistUsage, ArtistView, Browse, ChangeToken, EditReach,
    LibraryError, LibraryRead, Located, Totals, TrackSet,
};
use sap_core::text::{SortKey, without_article};

use crate::db::{DbError, columns};
use crate::query::SqlQuery;

/// How long a read waits for the writer's lock before giving up.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// A read-only connection to the library database.
#[derive(Debug)]
pub struct ReadConn {
    conn: Connection,
    articles: Vec<String>,
}

impl ReadConn {
    /// Opens the database at `path`, which [`crate::LibraryDb::open`] has already created and
    /// migrated. `articles` are the leading words skipped when sorting names without a sort tag.
    ///
    /// # Errors
    ///
    /// The database can't be opened.
    pub fn open(path: &Path, articles: Vec<String>) -> Result<Self, DbError> {
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        crate::query::register(&conn)?;
        crate::counters::watch(&conn);
        Ok(Self { conn, articles })
    }

    /// A number that changes whenever another connection commits a change to the library, for
    /// knowing when what was worked out from it is out of date.
    ///
    /// # Errors
    ///
    /// SQLite fails.
    pub(crate) fn data_version(&self) -> Result<i64, DbError> {
        Ok(self
            .conn
            .query_row("PRAGMA data_version", [], |row| row.get(0))?)
    }

    /// The key a name sorts by: its sort tag, or the name without a leading article.
    fn sort_key<'a>(&self, name: &'a str, sort_name: Option<&'a str>) -> &'a str {
        sort_name.unwrap_or_else(|| without_article(name, &self.articles))
    }

    fn sources_rows(&self) -> Result<Vec<SourceRow>, DbError> {
        let mut statement = self.conn.prepare_cached(
            "SELECT s.id, s.kind, s.name, s.location, s.last_scan_at, s.status, \
               (SELECT count(DISTINCT al.artist_id) FROM tracks t \
                  JOIN albums al ON al.id = t.album_id WHERE t.source_id = s.id), \
               count(DISTINCT t.album_id), count(t.id), \
               coalesce(sum(1 - t.preferred), 0), coalesce(sum(t.size), 0) \
             FROM sources s LEFT JOIN tracks t ON t.source_id = s.id \
             GROUP BY s.id ORDER BY s.priority, s.id",
        )?;
        let mut rows = statement.query([])?;
        let mut sources = Vec::new();
        while let Some(row) = rows.next()? {
            let status: String = row.get(5)?;
            sources.push(SourceRow {
                id: SourceId(row.get(0)?),
                kind: row.get(1)?,
                name: row.get(2)?,
                location: row.get(3)?,
                last_scan: row.get::<_, Option<i64>>(4)?.map(columns::time_from),
                status: columns::status_from(&status)?,
                artist_count: count(row, 6)?,
                album_count: count(row, 7)?,
                track_count: count(row, 8)?,
                hidden_count: count(row, 9)?,
                size: count(row, 10)?,
            });
        }
        Ok(sources)
    }

    fn artist_rows(&self, view: ArtistView, browse: &Browse) -> Result<Vec<ArtistRow>, DbError> {
        let (sql, params) = artists_sql(view, browse);
        let mut statement = self.conn.prepare_cached(&sql)?;
        let mut rows = statement.query(params_from_iter(params))?;
        let mut artists = Vec::new();
        while let Some(row) = rows.next()? {
            let sort_name: Option<String> = row.get(2)?;
            artists.push((
                ArtistRow {
                    id: ArtistId(row.get(0)?),
                    name: row.get(1)?,
                    album_count: count(row, 3)?,
                    track_count: count(row, 4)?,
                    duration: columns::duration_from(row.get(5)?)?,
                },
                sort_name,
            ));
        }
        artists.sort_by_cached_key(|(artist, sort_name)| {
            (
                SortKey::new(self.sort_key(&artist.name, sort_name.as_deref())),
                artist.name.clone(),
                artist.id.0,
            )
        });
        Ok(artists.into_iter().map(|(row, _)| row).collect())
    }

    fn album_rows(&self, scope: ArtistScope, browse: &Browse) -> Result<Vec<AlbumRow>, DbError> {
        let (sql, params) = albums_sql(scope, browse);
        let mut statement = self.conn.prepare_cached(&sql)?;
        let mut rows = statement.query(params_from_iter(params))?;
        let mut albums = Vec::new();
        while let Some(row) = rows.next()? {
            let artist_sort: Option<String> = row.get(2)?;
            let title_sort: Option<String> = row.get(4)?;
            let artist_id: i64 = row.get(8)?;
            albums.push((
                AlbumRow {
                    id: AlbumId(row.get(0)?),
                    artist: row.get(1)?,
                    title: row.get(3)?,
                    edition: row.get(9)?,
                    title_shared: row.get(10)?,
                    year: row.get(5)?,
                    track_count: count(row, 6)?,
                    duration: columns::duration_from(row.get(7)?)?,
                },
                artist_sort,
                title_sort,
                artist_id,
            ));
        }
        let all = scope == ArtistScope::All;
        albums.sort_by_cached_key(|(album, artist_sort, title_sort, artist_id)| {
            let artist = all.then(|| {
                (
                    SortKey::new(self.sort_key(&album.artist, artist_sort.as_deref())),
                    *artist_id,
                )
            });
            (
                artist,
                year_key(album.year),
                SortKey::new(title_sort.as_deref().unwrap_or(&album.title)),
                // Same-titled albums of a year: no edition first (DESIGN.md §3.6, *Editions*).
                album.edition.as_deref().map(SortKey::new),
                album.id.0,
            )
        });
        Ok(albums.into_iter().map(|(row, ..)| row).collect())
    }

    /// The tracks in a set with their album details, sorted.
    fn fetch(&self, set: &TrackSet, browse: &Browse) -> Result<Vec<Fetched>, DbError> {
        let (sql, params) = fetch_sql(set, browse);
        let mut statement = self.conn.prepare_cached(&sql)?;
        let mut rows = statement.query(params_from_iter(params))?;
        let mut fetched = Vec::new();
        while let Some(row) = rows.next()? {
            let at = TRACK_COLUMN_COUNT;
            fetched.push(Fetched {
                track: track_from_row(row)?,
                album: AlbumId(row.get(at)?),
                album_title: row.get(at + 1)?,
                album_sort: row.get(at + 2)?,
                album_year: row.get(at + 3)?,
                album_artist: row.get(at + 4)?,
                alternates: row.get(at + 5)?,
                album_edition: row.get(at + 6)?,
                title_shared: false,
            });
        }
        // Before sorting: a track's disc counts once its album is known to have several.
        self.fill_album_facts(&mut fetched)?;
        match set {
            // Within one album, the album parts of the key are all the same.
            TrackSet::Album { .. } | TrackSet::AllAlbums(_) => {
                fetched.sort_by_cached_key(Fetched::order);
            }
            TrackSet::Tracks(ids) => {
                let order: HashMap<i64, usize> =
                    (0..).zip(ids).map(|(index, id)| (id.0, index)).collect();
                fetched.sort_by_key(|f| f.track.id.and_then(|id| order.get(&id.0).copied()));
            }
        }
        self.fill_credits(&mut fetched)?;
        Ok(fetched)
    }

    /// Fills in each track's album facts, worked out once per album: whether the album has
    /// several discs, and whether another album of its artist has its title.
    fn fill_album_facts(&self, fetched: &mut [Fetched]) -> Result<(), DbError> {
        let albums: BTreeSet<i64> = fetched.iter().map(|f| f.album.0).collect();
        if albums.is_empty() {
            return Ok(());
        }
        let list = albums.iter().map(i64::to_string).collect::<Vec<_>>();
        let mut statement = self.conn.prepare_cached(&format!(
            "SELECT al.id, EXISTS (SELECT 1 FROM tracks d WHERE d.album_id = al.id \
               AND (d.disc_no > 1 OR d.disc_total > 1)), {TITLE_SHARED} \
             FROM albums al WHERE al.id IN (SELECT value FROM json_each(?1))"
        ))?;
        let facts = statement
            .query_map([format!("[{}]", list.join(","))], |row| {
                Ok((row.get::<_, i64>(0)?, (row.get(1)?, row.get(2)?)))
            })?
            .collect::<Result<HashMap<i64, (bool, bool)>, _>>()?;
        for f in fetched {
            let (multi_disc, title_shared) = facts.get(&f.album.0).copied().unwrap_or_default();
            f.track.multi_disc = multi_disc;
            f.track.title_shared = title_shared;
            f.title_shared = title_shared;
        }
        Ok(())
    }

    /// Fills each track's credited artists from `track_artists`.
    fn fill_credits(&self, fetched: &mut [Fetched]) -> Result<(), DbError> {
        let mut credits = credits(
            &self.conn,
            fetched.iter().filter_map(|f| f.track.id.map(|id| id.0)),
        )?;
        for f in fetched {
            if let Some(names) = f.track.id.and_then(|id| credits.remove(&id.0)) {
                f.track.artists = names;
            }
        }
        Ok(())
    }

    /// The library track at `locator`, and the one to play instead when it's a hidden copy:
    /// the preferred copy of its group.
    pub(crate) fn track_at(&self, locator: &str) -> Result<Option<(TrackId, TrackId)>, DbError> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT id, CASE WHEN preferred = 0 THEN coalesce(copy_group, id) ELSE id END \
                 FROM tracks WHERE locator = ?1",
            )?
            .query_row([locator], |row| {
                Ok((TrackId(row.get(0)?), TrackId(row.get(1)?)))
            })
            .optional()?)
    }

    /// The size and mtime recorded for the file at `locator`.
    fn state_of(&self, locator: &Locator) -> Result<Option<ChangeToken>, DbError> {
        let Some(locator) = locator.as_path().and_then(Path::to_str) else {
            return Ok(None);
        };
        Ok(self
            .conn
            .prepare_cached("SELECT size, mtime FROM tracks WHERE locator = ?1")?
            .query_row([locator], |row| {
                let size: i64 = row.get(0)?;
                Ok(ChangeToken {
                    size: size.unsigned_abs(),
                    modified: columns::time_from(row.get(1)?),
                })
            })
            .optional()?)
    }

    /// Every row of `playlists`, in the order they were added.
    pub(crate) fn playlists(&self) -> Result<Vec<PlaylistRow>, DbError> {
        Ok(self
            .conn
            .prepare_cached("SELECT id, kind, path, name FROM playlists ORDER BY id")?
            .query_map([], playlist_row)?
            .collect::<Result<_, _>>()?)
    }

    /// The row of `playlists` with this id.
    pub(crate) fn playlist(&self, id: PlaylistId) -> Result<Option<PlaylistRow>, DbError> {
        Ok(self
            .conn
            .prepare_cached("SELECT id, kind, path, name FROM playlists WHERE id = ?1")?
            .query_row([id.0], playlist_row)
            .optional()?)
    }

    fn history(&self) -> Result<Vec<String>, DbError> {
        Ok(self
            .conn
            .prepare_cached("SELECT query FROM filter_history ORDER BY used_at DESC, id DESC")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?)
    }

    /// The tracks' files with their copies, and whether each track's source kind writes tags.
    fn reach(&self, tracks: &[TrackId]) -> Result<EditReach, DbError> {
        let ids = crate::write::id_list(tracks);
        let files: i64 = self
            .conn
            .prepare_cached(
                "SELECT count(*) FROM tracks WHERE id IN (SELECT value FROM json_each(?1)) \
                 OR copy_group IN (SELECT copy_group FROM tracks \
                   WHERE id IN (SELECT value FROM json_each(?1)) AND copy_group IS NOT NULL)",
            )?
            .query_row([&ids], |row| row.get(0))?;
        Ok(EditReach {
            files: usize::try_from(files).unwrap_or(0),
            writable: self.writable(tracks)?,
        })
    }

    /// `tracks` and every other copy of each, in id order.
    fn copies(&self, tracks: &[TrackId]) -> Result<Vec<Track>, DbError> {
        let ids: Vec<TrackId> = self
            .conn
            .prepare_cached(
                "SELECT id FROM tracks WHERE id IN (SELECT value FROM json_each(?1)) \
                 OR copy_group IN (SELECT copy_group FROM tracks \
                   WHERE id IN (SELECT value FROM json_each(?1)) AND copy_group IS NOT NULL) \
                 ORDER BY id",
            )?
            .query_map([crate::write::id_list(tracks)], |row| {
                row.get(0).map(TrackId)
            })?
            .collect::<Result<_, _>>()?;
        let fetched = self.fetch(&TrackSet::Tracks(ids), &Browse::default())?;
        Ok(fetched.into_iter().map(|fetched| fetched.track).collect())
    }

    /// Whether every one of `tracks`' sources can write tags; `false` for none.
    fn writable(&self, tracks: &[TrackId]) -> Result<bool, DbError> {
        let ids = crate::write::id_list(tracks);
        let sources: Vec<(String, String)> = self
            .conn
            .prepare_cached(
                "SELECT DISTINCT s.kind, s.location FROM tracks t \
                 JOIN sources s ON s.id = t.source_id \
                 WHERE t.id IN (SELECT value FROM json_each(?1))",
            )?
            .query_map([&ids], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(!sources.is_empty()
            && sources.iter().all(|(kind, location)| {
                crate::sources::provider(kind, location)
                    .is_some_and(|provider| provider.info().capabilities.can_write_tags)
            }))
    }

    /// What renaming `artist` would change: its tracks whose tags name it.
    fn usage(&self, artist: ArtistId) -> Result<ArtistUsage, DbError> {
        let Some((key, tracks)) = crate::write::artist_tracks(&self.conn, artist)? else {
            return Ok(ArtistUsage::default());
        };
        let naming: Vec<TrackId> = self
            .fetch(&TrackSet::Tracks(tracks), &Browse::default())?
            .into_iter()
            .filter(|fetched| crate::edit::names(&fetched.track, &key))
            .filter_map(|fetched| fetched.track.id)
            .collect();
        let tracks: i64 = self
            .conn
            .prepare_cached(
                "SELECT count(DISTINCT coalesce(copy_group, id)) FROM tracks \
                 WHERE id IN (SELECT value FROM json_each(?1))",
            )?
            .query_row([crate::write::id_list(&naming)], |row| row.get(0))?;
        Ok(ArtistUsage {
            tracks: usize::try_from(tracks).unwrap_or(0),
            files: naming.len(),
            writable: self.writable(&naming)?,
        })
    }

    /// The artist whose key is `name`'s.
    fn named(&self, name: &str) -> Result<Option<ArtistNamed>, DbError> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT a.id, a.name, (SELECT count(*) FROM albums al WHERE al.artist_id = a.id) \
                 FROM artists a WHERE a.key = ?1",
            )?
            .query_row([normalize(name)], |row| {
                Ok(ArtistNamed {
                    id: ArtistId(row.get(0)?),
                    name: row.get(1)?,
                    albums: usize::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
                })
            })
            .optional()?)
    }

    fn located(&self, track: TrackId) -> Result<Option<Located>, DbError> {
        let found = self
            .conn
            .prepare_cached(
                "SELECT al.artist_id, al.id FROM tracks t JOIN albums al ON al.id = t.album_id \
                 WHERE t.id = ?1",
            )?
            .query_row([track.0], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        let Some((album_artist, album)) = found else {
            return Ok(None);
        };
        let artists = self
            .conn
            .prepare_cached(
                "SELECT artist_id FROM track_artists WHERE track_id = ?1 ORDER BY position",
            )?
            .query_map([track.0], |row| row.get(0).map(ArtistId))?
            .collect::<Result<_, _>>()?;
        Ok(Some(Located {
            album_artist: ArtistId(album_artist),
            album: AlbumId(album),
            artists,
        }))
    }

    fn totals_of(
        &self,
        view: ArtistView,
        scope: ArtistScope,
        browse: &Browse,
    ) -> Result<Totals, DbError> {
        let (sql, params) = totals_sql(view, scope, browse);
        let mut statement = self.conn.prepare_cached(&sql)?;
        Ok(statement.query_row(params_from_iter(params), |row| {
            Ok(Totals {
                artists: count(row, 0)?,
                albums: count(row, 1)?,
                tracks: count(row, 2)?,
                duration: Duration::from_millis(count(row, 3)?),
            })
        })?)
    }
}

impl LibraryRead for ReadConn {
    fn sources(&self) -> Result<Vec<SourceRow>, LibraryError> {
        self.sources_rows().map_err(LibraryError::new)
    }

    fn artists(&self, view: ArtistView, browse: &Browse) -> Result<Vec<ArtistRow>, LibraryError> {
        timed("artists", || {
            self.artist_rows(view, browse).map_err(LibraryError::new)
        })
    }

    fn albums(&self, scope: ArtistScope, browse: &Browse) -> Result<Vec<AlbumRow>, LibraryError> {
        timed("albums", || {
            self.album_rows(scope, browse).map_err(LibraryError::new)
        })
    }

    fn track_rows(&self, set: &TrackSet, browse: &Browse) -> Result<Vec<TrackRow>, LibraryError> {
        timed("track rows", || {
            let fetched = self.fetch(set, browse).map_err(LibraryError::new)?;
            Ok(fetched.into_iter().map(Fetched::into_row).collect())
        })
    }

    fn tracks(&self, set: &TrackSet, browse: &Browse) -> Result<Vec<Track>, LibraryError> {
        timed("tracks", || {
            let fetched = self.fetch(set, browse).map_err(LibraryError::new)?;
            Ok(fetched.into_iter().map(|f| f.track).collect())
        })
    }

    fn locate(&self, track: TrackId) -> Result<Option<Located>, LibraryError> {
        self.located(track).map_err(LibraryError::new)
    }

    fn file_state(&self, locator: &Locator) -> Result<Option<ChangeToken>, LibraryError> {
        self.state_of(locator).map_err(LibraryError::new)
    }

    fn filter_history(&self) -> Result<Vec<String>, LibraryError> {
        self.history().map_err(LibraryError::new)
    }

    fn edit_reach(&self, tracks: &[TrackId]) -> Result<EditReach, LibraryError> {
        self.reach(tracks).map_err(LibraryError::new)
    }

    fn with_copies(&self, tracks: &[TrackId]) -> Result<Vec<Track>, LibraryError> {
        self.copies(tracks).map_err(LibraryError::new)
    }

    fn artist_usage(&self, artist: ArtistId) -> Result<ArtistUsage, LibraryError> {
        self.usage(artist).map_err(LibraryError::new)
    }

    fn artist_named(&self, name: &str) -> Result<Option<ArtistNamed>, LibraryError> {
        self.named(name).map_err(LibraryError::new)
    }

    fn totals(
        &self,
        view: ArtistView,
        scope: ArtistScope,
        browse: &Browse,
    ) -> Result<Totals, LibraryError> {
        timed("totals", || {
            self.totals_of(view, scope, browse)
                .map_err(LibraryError::new)
        })
    }
}

/// Runs a Library query, logging how long it took under `sap_timing` when frame timings are on
/// (DESIGN.md §7.7). The queries run on the UI thread, so their time is part of a frame's.
fn timed<T>(query: &'static str, run: impl FnOnce() -> T) -> T {
    if !tracing::enabled!(target: "sap_timing", tracing::Level::DEBUG) {
        return run();
    }
    let start = Instant::now();
    let result = run();
    tracing::debug!(
        target: "sap_timing",
        query,
        micros = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX),
        "library query"
    );
    result
}

/// A track with what the Tracks pane shows about its album.
struct Fetched {
    track: Track,
    album: AlbumId,
    album_title: String,
    album_sort: Option<String>,
    album_year: Option<i32>,
    album_artist: String,
    alternates: u32,
    album_edition: Option<String>,
    title_shared: bool,
}

/// How *All albums* sorts: album year (unknown last), album, disc (a missing one is disc 1),
/// track number (unnumbered last), then title.
type TrackOrder = (
    (bool, Option<i32>),
    SortKey,
    i64,
    u32,
    (bool, Option<u32>),
    SortKey,
    Option<TrackId>,
);

impl Fetched {
    fn order(&self) -> TrackOrder {
        let track = &self.track;
        (
            year_key(self.album_year),
            SortKey::new(self.album_sort.as_deref().unwrap_or(&self.album_title)),
            self.album.0,
            track.disc(),
            (track.track_no.is_none(), track.track_no),
            SortKey::new(&track.display_title()),
            track.id,
        )
    }

    fn into_row(self) -> TrackRow {
        let track = self.track;
        // Shown only when it differs from the album artist.
        let artist = track
            .artist
            .clone()
            .filter(|artist| normalize(artist) != normalize(&self.album_artist));
        TrackRow {
            id: track.id.unwrap_or(TrackId(0)),
            title: track.display_title().into_owned(),
            artist,
            album: self.album_title,
            edition: self.album_edition,
            title_shared: self.title_shared,
            album_year: self.album_year.or(track.year),
            year: track.year,
            genres: track.genres,
            disc_no: track.disc_no,
            multi_disc: track.multi_disc,
            track_no: track.track_no,
            duration: track.duration,
            audio: track.audio,
            alternates: self.alternates,
        }
    }
}

/// Sorts years ascending, unknown years last.
/// A row of `playlists` (DESIGN.md §4.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlaylistRow {
    pub(crate) id: PlaylistId,
    /// What it's made of: [`PLAYLIST_M3U`] or [`PLAYLIST_FILTER`] (see [`playlist_kind`]).
    pub(crate) kind: String,
    /// Its file, for a playlist made of one.
    pub(crate) path: Option<PathBuf>,
    /// Its own name, for a kind that has no file.
    pub(crate) name: Option<String>,
}

/// The kind of playlist that's an M3U file.
pub(crate) const PLAYLIST_M3U: &str = "m3u";

/// The kind of playlist that's a `.flt` file of filters.
pub(crate) const PLAYLIST_FILTER: &str = "filter";

/// The kind a row's `kind` names, if sap knows it.
pub(crate) fn playlist_kind(kind: &str) -> Option<PlaylistKind> {
    match kind {
        PLAYLIST_M3U => Some(PlaylistKind::M3u),
        PLAYLIST_FILTER => Some(PlaylistKind::Filter),
        _ => None,
    }
}

/// The `kind` a row of that kind has.
pub(crate) fn playlist_kind_text(kind: PlaylistKind) -> &'static str {
    match kind {
        PlaylistKind::M3u => PLAYLIST_M3U,
        PlaylistKind::Filter => PLAYLIST_FILTER,
    }
}

fn playlist_row(row: &Row<'_>) -> rusqlite::Result<PlaylistRow> {
    Ok(PlaylistRow {
        id: PlaylistId(row.get(0)?),
        kind: row.get(1)?,
        path: row.get::<_, Option<String>>(2)?.map(PathBuf::from),
        name: row.get(3)?,
    })
}

fn year_key(year: Option<i32>) -> (bool, Option<i32>) {
    (year.is_none(), year)
}

/// Only preferred copies, unless every copy is wanted.
fn preferred(browse: &Browse) -> &'static str {
    if browse.all_copies {
        "1"
    } else {
        "t.preferred = 1"
    }
}

/// The condition every Library query applies to `tracks t`: preferred copies and the filter.
fn browse_condition(browse: &Browse) -> (String, Vec<Value>) {
    let filter = SqlQuery::new(&browse.filter);
    (
        format!("{} AND ({})", preferred(browse), filter.condition),
        filter.params,
    )
}

/// The condition on `t` (tracks) and `al` (albums) for an Artists entry.
fn scope_condition(scope: ArtistScope) -> (String, Vec<Value>) {
    match scope {
        ArtistScope::All => ("1".to_owned(), Vec::new()),
        ArtistScope::AlbumArtist(id) => ("al.artist_id = ?".to_owned(), vec![Value::Integer(id.0)]),
        ArtistScope::TrackArtist(id) => (
            "EXISTS (SELECT 1 FROM track_artists ta \
             WHERE ta.track_id = t.id AND ta.artist_id = ?)"
                .to_owned(),
            vec![Value::Integer(id.0)],
        ),
    }
}

/// The Artists pane's query and its parameters.
fn artists_sql(view: ArtistView, browse: &Browse) -> (String, Vec<Value>) {
    let sql = match view {
        ArtistView::Album => {
            "SELECT ar.id, ar.name, ar.sort_name, count(DISTINCT al.id), count(t.id), \
               coalesce(sum(t.duration_ms), 0) \
             FROM artists ar JOIN albums al ON al.artist_id = ar.id \
             JOIN tracks t ON t.album_id = al.id"
        }
        ArtistView::Track => {
            "SELECT ar.id, ar.name, ar.sort_name, count(DISTINCT t.album_id), \
               count(DISTINCT t.id), coalesce(sum(t.duration_ms), 0) \
             FROM artists ar JOIN track_artists ta ON ta.artist_id = ar.id \
             JOIN tracks t ON t.id = ta.track_id"
        }
    };
    let (browsed, params) = browse_condition(browse);
    let sql = format!("{sql} WHERE {browsed} GROUP BY ar.id");
    (sql, params)
}

/// The Albums pane's query for an Artists entry, and its parameters.
fn albums_sql(scope: ArtistScope, browse: &Browse) -> (String, Vec<Value>) {
    let (condition, params) = scope_condition(scope);
    let (browsed, mut browse_params) = browse_condition(browse);
    let sql = format!(
        "SELECT al.id, ar.name, ar.sort_name, al.title, al.sort_title, al.year, \
           count(t.id), coalesce(sum(t.duration_ms), 0), ar.id, al.edition, {TITLE_SHARED} \
         FROM albums al JOIN artists ar ON ar.id = al.artist_id \
         JOIN tracks t ON t.album_id = al.id \
         WHERE {browsed} AND {condition} GROUP BY al.id"
    );
    browse_params.extend(params);
    (sql, browse_params)
}

/// The totals query for an Artists entry, and its parameters.
fn totals_sql(view: ArtistView, scope: ArtistScope, browse: &Browse) -> (String, Vec<Value>) {
    let (condition, scope_params) = scope_condition(scope);
    let (browsed, mut params) = browse_condition(browse);
    params.extend(scope_params);
    let filter = format!(
        "FROM tracks t JOIN albums al ON al.id = t.album_id WHERE {browsed} AND {condition}"
    );
    let artists = match view {
        ArtistView::Album => "count(DISTINCT al.artist_id)".to_owned(),
        ArtistView::Track => format!(
            "(SELECT count(DISTINCT ta.artist_id) FROM track_artists ta \
             WHERE ta.track_id IN (SELECT t.id {filter}))"
        ),
    };
    let sql = format!(
        "SELECT {artists}, count(DISTINCT t.album_id), count(*), \
           coalesce(sum(t.duration_ms), 0) {filter}"
    );
    // The track-artist count repeats the condition's parameters.
    let repeat = if view == ArtistView::Track { 2 } else { 1 };
    let params = std::iter::repeat_n(params, repeat).flatten().collect();
    (sql, params)
}

/// The query for a set of tracks with their album details, and its parameters.
fn fetch_sql(set: &TrackSet, browse: &Browse) -> (String, Vec<Value>) {
    let (condition, params) = match set {
        TrackSet::Album { album, artist } => {
            let (condition, mut params) = scope_condition(*artist);
            let (browsed, browse_params) = browse_condition(browse);
            params.insert(0, Value::Integer(album.0));
            params.extend(browse_params);
            (
                format!("t.album_id = ? AND {condition} AND {browsed}"),
                params,
            )
        }
        TrackSet::AllAlbums(scope) => {
            let (condition, mut params) = scope_condition(*scope);
            let (browsed, browse_params) = browse_condition(browse);
            params.extend(browse_params);
            (format!("{condition} AND {browsed}"), params)
        }
        TrackSet::Tracks(ids) => {
            let list = ids.iter().map(|id| id.0.to_string()).collect::<Vec<_>>();
            (
                "t.id IN (SELECT value FROM json_each(?))".to_owned(),
                vec![Value::Text(format!("[{}]", list.join(",")))],
            )
        }
    };
    let sql = format!(
        "SELECT {TRACK_COLUMNS_WITHOUT_FACTS}, al.id, al.title, al.sort_title, al.year, ar.name, \
           CASE WHEN t.preferred = 1 AND t.copy_group IS NOT NULL THEN \
             (SELECT count(*) FROM tracks o \
              WHERE o.copy_group = t.copy_group AND o.preferred = 0) \
           ELSE 0 END, al.edition \
         FROM tracks t JOIN albums al ON al.id = t.album_id \
         JOIN artists ar ON ar.id = al.artist_id \
         WHERE {condition}"
    );
    (sql, params)
}

/// A count column, which SQLite returns as a signed integer.
fn count(row: &Row<'_>, index: usize) -> rusqlite::Result<u64> {
    Ok(row.get::<_, i64>(index)?.unsigned_abs())
}

/// Each track's credited artists, in tag order, by track id.
pub(crate) fn credits(
    conn: &Connection,
    ids: impl Iterator<Item = i64>,
) -> Result<HashMap<i64, Vec<String>>, DbError> {
    let ids: Vec<String> = ids.map(|id| id.to_string()).collect();
    let mut statement = conn.prepare_cached(
        "SELECT ta.track_id, ar.name FROM track_artists ta \
         JOIN artists ar ON ar.id = ta.artist_id \
         WHERE ta.track_id IN (SELECT value FROM json_each(?1)) \
         ORDER BY ta.track_id, ta.position",
    )?;
    let mut rows = statement.query([format!("[{}]", ids.join(","))])?;
    let mut credits: HashMap<i64, Vec<String>> = HashMap::new();
    while let Some(row) = rows.next()? {
        credits.entry(row.get(0)?).or_default().push(row.get(1)?);
    }
    Ok(credits)
}

/// Whether another album of `al`'s artist has its title (DESIGN.md §3.6, *Editions*), on the
/// `albums (artist_id, title_key)` index.
const TITLE_SHARED: &str = "EXISTS (SELECT 1 FROM albums ts \
    WHERE ts.artist_id = al.artist_id AND ts.title_key = al.title_key AND ts.id <> al.id)";

/// The track's own columns, which every track query reads first.
macro_rules! track_fields {
    () => {
        "t.id, t.locator, t.title, t.artist, t.album_artist, t.album, \
         t.genre, t.year, t.track_no, t.track_total, t.disc_no, t.disc_total, t.compilation, \
         t.sort_artist, t.sort_album_artist, t.sort_album, t.sort_title, t.duration_ms, t.codec, \
         t.bitrate_mode, t.bitrate_kbps, t.sample_rate, t.bit_depth, t.channels, t.rg_track_gain, \
         t.rg_album_gain, t.recording_id, t.mb_release_id, t.mb_release_group_id, \
         t.rg_track_peak, t.rg_album_peak, t.edition"
    };
}

/// The `tracks` columns [`track_from_row`] reads, in order, for a query aliasing `tracks` as `t`,
/// then whether its album has more than one disc, and whether another album of the album's
/// artist has its title.
pub(crate) const TRACK_COLUMNS: &str = concat!(
    track_fields!(),
    ", EXISTS (SELECT 1 FROM tracks d WHERE d.album_id = t.album_id \
     AND (d.disc_no > 1 OR d.disc_total > 1)), EXISTS (SELECT 1 FROM albums ta \
     JOIN albums ts ON ts.artist_id = ta.artist_id AND ts.title_key = ta.title_key \
     AND ts.id <> ta.id WHERE ta.id = t.album_id)"
);

/// [`TRACK_COLUMNS`] with the album's two facts left `0`, for a query of many tracks, which
/// works them out once per album instead ([`ReadConn::fill_album_facts`]): per track, the
/// multi-disc test reads every track of a one-disc album, again for each of them (step 46c, F2).
const TRACK_COLUMNS_WITHOUT_FACTS: &str = concat!(track_fields!(), ", 0, 0");

/// How many columns [`TRACK_COLUMNS`] has.
pub(crate) const TRACK_COLUMN_COUNT: usize = 34;

/// A track from the first [`TRACK_COLUMN_COUNT`] columns of `row`. Its credited artists are
/// filled in separately.
pub(crate) fn track_from_row(row: &Row<'_>) -> Result<Track, DbError> {
    let codec: String = row.get(18)?;
    let bitrate_mode: String = row.get(19)?;
    let channels: Option<String> = row.get(23)?;
    let locator: String = row.get(1)?;
    Ok(Track {
        id: Some(TrackId(row.get(0)?)),
        locator: Locator::File(PathBuf::from(locator)),
        title: row.get(2)?,
        artist: row.get(3)?,
        artists: Vec::new(),
        album_artist: row.get(4)?,
        album: row.get(5)?,
        edition: row.get(31)?,
        genres: columns::genres_from(row.get::<_, Option<String>>(6)?.as_deref()),
        year: row.get(7)?,
        track_no: row.get(8)?,
        track_total: row.get(9)?,
        disc_no: row.get(10)?,
        disc_total: row.get(11)?,
        multi_disc: row.get(32)?,
        title_shared: row.get(33)?,
        compilation: row.get(12)?,
        sort_artist: row.get(13)?,
        sort_album_artist: row.get(14)?,
        sort_album: row.get(15)?,
        sort_title: row.get(16)?,
        duration: row
            .get::<_, Option<i64>>(17)?
            .map(columns::duration_from)
            .transpose()?,
        audio: AudioProperties {
            codec: columns::codec_from(&codec)?,
            bitrate_mode: columns::bitrate_mode_from(&bitrate_mode)?,
            bitrate_kbps: row.get(20)?,
            sample_rate: row.get(21)?,
            bit_depth: row.get(22)?,
            channels: channels
                .as_deref()
                .map(columns::channels_from)
                .transpose()?,
        },
        replay_gain: ReplayGain {
            track: row.get(24)?,
            album: row.get(25)?,
            track_peak: row.get(29)?,
            album_peak: row.get(30)?,
        },
        musicbrainz: MusicBrainzIds {
            recording: row.get(26)?,
            release: row.get(27)?,
            release_group: row.get(28)?,
        },
    })
}

#[cfg(test)]
mod tests;
