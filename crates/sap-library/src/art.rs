// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! [`ArtResolver`]: finding an album's cover (DESIGN.md §3.6, "Artwork sources").

mod thumbs;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use rusqlite::{Connection, OpenFlags};
use sap_core::model::{AlbumId, ArtKey, Locator};
use sap_core::ports::{ArtError, ArtProvider};

pub use self::thumbs::{THUMB_MAX_SIDE, ThumbCache};
use crate::db::DbError;
use crate::tags::TagReader;

/// Image file extensions, in the order they're preferred when names tie.
const IMAGE_EXTENSIONS: [&str; 4] = ["jpg", "jpeg", "png", "webp"];

/// How many of an album's tracks are tried for embedded art: each costs a file read, and an
/// album's tracks usually all have the same cover or none.
const EMBEDDED_TRIES: usize = 3;

/// What the resolver looks for, from the `[library]` config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtSettings {
    /// Cover file names, without extensions, in priority order (`library.cover_names`).
    pub cover_names: Vec<String>,
    /// Whether embedded art wins over a cover file (`library.prefer_embedded_art`).
    pub prefer_embedded: bool,
}

impl Default for ArtSettings {
    fn default() -> Self {
        Self {
            cover_names: ["cover", "folder", "front", "album", "albumart"]
                .map(str::to_owned)
                .into(),
            prefer_embedded: false,
        }
    }
}

/// Finds artwork and serves it through the [`ThumbCache`]: implements [`ArtProvider`] for the
/// artwork worker.
///
/// An album's cover is, in order:
///
/// 1. A cover file (`library.cover_names`, any case, `.jpg`, `.jpeg`, `.png` or `.webp`) in one of
///    its directories, the preferred copies' first; then in their parent directories, inside the
///    source, for `CD1/` and `CD2/` layouts.
/// 2. Embedded art from its first tracks.
///
/// `prefer_embedded` swaps the two. An image that doesn't decode is skipped. Nothing found means
/// the generic image. A file outside the library is treated as an album of one track in its own
/// directory.
#[derive(Debug)]
pub struct ArtResolver {
    conn: Mutex<Connection>,
    thumbs: ThumbCache,
    tags: TagReader,
    settings: ArtSettings,
}

/// Where an album's cover may be.
#[derive(Debug, Default)]
struct Places {
    /// Directories to look in, in order.
    directories: Vec<PathBuf>,
    /// Parent directories to look in afterwards.
    parents: Vec<PathBuf>,
    /// Audio files to try for embedded art, in order.
    tracks: Vec<PathBuf>,
}

impl ArtResolver {
    /// A resolver reading the library at `db` and caching thumbnails in `cache_dir`.
    ///
    /// # Errors
    ///
    /// The library can't be opened.
    pub fn open(db: &Path, cache_dir: &Path, settings: ArtSettings) -> Result<Self, DbError> {
        let conn = Connection::open_with_flags(
            db,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        Ok(Self {
            conn: Mutex::new(conn),
            thumbs: ThumbCache::new(cache_dir),
            tags: TagReader::new(),
            settings,
        })
    }

    /// Where an album's cover may be: its tracks' directories (preferred copies first) and their
    /// parents inside the source, and its tracks in disc and track order.
    fn album_places(&self, album: AlbumId) -> Result<Places, DbError> {
        let conn = self.conn.lock().unwrap_or_else(PoisonError::into_inner);
        let mut statement = conn.prepare_cached(
            "SELECT t.locator, t.directory, s.location FROM tracks t \
             JOIN sources s ON s.id = t.source_id WHERE t.album_id = ?1 \
             ORDER BY t.preferred DESC, t.disc_no, t.track_no, t.locator",
        )?;
        let mut rows = statement.query([album.0])?;
        let mut places = Places::default();
        while let Some(row) = rows.next()? {
            let locator: String = row.get(0)?;
            let directory = PathBuf::from(row.get::<_, String>(1)?);
            let root = PathBuf::from(row.get::<_, String>(2)?);
            if let Some(parent) = directory
                .parent()
                .filter(|parent| parent.starts_with(&root))
                && !places.parents.iter().any(|known| known == parent)
            {
                places.parents.push(parent.to_owned());
            }
            if !places.directories.contains(&directory) {
                places.directories.push(directory);
            }
            places.tracks.push(PathBuf::from(locator));
        }
        places
            .parents
            .retain(|parent| !places.directories.contains(parent));
        Ok(places)
    }

    /// The first cover found in `places`, as a thumbnail.
    fn resolve(&self, places: &Places) -> Option<Vec<u8>> {
        let files = || {
            places
                .directories
                .iter()
                .chain(&places.parents)
                .find_map(|directory| self.cover_file(directory))
        };
        let embedded = || {
            places
                .tracks
                .iter()
                .take(EMBEDDED_TRIES)
                .find_map(|track| self.embedded(track))
        };
        if self.settings.prefer_embedded {
            embedded().or_else(files)
        } else {
            files().or_else(embedded)
        }
    }

    /// The best cover file in `directory` that decodes.
    fn cover_file(&self, directory: &Path) -> Option<Vec<u8>> {
        let entries = fs::read_dir(directory).ok()?;
        let mut candidates: Vec<(usize, usize, PathBuf)> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let path = entry.path();
                let stem = path.file_stem()?.to_str()?.to_lowercase();
                let extension = path.extension()?.to_str()?.to_lowercase();
                let name = self
                    .settings
                    .cover_names
                    .iter()
                    .position(|name| name.eq_ignore_ascii_case(&stem))?;
                let kind = IMAGE_EXTENSIONS.iter().position(|ext| *ext == extension)?;
                Some((name, kind, path))
            })
            .collect();
        candidates.sort();
        candidates
            .into_iter()
            .find_map(|(_, _, path)| self.thumbnail(&path, || Ok(Some(fs::read(&path)?))))
    }

    /// The embedded cover of `track`.
    fn embedded(&self, track: &Path) -> Option<Vec<u8>> {
        self.thumbnail(track, || {
            self.tags
                .read_cover(track)
                .map_err(|error| ArtError::Unreadable(error.to_string()))
        })
    }

    /// A thumbnail from the cache, logging and skipping a source that can't be used.
    fn thumbnail(
        &self,
        source: &Path,
        load: impl FnOnce() -> Result<Option<Vec<u8>>, ArtError>,
    ) -> Option<Vec<u8>> {
        match self.thumbs.get(source, load) {
            Ok(thumbnail) => thumbnail,
            Err(error) => {
                tracing::warn!(source = %source.display(), %error, "unusable artwork");
                None
            }
        }
    }
}

impl ArtProvider for ArtResolver {
    fn load(&self, key: &ArtKey) -> Result<Option<Vec<u8>>, ArtError> {
        let places = match key {
            ArtKey::Album(album) => self
                .album_places(*album)
                .map_err(|error| ArtError::Unreadable(error.to_string()))?,
            ArtKey::File(Locator::File(path)) => Places {
                directories: path.parent().map(Path::to_path_buf).into_iter().collect(),
                parents: Vec::new(),
                tracks: vec![path.clone()],
            },
            // No artist images yet.
            ArtKey::Artist(_) | ArtKey::Generic(_) => return Ok(None),
        };
        Ok(self.resolve(&places))
    }
}

#[cfg(test)]
mod tests;
