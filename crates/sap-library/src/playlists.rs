// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! [`PlaylistStore`]: the playlists the library lists (DESIGN.md §3.8, C8).
//!
//! The library's `playlists` table says which playlists there are; in v1 each is an `.m3u` /
//! `.m3u8` file, wherever it is, read and written through `sap_core::playlist`. Saving one in the
//! playlist directory doesn't list it: the caller asks the library service
//! (`LibraryCommand::AddPlaylist`). An entry
//! in the library is its track, and with `playlists.upgrade` a hidden lower-quality copy (or a
//! missing file the library still knows) plays the preferred copy instead (§3.10). Anything else
//! is read with [`TagReader`] when it's queued. A file that's gone stays in, so the queue marks it
//! missing when it's played (A19). Streams (`http://…`) can't be played, so they count as
//! missing.
//!
//! Files are written whole, through a temporary file renamed over the old one, as UTF-8 extended
//! M3U. The playlist directory is created on the first save.

#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use sap_core::model::{
    AudioProperties, Codec, Locator, PlaylistEntry, PlaylistId, PlaylistInfo, Track, TrackId,
};
use sap_core::playlist::{self, M3u, M3uEntry, PathStyle, Target};
use sap_core::ports::{Browse, LibraryError, LibraryRead as _, PlaylistRead, TrackSet};
use sap_core::text::{SortKey, natural_cmp};

use crate::read::{PLAYLIST_FILE, PlaylistRow, ReadConn};
use crate::tags::TagReader;

/// Where playlists live and how they're written (`[playlists]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistSettings {
    /// The playlist directory (`playlists.dir`, resolved).
    pub dir: PathBuf,
    /// How saved playlists record their tracks' paths (`playlists.paths`).
    pub paths: PathStyle,
    /// Whether an entry that's a hidden copy plays the preferred copy (`playlists.upgrade`).
    pub upgrade: bool,
}

/// Why a playlist couldn't be written.
#[derive(Debug, thiserror::Error)]
pub enum PlaylistError {
    /// A playlist by that name is already in the playlist directory.
    #[error("there's already a playlist called {0}")]
    Exists(String),
    /// The name can't be a file name: empty, or with a `/`, or hidden.
    #[error("{0:?} can't be a playlist name")]
    BadName(String),
    /// The file system refused.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// The library couldn't be read.
    #[error(transparent)]
    Library(#[from] LibraryError),
}

/// A playlist file as read, with what its size and modified time were.
#[derive(Debug)]
struct Parsed {
    size: u64,
    modified: SystemTime,
    m3u: Rc<M3u>,
}

/// The library track each entry plays, and those tracks by id.
type Resolved = (Vec<Option<TrackId>>, HashMap<TrackId, Track>);

/// What an entry plays.
enum Plays<'a> {
    /// A library track (the preferred copy, when upgrading).
    Library(&'a Track),
    /// A file the library doesn't know.
    File(&'a Path),
    /// Something that isn't a local file.
    Other(&'a str),
}

/// The playlists: the playlist directory's, and those opened from elsewhere.
#[derive(Debug)]
pub struct PlaylistStore {
    library: ReadConn,
    settings: PlaylistSettings,
    tags: TagReader,
    /// Each playlist read, by path; read again when its size or modified time changes.
    read: RefCell<HashMap<PathBuf, Parsed>>,
}

impl PlaylistStore {
    /// A store reading the library through `library`.
    #[must_use]
    pub fn new(library: ReadConn, settings: PlaylistSettings) -> Self {
        Self {
            library,
            settings,
            tags: TagReader::new(),
            read: RefCell::new(HashMap::new()),
        }
    }

    /// The playlist directory.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.settings.dir
    }

    /// Saves `tracks` as a new playlist called `name` in the playlist directory, creating the
    /// directory if need be. Returns its path.
    ///
    /// # Errors
    ///
    /// The name is taken or can't be a file name, or the file can't be written.
    pub fn save_new(&self, name: &str, tracks: &[Track]) -> Result<PathBuf, PlaylistError> {
        let name = valid_name(name)?;
        if self.named(name) {
            return Err(PlaylistError::Exists(name.to_owned()));
        }
        let path = self.settings.dir.join(format!("{name}.m3u8"));
        self.write(
            &path,
            &M3u {
                entries: tracks.iter().map(entry).collect(),
            },
        )?;
        Ok(path)
    }

    /// Replaces the playlist at `path` with `tracks`.
    ///
    /// # Errors
    ///
    /// The file can't be written.
    pub fn replace(&self, path: &Path, tracks: &[Track]) -> Result<(), PlaylistError> {
        self.write(
            path,
            &M3u {
                entries: tracks.iter().map(entry).collect(),
            },
        )
    }

    /// Adds `tracks` to the end of the playlist at `path`. Its entries are kept as they are,
    /// and the file is written again as UTF-8.
    ///
    /// # Errors
    ///
    /// The file can't be read or written.
    pub fn append(&self, path: &Path, tracks: &[Track]) -> Result<(), PlaylistError> {
        let mut m3u = playlist::read(&fs::read(path)?, parent(path));
        m3u.entries.extend(tracks.iter().map(entry));
        self.write(path, &m3u)
    }

    /// Renames the playlist at `path` to `name`, in its directory, keeping its extension.
    /// Returns its new path.
    ///
    /// # Errors
    ///
    /// The name is taken or can't be a file name, or the file can't be renamed.
    pub fn rename(&self, path: &Path, name: &str) -> Result<PathBuf, PlaylistError> {
        let name = valid_name(name)?;
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("m3u8");
        let renamed = path.with_file_name(format!("{name}.{extension}"));
        if renamed == path {
            return Ok(renamed);
        }
        let taken = if parent(path) == self.settings.dir {
            self.named(name)
        } else {
            renamed.exists()
        };
        // Only the case changes: the same file on a case-insensitive file system.
        let same_file = name.eq_ignore_ascii_case(&stem(path));
        if taken && !same_file {
            return Err(PlaylistError::Exists(name.to_owned()));
        }
        fs::rename(path, &renamed)?;
        self.read.borrow_mut().remove(path);
        Ok(renamed)
    }

    /// Whether the playlist directory has a playlist file called `name`.
    fn named(&self, name: &str) -> bool {
        self.file_in_dir(name).is_some()
    }

    /// The playlist directory's file called `name`, `.m3u8` or `.m3u`, if there is one.
    fn file_in_dir(&self, name: &str) -> Option<PathBuf> {
        ["m3u8", "m3u"]
            .iter()
            .map(|extension| self.settings.dir.join(format!("{name}.{extension}")))
            .find(|path| path.exists())
    }

    /// Writes `tracks` to the M3U file at `path`, whole, with paths written as `style` says:
    /// for files that aren't playlists the library lists, such as the saved queue.
    ///
    /// # Errors
    ///
    /// The file can't be written.
    pub fn write_tracks(
        &self,
        path: &Path,
        tracks: &[Track],
        style: PathStyle,
    ) -> Result<(), PlaylistError> {
        let m3u = M3u {
            entries: tracks.iter().map(entry).collect(),
        };
        self.write_styled(path, &m3u, style)
    }

    /// What the M3U file at `path` plays, by entry, as [`PlaylistRead::tracks`] gives a listed
    /// playlist's: `None` for a stream.
    ///
    /// # Errors
    ///
    /// The file can't be read, or the library can't be.
    pub fn read_tracks(&self, path: &Path) -> Result<Vec<Option<Track>>, LibraryError> {
        self.each(path, |entry, plays| match plays {
            Plays::Library(track) => Some(track.clone()),
            Plays::File(path) => Some(self.tags.read(path).unwrap_or_else(|error| {
                tracing::debug!(path = %path.display(), %error, "playlist entry unreadable");
                let mut track = Track::untagged(
                    Locator::File(path.to_owned()),
                    AudioProperties::new(Codec::Other("unknown".to_owned())),
                );
                track.title.clone_from(&entry.title);
                track.duration = entry.duration;
                track
            })),
            Plays::Other(_) => None,
        })
    }

    fn write(&self, path: &Path, m3u: &M3u) -> Result<(), PlaylistError> {
        self.write_styled(path, m3u, self.settings.paths)
    }

    fn write_styled(&self, path: &Path, m3u: &M3u, style: PathStyle) -> Result<(), PlaylistError> {
        let dir = parent(path);
        fs::create_dir_all(dir)?;
        let text = playlist::write(m3u, dir, style);
        let file_name = path.file_name().map_or_else(
            || "playlist".into(),
            |name| name.to_string_lossy().into_owned(),
        );
        let temporary = dir.join(format!(".{file_name}.tmp"));
        fs::write(&temporary, text)?;
        if let Err(error) = fs::rename(&temporary, path) {
            let _ = fs::remove_file(&temporary);
            return Err(error.into());
        }
        self.read.borrow_mut().remove(path);
        Ok(())
    }

    /// The playlist at `path`, read again only if it changed.
    fn parsed(&self, path: &Path) -> io::Result<(Rc<M3u>, SystemTime)> {
        let metadata = fs::metadata(path)?;
        let modified = metadata.modified()?;
        let size = metadata.len();
        if let Some(parsed) = self.read.borrow().get(path)
            && parsed.size == size
            && parsed.modified == modified
        {
            return Ok((Rc::clone(&parsed.m3u), modified));
        }
        let m3u = Rc::new(playlist::read(&fs::read(path)?, parent(path)));
        self.read.borrow_mut().insert(
            path.to_owned(),
            Parsed {
                size,
                modified,
                m3u: Rc::clone(&m3u),
            },
        );
        Ok((m3u, modified))
    }

    /// The library tracks `m3u`'s entries play, by entry, and the tracks by id.
    fn resolve(&self, m3u: &M3u) -> Result<Resolved, LibraryError> {
        let mut ids = Vec::with_capacity(m3u.entries.len());
        for entry in &m3u.entries {
            let found = match &entry.target {
                Target::Path(path) => match path.to_str() {
                    Some(locator) => self.library.track_at(locator).map_err(LibraryError::new)?,
                    None => None,
                },
                Target::Uri(_) => None,
            };
            ids.push(found.map(
                |(id, preferred)| {
                    if self.settings.upgrade { preferred } else { id }
                },
            ));
        }
        let mut wanted: Vec<TrackId> = ids.iter().flatten().copied().collect();
        wanted.sort_unstable_by_key(|id| id.0);
        wanted.dedup();
        let tracks = self
            .library
            .tracks(&TrackSet::Tracks(wanted), &Browse::default())?;
        let tracks = tracks
            .into_iter()
            .filter_map(|track| Some((track.id?, track)))
            .collect();
        Ok((ids, tracks))
    }

    /// The playlist at `path`, its entries with what each plays, for `each`.
    fn each<T>(
        &self,
        path: &Path,
        mut each: impl FnMut(&M3uEntry, Plays<'_>) -> T,
    ) -> Result<Vec<T>, LibraryError> {
        let (m3u, _) = self.parsed(path).map_err(LibraryError::new)?;
        let (ids, tracks) = self.resolve(&m3u)?;
        Ok(m3u
            .entries
            .iter()
            .zip(ids)
            .map(|(entry, id)| {
                let plays = match (id.and_then(|id| tracks.get(&id)), &entry.target) {
                    (Some(track), _) => Plays::Library(track),
                    (None, Target::Path(path)) => Plays::File(path),
                    (None, Target::Uri(uri)) => Plays::Other(uri),
                };
                each(entry, plays)
            })
            .collect())
    }

    /// The file of `playlist`, a row of the library's `playlists`.
    ///
    /// # Errors
    ///
    /// The library can't be read, or the playlist isn't listed or has no file.
    pub fn file(&self, playlist: PlaylistId) -> Result<PathBuf, LibraryError> {
        let row = self.library.playlist(playlist).map_err(LibraryError::new)?;
        match row {
            Some(PlaylistRow {
                kind,
                path: Some(path),
                ..
            }) if kind == PLAYLIST_FILE => Ok(path),
            _ => Err(LibraryError::new(io::Error::new(
                io::ErrorKind::NotFound,
                format!("no playlist {playlist}"),
            ))),
        }
    }

    /// The playlist a row of `playlists` lists, with its counts.
    fn info(&self, row: PlaylistRow) -> PlaylistInfo {
        let mut info = PlaylistInfo {
            id: row.id,
            name: row.name.unwrap_or_default(),
            file: None,
            elsewhere: false,
            tracks: 0,
            missing: 0,
            duration: Duration::ZERO,
            modified: None,
            problem: None,
        };
        let path = match row.path {
            Some(path) if row.kind == PLAYLIST_FILE => path,
            _ => {
                info.problem = Some(format!(
                    "a kind of playlist sap doesn't know ({})",
                    row.kind
                ));
                return info;
            }
        };
        info.name = stem(&path);
        info.elsewhere = parent(&path) != self.settings.dir;
        let entries = self
            .parsed(&path)
            .map_err(|error| match error.kind() {
                io::ErrorKind::NotFound => "not found".to_owned(),
                _ => error.to_string(),
            })
            .and_then(|(_, modified)| {
                info.modified = Some(modified);
                self.file_entries(&path).map_err(|error| error.to_string())
            });
        info.file = Some(path);
        match entries {
            Ok(entries) => {
                info.tracks = entries.len();
                info.missing = entries.iter().filter(|entry| entry.missing).count();
                info.duration = entries.iter().filter_map(|entry| entry.duration).sum();
            }
            Err(problem) => info.problem = Some(problem),
        }
        info
    }

    /// The entries of the playlist file at `path`.
    fn file_entries(&self, path: &Path) -> Result<Vec<PlaylistEntry>, LibraryError> {
        self.each(path, |entry, plays| match plays {
            Plays::Library(track) => PlaylistEntry {
                track: track.id,
                title: track
                    .title
                    .clone()
                    .unwrap_or_else(|| file_name(&track.locator)),
                artist: track.artist.clone(),
                duration: track.duration,
                missing: !exists(&track.locator),
            },
            Plays::File(path) => PlaylistEntry {
                track: None,
                title: entry.title.clone().unwrap_or_else(|| path_name(path)),
                artist: None,
                duration: entry.duration,
                missing: !path.is_file(),
            },
            Plays::Other(uri) => PlaylistEntry {
                track: None,
                title: entry.title.clone().unwrap_or_else(|| uri.to_owned()),
                artist: None,
                duration: entry.duration,
                missing: true,
            },
        })
    }
}

impl PlaylistRead for PlaylistStore {
    fn list(&self) -> Result<Vec<PlaylistInfo>, LibraryError> {
        let rows = self.library.playlists().map_err(LibraryError::new)?;
        let mut list: Vec<PlaylistInfo> = rows.into_iter().map(|row| self.info(row)).collect();
        list.sort_by_cached_key(|info| (SortKey::new(&info.name), info.file.clone(), info.id));
        Ok(list)
    }

    fn entries(&self, playlist: PlaylistId) -> Result<Vec<PlaylistEntry>, LibraryError> {
        self.file_entries(&self.file(playlist)?)
    }

    fn file_named(&self, name: &str) -> Option<PathBuf> {
        self.file_in_dir(playlist::valid_name(name)?)
    }

    fn tracks(&self, playlist: PlaylistId) -> Result<Vec<Option<Track>>, LibraryError> {
        self.read_tracks(&self.file(playlist)?)
    }
}

/// The entry that plays `track`, with an `#EXTINF` of its artist, title and length.
fn entry(track: &Track) -> M3uEntry {
    let Locator::File(path) = &track.locator;
    let title = match (&track.artist, &track.title) {
        (Some(artist), Some(title)) => Some(format!("{artist} - {title}")),
        (None, Some(title)) => Some(title.clone()),
        (_, None) => None,
    };
    M3uEntry {
        target: Target::Path(path.clone()),
        title,
        duration: track.duration,
    }
}

/// `name`, trimmed, if it can be a playlist's file name.
fn valid_name(name: &str) -> Result<&str, PlaylistError> {
    playlist::valid_name(name).ok_or_else(|| PlaylistError::BadName(name.to_owned()))
}

/// The playlist files (`.m3u`, `.m3u8`) in `dir` and its subfolders, in natural order by path.
/// Hidden entries are skipped, and links to folders aren't followed, so a loop can't trap it. A
/// folder that can't be read is skipped.
#[must_use]
pub fn playlist_files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_owned()];
    while let Some(dir) = pending.pop() {
        let listing = match fs::read_dir(&dir) {
            Ok(listing) => listing,
            Err(error) => {
                tracing::debug!(dir = %dir.display(), %error, "can't look for playlists");
                continue;
            }
        };
        for entry in listing.flatten() {
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                pending.push(path);
            } else if is_playlist(&path) && path.is_file() {
                found.push(path);
            }
        }
    }
    found.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
    found
}

/// Whether `path` is named as a playlist file: `.m3u` or `.m3u8`, in any case.
fn is_playlist(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("m3u") || extension.eq_ignore_ascii_case("m3u8")
        })
}

/// A playlist's name: its file name without the extension.
fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn parent(path: &Path) -> &Path {
    path.parent().unwrap_or_else(|| Path::new("."))
}

fn path_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn file_name(locator: &Locator) -> String {
    let Locator::File(path) = locator;
    path_name(path)
}

fn exists(locator: &Locator) -> bool {
    let Locator::File(path) = locator;
    path.is_file()
}
