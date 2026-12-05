// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Reading the library: the rows behind the Library panes and Sources view, and the tracks behind
//! a selection (DESIGN.md §3.6, §4.4).

use std::error::Error;
use std::time::Duration;

use super::ChangeToken;
use crate::filter::Query;
use crate::model::{
    AlbumId, AlbumRow, ArtistId, ArtistRow, Locator, SourceRow, Track, TrackId, TrackRow,
};

/// Why the library couldn't be read.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct LibraryError(Box<dyn Error + Send + Sync>);

impl LibraryError {
    /// Wraps the underlying error.
    pub fn new(error: impl Error + Send + Sync + 'static) -> Self {
        Self(Box::new(error))
    }
}

/// What the Artists pane lists (`library.artists`, toggled with `t`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ArtistView {
    /// Album artists: each album under exactly one artist.
    #[default]
    Album,
    /// Everyone credited on a track, guests and compilation contributors included.
    Track,
}

/// The highlighted entry of the Artists pane, which scopes the panes to its right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArtistScope {
    /// *All artists*.
    All,
    /// An album artist: their albums.
    AlbumArtist(ArtistId),
    /// A track artist: the albums they're credited on, narrowed to their tracks.
    TrackArtist(ArtistId),
}

/// A set of tracks: what the Tracks pane shows, and what a play or enqueue adds.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TrackSet {
    /// An album's tracks in disc and track order, narrowed to a track artist's under
    /// [`ArtistScope::TrackArtist`].
    Album {
        /// The album.
        album: AlbumId,
        /// The Artists pane's entry.
        artist: ArtistScope,
    },
    /// *All albums*: every track in scope, by album year, album, disc and track.
    AllAlbums(ArtistScope),
    /// These tracks, in this order, whether preferred or not.
    Tracks(Vec<TrackId>),
}

/// Options that apply to every query.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Browse {
    /// Every copy of a duplicate track rather than only the preferred one
    /// (`library.duplicates = "all"`).
    pub all_copies: bool,
    /// The filter bar's query; empty matches everything. It narrows the artists, albums, tracks
    /// and totals alike, but not an explicit [`TrackSet::Tracks`].
    pub filter: Query,
}

/// Totals for a scope: the filter bar's summary and the *All* entries.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Totals {
    /// Artists in the view.
    pub artists: u64,
    /// Albums.
    pub albums: u64,
    /// Tracks.
    pub tracks: u64,
    /// The tracks' total length.
    pub duration: Duration,
}

impl Totals {
    /// The *All* totals of the album-artist view, added up from its artist rows: there each
    /// album, and so each track, is under one artist (DESIGN.md §7.7, step 46c's F3). Not for
    /// the track-artist view, where a track counts under each of its artists.
    #[must_use]
    pub fn of_album_artists(rows: &[ArtistRow]) -> Self {
        Self {
            artists: rows.len() as u64,
            albums: rows.iter().map(|row| row.album_count).sum(),
            tracks: rows.iter().map(|row| row.track_count).sum(),
            duration: rows.iter().map(|row| row.duration).sum(),
        }
    }
}

/// Where a track is in the Library, for revealing it (`c`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Located {
    /// The artist its album is under.
    pub album_artist: ArtistId,
    /// Its album.
    pub album: AlbumId,
    /// The artists credited on it, in tag order, for the track-artist view.
    pub artists: Vec<ArtistId>,
}

/// What editing tracks' tags would write (DESIGN.md §3.6a).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EditReach {
    /// The files: the tracks and their other copies.
    pub files: usize,
    /// Whether every track's source can write tags.
    pub writable: bool,
}

/// What renaming an artist would change (DESIGN.md §3.6a).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ArtistUsage {
    /// The tracks with the name as a whole tag value (album artist, artist or credit), each
    /// track's copies counted once. None for an artist no tag names: a made-up *Various
    /// Artists*, or the artist of tracks without one.
    pub tracks: usize,
    /// Their files, copies included.
    pub files: usize,
    /// Whether every one of those files' sources can write tags.
    pub writable: bool,
}

/// An artist the library has, found by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistNamed {
    /// The artist.
    pub id: ArtistId,
    /// Its name, as the library shows it.
    pub name: String,
    /// The albums under it.
    pub albums: usize,
}

/// Reads the library. Implemented by `sap-library` over a read-only database connection, and
/// faked in tests. Every list comes back sorted for display.
pub trait LibraryRead {
    /// The sources, in their configured order.
    ///
    /// # Errors
    ///
    /// The library can't be read.
    fn sources(&self) -> Result<Vec<SourceRow>, LibraryError>;

    /// The Artists pane: artists with at least one track, by sort name.
    ///
    /// # Errors
    ///
    /// The library can't be read.
    fn artists(&self, view: ArtistView, browse: &Browse) -> Result<Vec<ArtistRow>, LibraryError>;

    /// The Albums pane for an Artists entry: by year, or by album artist and then year under
    /// *All artists*.
    ///
    /// # Errors
    ///
    /// The library can't be read.
    fn albums(&self, scope: ArtistScope, browse: &Browse) -> Result<Vec<AlbumRow>, LibraryError>;

    /// The Tracks pane's rows for a set.
    ///
    /// # Errors
    ///
    /// The library can't be read.
    fn track_rows(&self, set: &TrackSet, browse: &Browse) -> Result<Vec<TrackRow>, LibraryError>;

    /// The full tracks in a set, in the same order as [`LibraryRead::track_rows`], for the queue.
    ///
    /// # Errors
    ///
    /// The library can't be read.
    fn tracks(&self, set: &TrackSet, browse: &Browse) -> Result<Vec<Track>, LibraryError>;

    /// Where `track` is, or `None` if it isn't in the library.
    ///
    /// # Errors
    ///
    /// The library can't be read.
    fn locate(&self, track: TrackId) -> Result<Option<Located>, LibraryError>;

    /// The size and modified time the library recorded for the file at `locator`, or `None`
    /// when the library doesn't have it: whether a file changed since the last scan (File
    /// info, DESIGN.md §3.6c).
    ///
    /// # Errors
    ///
    /// The library can't be read.
    fn file_state(&self, locator: &Locator) -> Result<Option<ChangeToken>, LibraryError>;

    /// The filters the Library used, newest first (DESIGN.md §3.6).
    ///
    /// # Errors
    ///
    /// The library can't be read.
    fn filter_history(&self) -> Result<Vec<String>, LibraryError>;

    /// What editing `tracks`' tags would write: their files with their copies, and whether
    /// their sources can write tags. Tracks the library doesn't have count for nothing.
    ///
    /// # Errors
    ///
    /// The library can't be read.
    fn edit_reach(&self, tracks: &[TrackId]) -> Result<EditReach, LibraryError>;

    /// `tracks` and every other copy of each (DESIGN.md §3.10), each once, as an edit reaches
    /// them: what a track or album command runs on (§3.6b). Tracks the library doesn't have
    /// are left out.
    ///
    /// # Errors
    ///
    /// The library can't be read.
    fn with_copies(&self, tracks: &[TrackId]) -> Result<Vec<Track>, LibraryError>;

    /// What renaming `artist` would change: the tracks naming it in a tag, and whether their
    /// sources can write tags. Nothing for an artist the library doesn't have.
    ///
    /// # Errors
    ///
    /// The library can't be read.
    fn artist_usage(&self, artist: ArtistId) -> Result<ArtistUsage, LibraryError>;

    /// The artist called `name`, as the library groups names (case, spacing and typographic
    /// quotes folded).
    ///
    /// # Errors
    ///
    /// The library can't be read.
    fn artist_named(&self, name: &str) -> Result<Option<ArtistNamed>, LibraryError>;

    /// Totals for an Artists entry, counting artists as `view` does.
    ///
    /// # Errors
    ///
    /// The library can't be read.
    fn totals(
        &self,
        view: ArtistView,
        scope: ArtistScope,
        browse: &Browse,
    ) -> Result<Totals, LibraryError>;
}
