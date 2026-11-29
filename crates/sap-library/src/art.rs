// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! [`ArtResolver`]: finding an album's cover and an artist's image (DESIGN.md §3.6, "Artwork
//! sources").

mod thumbs;

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, OptionalExtension as _, params};
use sap_core::model::{AlbumId, ArtKey, ArtistId, Locator};
use sap_core::ports::{ArtError, ArtProvider};
use sha2::{Digest as _, Sha256};

pub use self::thumbs::{DEFAULT_CACHE_LIMIT, THUMB_MAX_SIDE, ThumbCache};
use crate::db::{DbError, columns};
use crate::tags::TagReader;

/// Image file extensions, in the order they're preferred when names tie.
const IMAGE_EXTENSIONS: [&str; 4] = ["jpg", "jpeg", "png", "webp"];

/// How many of an album's tracks are tried for embedded art: each costs a file read, and an
/// album's tracks usually all have the same cover or none.
const EMBEDDED_TRIES: usize = 3;

/// How many of an artist's track directories are searched (with their parents) for an artist
/// image. An artist image sits in the artist's folder, which the first few reach; *Various
/// Artists* can have hundreds of directories.
const ARTIST_DIRECTORIES: usize = 8;

/// How long remembering a result waits for a scan's write to finish. It's only a cache, so
/// giving up means resolving again next time.
const WRITE_TIMEOUT: Duration = Duration::from_secs(1);

/// The file in the cache directory holding a fingerprint of the [`ArtSettings`] that resolved
/// the remembered results.
const SETTINGS_FILE: &str = "settings";

/// What the resolver looks for, from the `[library]` config.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtSettings {
    /// Cover file names, without extensions, in priority order (`library.cover_names`).
    pub cover_names: Vec<String>,
    /// Artist image file names, without extensions, in priority order
    /// (`library.artist_images`).
    pub artist_images: Vec<String>,
    /// Whether embedded art wins over a cover file (`library.prefer_embedded_art`).
    pub prefer_embedded: bool,
    /// The most the thumbnail cache holds, in bytes (`library.art_cache_size`).
    pub cache_limit: u64,
}

impl Default for ArtSettings {
    fn default() -> Self {
        Self {
            cover_names: ["cover", "folder", "front", "album", "albumart"]
                .map(str::to_owned)
                .into(),
            artist_images: vec!["artist".to_owned()],
            prefer_embedded: false,
            cache_limit: DEFAULT_CACHE_LIMIT,
        }
    }
}

impl ArtSettings {
    /// A fingerprint of the settings that decide which image is found.
    fn fingerprint(&self) -> String {
        let mut hash = Sha256::new();
        for names in [&self.cover_names, &self.artist_images] {
            for name in names {
                hash.update(name.as_bytes());
                hash.update([0]);
            }
            hash.update([1]);
        }
        hash.update([u8::from(self.prefer_embedded)]);
        let mut hex = String::with_capacity(64);
        for byte in hash.finalize() {
            // Writing to a String can't fail.
            let _ = write!(hex, "{byte:02x}");
        }
        hex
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
/// `prefer_embedded` swaps the two. An artist's image is an image file (`library.artist_images`)
/// in a directory of one of the artist's tracks or its parents, up to the top of the source. An
/// image that doesn't decode is skipped. Nothing found means the generic image. A file outside
/// the library is treated as an album of one track in its own directory.
///
/// What was found (or that nothing was) is remembered in the library (`albums.art_path` and
/// `art_source`, `artists.image_path`), so the search runs once per album and artist between
/// scans. Every scan forgets its source's results, since images come and go without any track
/// changing (and those of each directory it rewrites, as it goes); a remembered file that's gone
/// is searched for again; and new settings forget every result.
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

/// Where a found image came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    /// An image file.
    File,
    /// An audio file's embedded art.
    Embedded,
}

impl Origin {
    /// The `albums.art_source` value.
    fn column(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Embedded => "embedded",
        }
    }
}

/// A found image: the file it's in.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    path: PathBuf,
    origin: Origin,
}

/// What the library remembers about an image.
#[derive(Debug, PartialEq, Eq)]
enum Remembered {
    /// Not searched for yet.
    Unknown,
    /// Searched for; there's none.
    Nothing,
    /// Found here.
    Found(Found),
}

fn unreadable(error: &DbError) -> ArtError {
    ArtError::Unreadable(error.to_string())
}

impl ArtResolver {
    /// A resolver for the library at `db`, caching thumbnails in `cache_dir`. Results remembered
    /// under other settings are forgotten.
    ///
    /// # Errors
    ///
    /// The library can't be opened.
    pub fn open(db: &Path, cache_dir: &Path, settings: ArtSettings) -> Result<Self, DbError> {
        let conn = Connection::open_with_flags(
            db,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.busy_timeout(WRITE_TIMEOUT)?;
        let resolver = Self {
            conn: Mutex::new(conn),
            thumbs: ThumbCache::new(cache_dir, settings.cache_limit),
            tags: TagReader::new(),
            settings,
        };
        resolver.forget_other_settings(cache_dir);
        Ok(resolver)
    }

    /// Forgets every remembered result if the settings changed since they were found.
    fn forget_other_settings(&self, cache_dir: &Path) {
        let file = cache_dir.join(SETTINGS_FILE);
        let fingerprint = self.settings.fingerprint();
        if fs::read_to_string(&file).is_ok_and(|stored| stored == fingerprint) {
            return;
        }
        let forgotten = self.conn().execute_batch(
            "UPDATE albums SET art_path = NULL, art_source = NULL WHERE art_source IS NOT NULL; \
             UPDATE artists SET image_path = NULL WHERE image_path IS NOT NULL;",
        );
        if let Err(error) = forgotten {
            // Tried again next time.
            tracing::warn!(%error, "couldn't forget the artwork found under other settings");
            return;
        }
        if let Err(error) =
            fs::create_dir_all(cache_dir).and_then(|()| fs::write(&file, fingerprint))
        {
            tracing::warn!(file = %file.display(), %error, "couldn't save the artwork settings");
        }
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// An album's cover: remembered, or searched for and remembered.
    fn album(&self, album: AlbumId) -> Result<Option<Vec<u8>>, ArtError> {
        if let Some(thumbnail) = self.remembered(
            self.remembered_album(album)
                .map_err(|error| unreadable(&error))?,
        ) {
            return thumbnail;
        }
        let places = self
            .album_places(album)
            .map_err(|error| unreadable(&error))?;
        let found = self.resolve(&places);
        let (path, source) = match &found {
            Some((found, _)) => (Some(found.path.as_path()), found.origin.column()),
            None => (None, "none"),
        };
        self.remember(
            "UPDATE albums SET art_path = ?2, art_source = ?3 WHERE id = ?1",
            album.0,
            path,
            Some(source),
        );
        Ok(found.map(|(_, thumbnail)| thumbnail))
    }

    /// An artist's image: remembered, or searched for and remembered.
    fn artist(&self, artist: ArtistId) -> Result<Option<Vec<u8>>, ArtError> {
        if let Some(thumbnail) = self.remembered(
            self.remembered_artist(artist)
                .map_err(|error| unreadable(&error))?,
        ) {
            return thumbnail;
        }
        let directories = self
            .artist_directories(artist)
            .map_err(|error| unreadable(&error))?;
        let found = directories
            .iter()
            .find_map(|directory| self.image_file(directory, &self.settings.artist_images));
        self.remember(
            "UPDATE artists SET image_path = coalesce(?2, '') WHERE id = ?1",
            artist.0,
            found.as_ref().map(|(path, _)| path.as_path()),
            None,
        );
        Ok(found.map(|(_, thumbnail)| thumbnail))
    }

    /// The answer a remembered result gives, or `None` to search again: it wasn't searched for
    /// yet, or the file found is gone or no longer usable.
    fn remembered(&self, remembered: Remembered) -> Option<Result<Option<Vec<u8>>, ArtError>> {
        match remembered {
            Remembered::Unknown => None,
            Remembered::Nothing => Some(Ok(None)),
            Remembered::Found(found) => {
                let thumbnail = match found.origin {
                    Origin::File => self
                        .thumbs
                        .get(&found.path, || Ok(Some(fs::read(&found.path)?))),
                    Origin::Embedded => self
                        .thumbs
                        .get(&found.path, || self.read_cover(&found.path)),
                };
                if let Ok(Some(thumbnail)) = thumbnail {
                    Some(Ok(Some(thumbnail)))
                } else {
                    tracing::debug!(path = %found.path.display(), "remembered artwork is gone");
                    None
                }
            }
        }
    }

    fn remembered_album(&self, album: AlbumId) -> Result<Remembered, DbError> {
        let row: Option<(Option<String>, Option<String>)> = self
            .conn()
            .prepare_cached("SELECT art_path, art_source FROM albums WHERE id = ?1")?
            .query_row([album.0], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        Ok(match row {
            Some((_, Some(source))) if source == "none" => Remembered::Nothing,
            Some((Some(path), Some(source))) => Remembered::Found(Found {
                path: PathBuf::from(path),
                origin: if source == "embedded" {
                    Origin::Embedded
                } else {
                    Origin::File
                },
            }),
            _ => Remembered::Unknown,
        })
    }

    fn remembered_artist(&self, artist: ArtistId) -> Result<Remembered, DbError> {
        let path: Option<Option<String>> = self
            .conn()
            .prepare_cached("SELECT image_path FROM artists WHERE id = ?1")?
            .query_row([artist.0], |row| row.get(0))
            .optional()?;
        Ok(match path.flatten() {
            None => Remembered::Unknown,
            Some(path) if path.is_empty() => Remembered::Nothing,
            Some(path) => Remembered::Found(Found {
                path: PathBuf::from(path),
                origin: Origin::File,
            }),
        })
    }

    /// Remembers a result with `sql`, which takes the row's id, the path and the source. A
    /// failure only means searching again next time.
    fn remember(&self, sql: &str, id: i64, path: Option<&Path>, source: Option<&str>) {
        let result = path.map(columns::path_text).transpose().and_then(|path| {
            let conn = self.conn();
            let mut statement = conn.prepare_cached(sql)?;
            if let Some(source) = source {
                statement.execute(params![id, path, source])?;
            } else {
                statement.execute(params![id, path])?;
            }
            Ok(())
        });
        if let Err(error) = result {
            tracing::debug!(%error, "couldn't remember artwork");
        }
    }

    /// Where an album's cover may be: its tracks' directories (preferred copies first) and their
    /// parents inside the source, and its tracks in disc and track order.
    fn album_places(&self, album: AlbumId) -> Result<Places, DbError> {
        let conn = self.conn();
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

    /// Where an artist's image may be: the directories of the artist's tracks, each followed by
    /// its parents up to the top of the source. Their own albums' come first, then those they're
    /// only credited on, since those sit in another artist's folder (`Tom Petty and the
    /// Heartbreakers/` sorts before `Tom Petty/`); preferred copies first in each.
    fn artist_directories(&self, artist: ArtistId) -> Result<Vec<PathBuf>, DbError> {
        let conn = self.conn();
        let mut statement = conn.prepare_cached(
            "SELECT t.directory, s.location FROM tracks t \
             JOIN sources s ON s.id = t.source_id \
             WHERE t.album_id IN (SELECT id FROM albums WHERE artist_id = ?1) \
                OR t.id IN (SELECT track_id FROM track_artists WHERE artist_id = ?1) \
             ORDER BY t.album_id IN (SELECT id FROM albums WHERE artist_id = ?1) DESC, \
                      t.preferred DESC, t.directory",
        )?;
        let mut rows = statement.query([artist.0])?;
        let mut tracks: Vec<PathBuf> = Vec::new();
        let mut directories: Vec<PathBuf> = Vec::new();
        while tracks.len() < ARTIST_DIRECTORIES
            && let Some(row) = rows.next()?
        {
            let directory = PathBuf::from(row.get::<_, String>(0)?);
            let root = PathBuf::from(row.get::<_, String>(1)?);
            if tracks.contains(&directory) {
                continue;
            }
            for ancestor in directory.ancestors() {
                if !ancestor.starts_with(&root) {
                    break;
                }
                if !directories.iter().any(|known| known == ancestor) {
                    directories.push(ancestor.to_owned());
                }
            }
            tracks.push(directory);
        }
        Ok(directories)
    }

    /// The first cover found in `places`, as a thumbnail.
    fn resolve(&self, places: &Places) -> Option<(Found, Vec<u8>)> {
        let files = || {
            places
                .directories
                .iter()
                .chain(&places.parents)
                .find_map(|directory| self.image_file(directory, &self.settings.cover_names))
                .map(|(path, thumbnail)| {
                    let origin = Origin::File;
                    (Found { path, origin }, thumbnail)
                })
        };
        let embedded = || {
            places.tracks.iter().take(EMBEDDED_TRIES).find_map(|track| {
                let thumbnail = self.thumbnail(track, || self.read_cover(track))?;
                let origin = Origin::Embedded;
                Some((
                    Found {
                        path: track.clone(),
                        origin,
                    },
                    thumbnail,
                ))
            })
        };
        if self.settings.prefer_embedded {
            embedded().or_else(files)
        } else {
            files().or_else(embedded)
        }
    }

    /// The best image in `directory` named one of `names` that decodes, and its thumbnail.
    fn image_file(&self, directory: &Path, names: &[String]) -> Option<(PathBuf, Vec<u8>)> {
        let entries = fs::read_dir(directory).ok()?;
        let mut candidates: Vec<(usize, usize, PathBuf)> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let path = entry.path();
                let stem = path.file_stem()?.to_str()?.to_lowercase();
                let extension = path.extension()?.to_str()?.to_lowercase();
                let name = names
                    .iter()
                    .position(|name| name.eq_ignore_ascii_case(&stem))?;
                let kind = IMAGE_EXTENSIONS.iter().position(|ext| *ext == extension)?;
                Some((name, kind, path))
            })
            .collect();
        candidates.sort();
        candidates.into_iter().find_map(|(_, _, path)| {
            let thumbnail = self.thumbnail(&path, || Ok(Some(fs::read(&path)?)))?;
            Some((path, thumbnail))
        })
    }

    /// The embedded cover of `track`.
    fn read_cover(&self, track: &Path) -> Result<Option<Vec<u8>>, ArtError> {
        self.tags
            .read_cover(track)
            .map_err(|error| ArtError::Unreadable(error.to_string()))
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

/// Where a file's embedded picture is: the file alone.
fn embedded_places(path: &Path) -> Places {
    Places {
        directories: Vec::new(),
        parents: Vec::new(),
        tracks: vec![path.to_owned()],
    }
}

/// Where a file outside the library's cover may be: its own directory, and the file itself.
fn own_places(path: &Path) -> Places {
    Places {
        directories: path.parent().map(Path::to_path_buf).into_iter().collect(),
        parents: Vec::new(),
        tracks: vec![path.to_owned()],
    }
}

impl ArtProvider for ArtResolver {
    fn load(&self, key: &ArtKey) -> Result<Option<Vec<u8>>, ArtError> {
        match key {
            ArtKey::Album(album) => self.album(*album),
            ArtKey::Artist(artist) => self.artist(*artist),
            ArtKey::File(Locator::File(path)) => Ok(self
                .resolve(&own_places(path))
                .map(|(_, thumbnail)| thumbnail)),
            ArtKey::Embedded(Locator::File(path)) => Ok(self
                .resolve(&embedded_places(path))
                .map(|(_, thumbnail)| thumbnail)),
            ArtKey::Generic(_) => Ok(None),
        }
    }

    /// The thumbnail in the cache: a JPEG of at most [`THUMB_MAX_SIDE`] pixels a side, for a
    /// cover file and embedded art alike.
    fn file(&self, key: &ArtKey) -> Result<Option<PathBuf>, ArtError> {
        let found = match key {
            ArtKey::Album(album) => {
                self.album(*album)?;
                self.remembered_album(*album)
                    .map_err(|error| unreadable(&error))?
            }
            ArtKey::Artist(artist) => {
                self.artist(*artist)?;
                self.remembered_artist(*artist)
                    .map_err(|error| unreadable(&error))?
            }
            ArtKey::File(Locator::File(path)) => match self.resolve(&own_places(path)) {
                Some((found, _)) => Remembered::Found(found),
                None => Remembered::Nothing,
            },
            ArtKey::Embedded(Locator::File(path)) => match self.resolve(&embedded_places(path)) {
                Some((found, _)) => Remembered::Found(found),
                None => Remembered::Nothing,
            },
            ArtKey::Generic(_) => Remembered::Nothing,
        };
        let Remembered::Found(found) = found else {
            return Ok(None);
        };
        // Finding it stored the thumbnail, unless the cache keeps nothing or couldn't write.
        let thumbnail = self.thumbs.path_for(&found.path)?;
        Ok(thumbnail.is_file().then_some(thumbnail))
    }
}

#[cfg(test)]
mod tests;
