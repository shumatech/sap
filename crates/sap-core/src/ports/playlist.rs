// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Reading playlists: the Playlists view's rows and preview, and the tracks a playlist queues
//! (DESIGN.md §3.8).

use std::path::Path;

use crate::model::{PlaylistEntry, PlaylistInfo, Track};
use crate::ports::LibraryError;

/// The known playlists: the playlist directory's, then the external ones.
pub trait PlaylistRead {
    /// Every known playlist: the directory's in natural order by name, then the external ones.
    /// One that can't be read is listed with its [`PlaylistInfo::problem`].
    ///
    /// # Errors
    ///
    /// The library, which remembers the external playlists, can't be read.
    fn list(&self) -> Result<Vec<PlaylistInfo>, LibraryError>;

    /// The entries of the playlist at `path`, for its preview.
    ///
    /// # Errors
    ///
    /// The file or the library can't be read.
    fn entries(&self, path: &Path) -> Result<Vec<PlaylistEntry>, LibraryError>;

    /// The tracks to queue for the playlist at `path`, in order: one per entry that's a local
    /// file, even one that's gone, which is marked missing when it's played (A19).
    ///
    /// # Errors
    ///
    /// The file or the library can't be read.
    fn tracks(&self, path: &Path) -> Result<Vec<Track>, LibraryError>;
}
