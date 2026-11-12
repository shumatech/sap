// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Reading playlists: the Playlists view's rows and preview, and the tracks a playlist queues
//! (DESIGN.md §3.8).

use std::path::PathBuf;

use crate::model::{PlaylistEntry, PlaylistId, PlaylistInfo, Track};
use crate::ports::LibraryError;

/// The playlists the library lists, each kept by its id. In v1 each is an M3U file, wherever it
/// is; v2's saved filters will work out their tracks from the library instead.
pub trait PlaylistRead {
    /// Every playlist, in natural order by name. One that can't be read is listed with its
    /// [`PlaylistInfo::problem`].
    ///
    /// # Errors
    ///
    /// The library, which lists the playlists, can't be read.
    fn list(&self) -> Result<Vec<PlaylistInfo>, LibraryError>;

    /// The entries of `playlist`, for its preview.
    ///
    /// # Errors
    ///
    /// The playlist isn't listed, or its file or the library can't be read.
    fn entries(&self, playlist: PlaylistId) -> Result<Vec<PlaylistEntry>, LibraryError>;

    /// The tracks to queue for `playlist`: one per entry, in the order of
    /// [`entries`](Self::entries), so an entry's index finds its track. A local file is a track
    /// even when it's gone, and is marked missing when it's played (A19); an entry that isn't a
    /// local file (a stream) is `None`.
    ///
    /// # Errors
    ///
    /// The playlist isn't listed, or its file or the library can't be read.
    fn tracks(&self, playlist: PlaylistId) -> Result<Vec<Option<Track>>, LibraryError>;

    /// The file already in the playlist directory that a new playlist called `name` would be
    /// saved over (`<name>.m3u8`, or `<name>.m3u`), listed or not. Saving over it asks first.
    fn file_named(&self, name: &str) -> Option<PathBuf>;
}
