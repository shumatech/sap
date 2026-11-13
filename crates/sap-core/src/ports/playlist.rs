// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Reading playlists: the Playlists view's rows and preview, and the tracks a playlist queues
//! (DESIGN.md §3.8).

use std::path::PathBuf;

use crate::filter::ParseError;
use crate::model::{FilterEntry, PlaylistEntry, PlaylistId, PlaylistInfo, PlaylistKind, Track};
use crate::ports::LibraryError;

/// What a playlist queues (DESIGN.md §3.8).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlaylistTracks {
    /// The tracks, in order. An M3U has one per entry: a local file is a track even when it's
    /// gone, and is marked missing when it's played (A19), and an entry that isn't a local file
    /// (a stream) is `None`. A filter playlist's are what its lines match, each once.
    pub tracks: Vec<Option<Track>>,
    /// For each entry of the preview (an M3U's entry, a filter playlist's line), where its
    /// tracks start in `tracks`. A line that adds none starts where the next one does, which
    /// is `tracks.len()` after the last.
    pub starts: Vec<usize>,
    /// A filter playlist's lines that don't parse, which add nothing.
    pub skipped: Vec<SkippedLine>,
}

/// A line of a playlist's preview, as it was shown: what deleting it expects to find there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewLine {
    /// An M3U's entry.
    Track(PlaylistEntry),
    /// A filter playlist's filter: its line in the file and its text.
    Filter {
        /// Its line in the file, counting from 1.
        line: usize,
        /// The filter.
        text: String,
    },
}

/// A filter playlist's line that was skipped because it doesn't parse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedLine {
    /// Its number among the filters, counting from 1, as the preview numbers it.
    pub number: usize,
    /// Its line in the file, counting from 1, comments and blank lines included.
    pub line: usize,
    /// Why.
    pub error: ParseError,
}

/// The playlists the library lists, each kept by its id: M3U files, and filter playlists, whose
/// tracks are worked out from the library.
pub trait PlaylistRead {
    /// Every playlist, in natural order by name. One that can't be read is listed with its
    /// [`PlaylistInfo::problem`].
    ///
    /// # Errors
    ///
    /// The library, which lists the playlists, can't be read.
    fn list(&self) -> Result<Vec<PlaylistInfo>, LibraryError>;

    /// The entries of an M3U `playlist`, for its preview; none for a filter playlist (see
    /// [`filters`](Self::filters)).
    ///
    /// # Errors
    ///
    /// The playlist isn't listed, or its file or the library can't be read.
    fn entries(&self, playlist: PlaylistId) -> Result<Vec<PlaylistEntry>, LibraryError>;

    /// The filters of a filter `playlist`, for its preview, each with the tracks it adds; none
    /// for an M3U.
    ///
    /// # Errors
    ///
    /// The playlist isn't listed, or its file or the library can't be read.
    fn filters(&self, playlist: PlaylistId) -> Result<Vec<FilterEntry>, LibraryError>;

    /// The tracks to queue for `playlist`, and where each entry of its preview starts in them.
    ///
    /// # Errors
    ///
    /// The playlist isn't listed, or its file or the library can't be read.
    fn tracks(&self, playlist: PlaylistId) -> Result<PlaylistTracks, LibraryError>;

    /// The file already in the playlist directory that a new playlist of `kind` called `name`
    /// would be saved over (`<name>.m3u8` or `<name>.m3u`, or `<name>.flt`), listed or not.
    /// Saving over it asks first.
    fn file_named(&self, name: &str, kind: PlaylistKind) -> Option<PathBuf>;
}
