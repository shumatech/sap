// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Artwork keys, and the list rows the views show: projections of the library with counts.
//!
//! Counts come from aggregate queries over the current filter (DESIGN.md §4.7), so they always
//! agree with the filter bar. The fields follow the entry styles in §3.6 and §3.9; `sap-library`'s
//! `ReadConn` fills them.

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::audio::AudioProperties;
use super::ids::{AlbumId, ArtistId, PlaylistId, SourceId, TrackId};
use super::track::{Locator, with_edition};
use crate::filter::ParseError;

/// Which artwork to show.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ArtKey {
    /// An album's cover.
    Album(AlbumId),
    /// An artist's image.
    Artist(ArtistId),
    /// The cover of a file outside the library: its directory image or embedded art.
    File(Locator),
    /// The picture embedded in a file, and nothing else: no directory image, no built-in one
    /// (File info, DESIGN.md §3.6c).
    Embedded(Locator),
    /// One of the built-in images.
    Generic(GenericArt),
}

/// The built-in images.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GenericArt {
    /// An album without art.
    Album,
    /// An artist without an image.
    Artist,
    /// The stacked image of the *All artists* and *All albums* entries.
    Stack,
}

/// A row in the Artists pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistRow {
    /// The artist.
    pub id: ArtistId,
    /// The name to show.
    pub name: String,
    /// Albums matching the filter.
    pub album_count: u64,
    /// Tracks matching the filter.
    pub track_count: u64,
    /// Those tracks' total length.
    pub duration: Duration,
}

/// A row in the Albums pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumRow {
    /// The album.
    pub id: AlbumId,
    /// The album artist's name.
    pub artist: String,
    /// The title.
    pub title: String,
    /// The edition (DESIGN.md §3.6, *Editions*).
    pub edition: Option<String>,
    /// Whether another album of the artist has the same title, so the edition tells them apart.
    pub title_shared: bool,
    /// The year.
    pub year: Option<i32>,
    /// Tracks matching the filter.
    pub track_count: u64,
    /// The total length of those tracks.
    pub duration: Duration,
}

/// A row in the Tracks pane: the preferred copy of a track (DESIGN.md §3.10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackRow {
    /// The preferred copy.
    pub id: TrackId,
    /// The title to show.
    pub title: String,
    /// The track artist, when it differs from the album artist.
    pub artist: Option<String>,
    /// The album, with its year, shown under *All albums*.
    pub album: String,
    /// The album's edition.
    pub edition: Option<String>,
    /// Whether another album of the album's artist has its title
    /// ([`AlbumRow::title_shared`]).
    pub title_shared: bool,
    /// The album's year, shown with it under *All albums*; the track's when the album has none.
    pub album_year: Option<i32>,
    /// The track's own year, which can be older than the album's (a greatest-hits album, a
    /// reissue). `None` when its tags have none: the album's isn't put in its place.
    pub year: Option<i32>,
    /// The genres, in tag order.
    pub genres: Vec<String>,
    /// The disc number.
    pub disc_no: Option<u32>,
    /// Whether the album has more than one disc ([`Track::multi_disc`](super::Track::multi_disc)).
    pub multi_disc: bool,
    /// The track number.
    pub track_no: Option<u32>,
    /// The length.
    pub duration: Option<Duration>,
    /// The preferred copy's encoding.
    pub audio: AudioProperties,
    /// How many lower-quality copies are hidden behind it (`+1 copy`).
    pub alternates: u32,
}

impl AlbumRow {
    /// The title as shown: with the edition when `show_editions` is set or the title is shared
    /// ([`with_edition`]).
    #[must_use]
    pub fn shown_title(&self, show_editions: bool) -> Cow<'_, str> {
        with_edition(
            &self.title,
            self.edition.as_deref(),
            show_editions || self.title_shared,
        )
    }
}

impl TrackRow {
    /// The album as shown, as [`AlbumRow::shown_title`] shows it.
    #[must_use]
    pub fn shown_album(&self, show_editions: bool) -> Cow<'_, str> {
        with_edition(
            &self.album,
            self.edition.as_deref(),
            show_editions || self.title_shared,
        )
    }

    /// The disc the track is on, a missing disc number (or 0) counted as disc 1.
    #[must_use]
    pub fn disc(&self) -> u32 {
        self.disc_no.map_or(1, |disc| disc.max(1))
    }
}

/// A source's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceStatus {
    /// Available and up to date.
    Ok,
    /// Being scanned.
    Scanning,
    /// The location can't be reached.
    Missing,
    /// The last scan failed.
    Error,
}

/// A row in the Sources view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRow {
    /// The source.
    pub id: SourceId,
    /// The kind, such as `folder`.
    pub kind: String,
    /// The display name.
    pub name: String,
    /// The path or URI.
    pub location: String,
    /// Artists with at least one track from this source.
    pub artist_count: u64,
    /// Albums with at least one track from this source.
    pub album_count: u64,
    /// Tracks from this source.
    pub track_count: u64,
    /// Tracks hidden as lower-quality copies of tracks elsewhere.
    pub hidden_count: u64,
    /// The total size of its files in bytes.
    pub size: u64,
    /// When it was last scanned.
    pub last_scan: Option<SystemTime>,
    /// Its state.
    pub status: SourceStatus,
}

/// What a playlist is made of (DESIGN.md §3.8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PlaylistKind {
    /// An `.m3u` or `.m3u8` file of tracks.
    #[default]
    M3u,
    /// An `.flt` file of Library filters, one a line.
    Filter,
}

impl PlaylistKind {
    /// The kind a playlist file is named as, by its extension in any case: `.m3u` and `.m3u8`
    /// are M3U, `.flt` is a filter playlist. `None` for anything else.
    #[must_use]
    pub fn of(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?;
        if extension.eq_ignore_ascii_case("m3u") || extension.eq_ignore_ascii_case("m3u8") {
            Some(Self::M3u)
        } else if extension.eq_ignore_ascii_case("flt") {
            Some(Self::Filter)
        } else {
            None
        }
    }

    /// The extensions a playlist of this kind is saved with, the one new files get first.
    #[must_use]
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::M3u => &["m3u8", "m3u"],
            Self::Filter => &["flt"],
        }
    }
}

/// A row in the Playlists view (DESIGN.md §3.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistInfo {
    /// Its row in the library.
    pub id: PlaylistId,
    /// What it's made of.
    pub kind: PlaylistKind,
    /// The name: a file's name without its extension.
    pub name: String,
    /// The playlist's file. Every v1 playlist has one; v2's saved filters won't.
    pub file: Option<PathBuf>,
    /// Whether its file is outside the playlist directory (`↗`).
    pub elsewhere: bool,
    /// How many filters a filter playlist has: its lines that aren't blank or comments. Zero
    /// for an M3U.
    pub filters: usize,
    /// How many tracks it has: an M3U's entries, or what a filter playlist's lines match in the
    /// library now.
    pub tracks: usize,
    /// How many of them point at a file that isn't there, or at something sap can't play.
    pub missing: usize,
    /// The total length of the tracks whose length is known.
    pub duration: Duration,
    /// When the file was last changed.
    pub modified: Option<SystemTime>,
    /// Why it couldn't be read (`not found` when its file is gone).
    pub problem: Option<String>,
    /// Whether it has line changes not written to its file yet (`●`, DESIGN.md §3.8).
    pub unsaved: bool,
    /// Whether it has a line change to undo (`u` in its preview).
    pub undoable: bool,
}

/// One filter of a filter playlist, as its preview shows it (DESIGN.md §3.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterEntry {
    /// Its line in the file, counting from 1.
    pub line: usize,
    /// The filter as written.
    pub text: String,
    /// How many tracks it adds after the lines above it, or why it doesn't parse.
    pub adds: Result<usize, ParseError>,
}

/// One entry of a playlist, as its preview shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistEntry {
    /// The library track it plays, if any (the preferred copy, when upgrading).
    pub track: Option<TrackId>,
    /// The title: the library's, else the `#EXTINF` title (often `Artist - Title`), else the
    /// file name.
    pub title: String,
    /// The track artist, when the library knows it.
    pub artist: Option<String>,
    /// The length, if known.
    pub duration: Option<Duration>,
    /// Whether the file isn't there, or isn't something sap can play.
    pub missing: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_playlists_kind_is_its_extension_in_any_case() {
        let kind = |name: &str| PlaylistKind::of(Path::new(name));
        assert_eq!(kind("/p/Mix.m3u"), Some(PlaylistKind::M3u));
        assert_eq!(kind("/p/Mix.M3U8"), Some(PlaylistKind::M3u));
        assert_eq!(kind("/p/Seventies Rock.flt"), Some(PlaylistKind::Filter));
        assert_eq!(kind("/p/Seventies Rock.FLT"), Some(PlaylistKind::Filter));
        assert_eq!(kind("/p/notes.txt"), None);
        assert_eq!(kind("/p/flt"), None);
    }
}
