// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! [`FolderSource`]: a local folder of music files.

mod walk;

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use sap_core::model::{Locator, Track};
use sap_core::ports::{
    CancelToken, Capabilities, Listing, MediaStream, SourceError, SourceInfo, SourceProvider,
    StreamOpener,
};

use crate::tags::TagReader;

/// The kind stored in the database for folder sources.
pub const FOLDER_KIND: &str = "folder";

/// The file extensions listed as audio, in lowercase. The tag reader then goes by the contents,
/// so a FLAC file named `.mp3` reads as FLAC.
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "aac", "aif", "aifc", "aiff", "flac", "m4a", "m4b", "mp3", "oga", "ogg", "opus", "wav",
];

/// A local folder, walked recursively.
#[derive(Debug, Clone)]
pub struct FolderSource {
    root: PathBuf,
    reader: TagReader,
}

impl FolderSource {
    /// The folder at `root`.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            reader: TagReader::new(),
        }
    }

    /// The folder.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }
}

impl SourceProvider for FolderSource {
    fn info(&self) -> SourceInfo {
        SourceInfo {
            kind: FOLDER_KIND,
            location: self.root.display().to_string(),
            capabilities: Capabilities {
                seekable: true,
                known_durations: true,
                offline_ok: true,
                can_write_tags: true,
            },
        }
    }

    /// Walks the folder with several threads. Symlinked directories are followed, each directory
    /// is listed once however many links lead to it, and hidden entries (`.name`) are skipped. A
    /// directory reachable both directly and through a link is always listed under its real path,
    /// so locators stay the same from scan to scan.
    fn list(&self, cancel: &CancelToken) -> Result<Listing, SourceError> {
        let unavailable = |source| SourceError::Unavailable {
            location: self.root.display().to_string(),
            source,
        };
        let root = fs::metadata(&self.root).map_err(unavailable)?;
        if !root.is_dir() {
            return Err(unavailable(io::Error::from(io::ErrorKind::NotADirectory)));
        }
        walk::walk(&self.root, cancel)
    }

    fn read(&self, item: &Locator) -> Result<Track, SourceError> {
        let Locator::File(path) = item;
        self.reader.read(path).map_err(|error| SourceError::Item {
            location: item.to_string(),
            source: Box::new(error),
        })
    }
}

/// Whether `path` has an audio extension.
fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            AUDIO_EXTENSIONS
                .iter()
                .any(|audio| extension.eq_ignore_ascii_case(audio))
        })
}

impl StreamOpener for FolderSource {
    /// Opens any local file, inside the folder or not: playlists and the command line can name
    /// files outside every source.
    fn open(&self, locator: &Locator) -> Result<Box<dyn MediaStream>, SourceError> {
        let Locator::File(path) = locator;
        let item_error = |error: io::Error| SourceError::Item {
            location: locator.to_string(),
            source: Box::new(error),
        };
        let file = File::open(path).map_err(item_error)?;
        let len = file.metadata().map_err(item_error)?.len();
        Ok(Box::new(FileStream { file, len }))
    }
}

/// A local file as a [`MediaStream`].
struct FileStream {
    file: File,
    len: u64,
}

impl Read for FileStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.file.read(buf)
    }
}

impl Seek for FileStream {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.file.seek(pos)
    }
}

impl MediaStream for FileStream {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }
}

#[cfg(test)]
mod tests;
