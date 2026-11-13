// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The app's port to the playlist files: what the views read, and what the executor changes.

use std::path::{Path, PathBuf};

use sap_core::model::{PlaylistId, Track};
use sap_core::playlist::PathStyle;
use sap_core::ports::{LibraryError, PlaylistRead};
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

    /// Saves `tracks` as a new playlist called `name` in the playlist directory. Returns its
    /// path, for the library to list.
    ///
    /// # Errors
    ///
    /// The name is taken or can't be a file name, or the file can't be written.
    fn save_new(&self, name: &str, tracks: &[Track]) -> Result<PathBuf, PlaylistError>;

    /// Writes `tracks` over `playlist`'s, or after them if `append`.
    ///
    /// # Errors
    ///
    /// The playlist has no file, or the file can't be read or written.
    fn update(
        &self,
        playlist: PlaylistId,
        tracks: &[Track],
        append: bool,
    ) -> Result<(), PlaylistError>;

    /// Writes `tracks` over the playlist file at `path`, or after its entries if `append`.
    ///
    /// # Errors
    ///
    /// The file can't be read or written.
    fn update_file(&self, path: &Path, tracks: &[Track], append: bool)
    -> Result<(), PlaylistError>;

    /// Saves `filter` as a new filter playlist called `name` in the playlist directory.
    /// Returns its path, for the library to list.
    ///
    /// # Errors
    ///
    /// The name is taken by a filter playlist or can't be a file name, or the file can't be
    /// written.
    fn save_filters_new(&self, name: &str, filter: &str) -> Result<PathBuf, PlaylistError>;

    /// Writes `filter` over the filter playlist `playlist`'s, or after them if `append`.
    /// Returns whether the file changed: appending a filter it already has doesn't.
    ///
    /// # Errors
    ///
    /// The playlist has no file or isn't a filter playlist, or the file can't be read or
    /// written.
    fn update_filters(
        &self,
        playlist: PlaylistId,
        filter: &str,
        append: bool,
    ) -> Result<bool, PlaylistError>;

    /// As [`update_filters`](Self::update_filters), for the filter playlist file at `path`.
    ///
    /// # Errors
    ///
    /// The file isn't a filter playlist's, or can't be read or written.
    fn update_filters_file(
        &self,
        path: &Path,
        filter: &str,
        append: bool,
    ) -> Result<bool, PlaylistError>;

    /// Writes `filter` over the filter playlist `playlist`'s line `line` (in the file), which
    /// held `was`.
    ///
    /// # Errors
    ///
    /// The playlist has no file or isn't a filter playlist, the file can't be read or written,
    /// or the line doesn't hold `was` any more.
    fn replace_filter_line(
        &self,
        playlist: PlaylistId,
        line: usize,
        was: &str,
        filter: &str,
    ) -> Result<(), PlaylistError>;

    /// The saved queue at `path`, by entry: `None` for one that can't be played (a stream).
    ///
    /// # Errors
    ///
    /// The file can't be read, or the library can't be.
    fn read_queue(&self, path: &Path) -> Result<Vec<Option<Track>>, LibraryError>;

    /// Saves the queue's `tracks` to `path`, with absolute paths: the state directory is
    /// nowhere near the music.
    ///
    /// # Errors
    ///
    /// The file can't be written.
    fn write_queue(&self, path: &Path, tracks: &[Track]) -> Result<(), PlaylistError>;
}

impl Playlists for PlaylistStore {
    fn rename(&self, playlist: PlaylistId, name: &str) -> Result<PathBuf, PlaylistError> {
        let path = self.file(playlist)?;
        PlaylistStore::rename(self, &path, name)
    }

    fn save_new(&self, name: &str, tracks: &[Track]) -> Result<PathBuf, PlaylistError> {
        PlaylistStore::save_new(self, name, tracks)
    }

    fn update(
        &self,
        playlist: PlaylistId,
        tracks: &[Track],
        append: bool,
    ) -> Result<(), PlaylistError> {
        self.update_file(&self.file(playlist)?, tracks, append)
    }

    fn update_file(
        &self,
        path: &Path,
        tracks: &[Track],
        append: bool,
    ) -> Result<(), PlaylistError> {
        if append {
            self.append(path, tracks)
        } else {
            self.replace(path, tracks)
        }
    }

    fn save_filters_new(&self, name: &str, filter: &str) -> Result<PathBuf, PlaylistError> {
        PlaylistStore::save_filters_new(self, name, filter)
    }

    fn update_filters(
        &self,
        playlist: PlaylistId,
        filter: &str,
        append: bool,
    ) -> Result<bool, PlaylistError> {
        self.update_filters_file(&self.file(playlist)?, filter, append)
    }

    fn update_filters_file(
        &self,
        path: &Path,
        filter: &str,
        append: bool,
    ) -> Result<bool, PlaylistError> {
        if append {
            self.append_filter(path, filter)
        } else {
            self.replace_filters(path, filter).map(|()| true)
        }
    }

    fn replace_filter_line(
        &self,
        playlist: PlaylistId,
        line: usize,
        was: &str,
        filter: &str,
    ) -> Result<(), PlaylistError> {
        PlaylistStore::replace_filter_line(self, &self.file(playlist)?, line, was, filter)
    }

    fn read_queue(&self, path: &Path) -> Result<Vec<Option<Track>>, LibraryError> {
        self.read_tracks(path)
    }

    fn write_queue(&self, path: &Path, tracks: &[Track]) -> Result<(), PlaylistError> {
        self.write_tracks(path, tracks, PathStyle::Absolute)
    }
}
