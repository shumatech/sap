// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The app's port to the playlist files: what the views read, and what the executor changes.

use std::path::PathBuf;

use sap_core::model::PlaylistId;
use sap_core::ports::PlaylistRead;
use sap_library::playlists::{PlaylistError, PlaylistStore};

/// The playlists, as the app sees them.
pub trait Playlists: PlaylistRead {
    /// Renames `playlist`'s file to `name`, in its folder, keeping its extension. Returns its
    /// new path, for the library to follow.
    ///
    /// # Errors
    ///
    /// The playlist has no file, the name is taken or can't be a file name, or the file can't
    /// be renamed.
    fn rename(&self, playlist: PlaylistId, name: &str) -> Result<PathBuf, PlaylistError>;
}

impl Playlists for PlaylistStore {
    fn rename(&self, playlist: PlaylistId, name: &str) -> Result<PathBuf, PlaylistError> {
        let path = self.file(playlist)?;
        PlaylistStore::rename(self, &path, name)
    }
}
