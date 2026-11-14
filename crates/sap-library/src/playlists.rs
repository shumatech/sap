// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! [`PlaylistStore`]: the playlists the library lists (DESIGN.md §3.8, C8).
//!
//! The library's `playlists` table says which playlists there are. Each is a file, wherever it
//! is: an `.m3u` / `.m3u8` of tracks, or an `.flt` of Library filters (a filter playlist), read
//! and written through `sap_core::playlist`. A filter playlist's tracks are what its lines match
//! in the library, each kept the first time a line finds it, worked out again when the file or
//! the library changes. Saving one in the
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
//!
//! Deleting a line (DESIGN.md §3.8) doesn't write the file: the changed bytes are held, and
//! every read of the playlist reads them, until [`PlaylistStore::write_held`] writes them once.
//! They're written only over the file they were made from; a file changed on disk meanwhile
//! keeps its changes and the held ones are dropped. Any other write to the file writes them
//! first (or drops them, for a replace). Each line change can be undone, written the same way,
//! as long as the file is as sap last wrote it (`lines`).

mod lines;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime};

use sap_core::filter::{self, ParseError};
use sap_core::model::{
    AudioProperties, Codec, FilterEntry, Locator, PlaylistEntry, PlaylistId, PlaylistInfo,
    PlaylistKind, Track, TrackId,
};
use sap_core::playlist::{self, FilterList, M3u, M3uEntry, PathStyle, Target};
use sap_core::ports::{
    ArtistScope, Browse, LibraryError, LibraryRead as _, PlaylistRead, PlaylistTracks, PreviewLine,
    SkippedLine, TrackSet,
};
use sap_core::text::{SortKey, natural_cmp};

use crate::read::{PlaylistRow, ReadConn, playlist_kind};
use crate::tags::TagReader;
use lines::{LineChanges, Undo, digest};

pub use lines::Undone;

/// Where playlists live and how they're written (`[playlists]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistSettings {
    /// The playlist directory (`playlists.dir`, resolved).
    pub dir: PathBuf,
    /// How saved playlists record their tracks' paths (`playlists.paths`).
    pub paths: PathStyle,
    /// Whether an entry that's a hidden copy plays the preferred copy (`playlists.upgrade`).
    pub upgrade: bool,
    /// Whether a filter playlist's lines match every copy of a duplicate track rather than only
    /// the preferred one, as the Library shows them (`library.duplicates = "all"`).
    pub all_copies: bool,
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
    /// Tracks can't be saved to a filter playlist.
    #[error("tracks can't be saved to the filter playlist {0}")]
    NotM3u(String),
    /// The line being saved over isn't what it was: the file changed since it was read.
    #[error("the file has changed since (line {0} isn't what it was)")]
    LineChanged(usize),
    /// A playlist's held changes weren't written: its file changed on disk since they were
    /// made, so they were dropped.
    #[error("{name} changed on disk; {}", unsaved_text(*.changes))]
    ChangedOnDisk {
        /// The playlist.
        name: String,
        /// How many changes were dropped.
        changes: usize,
    },
    /// A playlist's line history was dropped: its file changed on disk since sap last wrote it.
    #[error("{0} changed on disk, so there's nothing to undo")]
    HistoryGone(String),
    /// A filter can only be saved to a filter playlist.
    #[error("a filter can't be saved to {0}, which isn't a filter playlist")]
    NotFilters(String),
    /// The file system refused.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// The library couldn't be read.
    #[error(transparent)]
    Library(#[from] LibraryError),
}

/// A file's size and modified time, which say whether it has changed, and the generation of
/// the changes held for it (0 for none), which say whether they have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    size: u64,
    modified: SystemTime,
    held: u64,
}

/// A playlist file as read, and when.
#[derive(Debug)]
struct Parsed<T> {
    stamp: FileStamp,
    content: Rc<T>,
}

/// What a filter playlist's lines matched, as of its file's stamp and the library's
/// `data_version`.
#[derive(Debug)]
struct Matched {
    stamp: (FileStamp, i64),
    /// Each track once, in the order the lines found them.
    tracks: Vec<Track>,
    /// Where each line's tracks start in `tracks`.
    starts: Vec<usize>,
    /// How many tracks each line adds, or why it doesn't parse.
    adds: Vec<Result<usize, ParseError>>,
}

/// Playlist files read, by path; each read again when its size or modified time changes.
type Cache<T> = RefCell<HashMap<PathBuf, Parsed<T>>>;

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
    /// Each M3U read.
    read: Cache<M3u>,
    /// Each filter playlist read.
    filters: Cache<FilterList>,
    /// What each filter playlist read matched.
    matched: RefCell<HashMap<PathBuf, Rc<Matched>>>,
    /// The line changes held for each file, not written yet, and their history.
    lines: RefCell<LineChanges>,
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
            filters: RefCell::new(HashMap::new()),
            matched: RefCell::new(HashMap::new()),
            lines: RefCell::new(LineChanges::default()),
        }
    }

    /// The playlist directory.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.settings.dir
    }

    /// From now on, how saved playlists record their tracks' paths, whether an entry that's a
    /// hidden copy plays the preferred one, and whether a filter playlist's lines match every
    /// copy (changed in Settings). What filter playlists matched is worked out again.
    pub fn set_options(&mut self, paths: PathStyle, upgrade: bool, all_copies: bool) {
        if all_copies != self.settings.all_copies {
            self.matched.get_mut().clear();
        }
        self.settings.paths = paths;
        self.settings.upgrade = upgrade;
        self.settings.all_copies = all_copies;
    }

    /// Saves `tracks` as a new playlist called `name` in the playlist directory, creating the
    /// directory if need be. Returns its path.
    ///
    /// # Errors
    ///
    /// The name is taken or can't be a file name, or the file can't be written.
    pub fn save_new(&self, name: &str, tracks: &[Track]) -> Result<PathBuf, PlaylistError> {
        let name = valid_name(name)?;
        if self.named(name, PlaylistKind::M3u) {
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
    /// The file is a filter playlist's, or can't be written.
    pub fn replace(&self, path: &Path, tracks: &[Track]) -> Result<(), PlaylistError> {
        refuse_filters(path)?;
        self.lines.borrow_mut().discard(path);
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
    /// The file is a filter playlist's, or can't be read or written.
    pub fn append(&self, path: &Path, tracks: &[Track]) -> Result<(), PlaylistError> {
        refuse_filters(path)?;
        self.write_held_at(path)?;
        let mut m3u = playlist::read(&fs::read(path)?, parent(path));
        m3u.entries.extend(tracks.iter().map(entry));
        // Not a line change: the history ends.
        self.lines.borrow_mut().discard(path);
        self.write(path, &m3u)
    }

    /// Saves `filter` as a new filter playlist called `name` in the playlist directory, creating
    /// the directory if need be. An M3U of the same name doesn't stand in its way. Returns its
    /// path.
    ///
    /// # Errors
    ///
    /// The name is taken by a filter playlist or can't be a file name, or the file can't be
    /// written.
    pub fn save_filters_new(&self, name: &str, filter: &str) -> Result<PathBuf, PlaylistError> {
        let name = valid_name(name)?;
        if self.named(name, PlaylistKind::Filter) {
            return Err(PlaylistError::Exists(name.to_owned()));
        }
        let path = self.settings.dir.join(format!("{name}.flt"));
        self.write_file(&path, playlist::write_filters([filter]).as_bytes())?;
        Ok(path)
    }

    /// Replaces the filter playlist at `path` with `filter`, its only line.
    ///
    /// # Errors
    ///
    /// The file isn't a filter playlist's, or can't be written.
    pub fn replace_filters(&self, path: &Path, filter: &str) -> Result<(), PlaylistError> {
        refuse_tracks(path)?;
        self.lines.borrow_mut().discard(path);
        self.write_file(path, playlist::write_filters([filter]).as_bytes())
    }

    /// Adds `filter` to the end of the filter playlist at `path`, keeping its text as it was.
    /// A filter it already has (the same text, spaces at the ends aside) isn't added again:
    /// the answer is whether it was added.
    ///
    /// # Errors
    ///
    /// The file isn't a filter playlist's, or can't be read or written.
    pub fn append_filter(&self, path: &Path, filter: &str) -> Result<bool, PlaylistError> {
        refuse_tracks(path)?;
        self.write_held_at(path)?;
        let bytes = fs::read(path)?;
        let filter = filter.trim();
        if playlist::read_filters(&bytes)
            .lines
            .iter()
            .any(|line| line.text == filter)
        {
            return Ok(false);
        }
        self.lines.borrow_mut().discard(path);
        self.write_file(path, &playlist::append_filter(&bytes, filter))?;
        Ok(true)
    }

    /// Writes `filter` over the filter playlist at `path`'s line `line` (counting from 1, in the
    /// file), which held `was`. The file's other lines are kept as they were, and undoing it
    /// ([`undo_line_change`](Self::undo_line_change)) puts `was` back.
    ///
    /// # Errors
    ///
    /// The file isn't a filter playlist's, or can't be read or written, or that line doesn't
    /// hold `was` any more.
    pub fn replace_filter_line(
        &self,
        path: &Path,
        line: usize,
        was: &str,
        filter: &str,
    ) -> Result<(), PlaylistError> {
        refuse_tracks(path)?;
        self.write_held_at(path)?;
        let bytes = fs::read(path)?;
        let replaced = playlist::replace_filter_line(&bytes, line, was, filter)
            .ok_or(PlaylistError::LineChanged(line))?;
        self.write_file(path, &replaced)?;
        let index = playlist::read_filters(&bytes)
            .lines
            .iter()
            .position(|filter| filter.line == line)
            .unwrap_or_default();
        let was = PreviewLine::Filter {
            line,
            text: was.trim().to_owned(),
        };
        self.lines
            .borrow_mut()
            .saved_over(path, bytes, &replaced, index, was);
        Ok(())
    }

    /// Deletes `playlist`'s entry `index` (counting from 0, as its preview shows them), which
    /// the preview showed as `was`. Nothing is written: the change is held (see
    /// [`write_held`](Self::write_held)).
    ///
    /// # Errors
    ///
    /// The playlist isn't listed, its file or the library can't be read, or the entry there
    /// isn't `was` any more.
    pub fn delete_entry(
        &self,
        playlist: PlaylistId,
        index: usize,
        was: &PreviewLine,
    ) -> Result<(), PlaylistError> {
        let (kind, path) = self.listed(playlist)?;
        let bytes = self.bytes(&path)?;
        let changed = || PlaylistError::LineChanged(index + 1);
        let removed = match (kind, was) {
            (PlaylistKind::M3u, PreviewLine::Track(entry)) => {
                if self.file_entries(&path)?.get(index) != Some(entry) {
                    return Err(changed());
                }
                let (m3u, _) = self.parsed(&path)?;
                let entry = m3u.entries.get(index).ok_or_else(changed)?;
                playlist::remove_entry(&bytes, index, entry, parent(&path))
            }
            (PlaylistKind::Filter, PreviewLine::Filter { line, text }) => {
                playlist::remove_filter_line(&bytes, *line, text)
            }
            _ => None,
        }
        .ok_or_else(changed)?;
        self.lines
            .borrow_mut()
            .hold(&path, bytes, removed, index, was.clone());
        Ok(())
    }

    /// Undoes `playlist`'s last line change, a delete or a line saved over: its bytes go back
    /// to what they were before it, held like a delete. The answer is what came back, or
    /// `None` with nothing to undo.
    ///
    /// # Errors
    ///
    /// The playlist isn't listed, or its file changed on disk since sap last wrote it (the
    /// history is dropped).
    pub fn undo_line_change(&self, playlist: PlaylistId) -> Result<Option<Undone>, PlaylistError> {
        let (_, path) = self.listed(playlist)?;
        let undo = self.lines.borrow_mut().undo(&path, || fs::read(&path).ok());
        match undo {
            Undo::Nothing => Ok(None),
            Undo::Stale => {
                self.forget(&path);
                Err(PlaylistError::HistoryGone(stem(&path)))
            }
            Undo::Done(undone) => Ok(Some(undone)),
        }
    }

    /// Ends `playlist`'s line history, and drops anything held: it's leaving the list.
    ///
    /// # Errors
    ///
    /// The playlist isn't listed.
    pub fn end_line_history(&self, playlist: PlaylistId) -> Result<(), LibraryError> {
        let (_, path) = self.listed(playlist)?;
        self.lines.borrow_mut().discard(&path);
        Ok(())
    }

    /// Whether any playlist has changes held.
    #[must_use]
    pub fn has_held(&self) -> bool {
        self.lines.borrow().any_held()
    }

    /// Writes `playlist`'s held changes, if it has any. The answer is whether it had.
    ///
    /// # Errors
    ///
    /// The playlist isn't listed; its file changed on disk since the changes were made (they're
    /// dropped); or it can't be written (they're kept).
    pub fn write_held(&self, playlist: PlaylistId) -> Result<bool, PlaylistError> {
        let (_, path) = self.listed(playlist)?;
        self.write_held_at(&path)
    }

    /// Writes every playlist's held changes. The answer is what couldn't be.
    #[must_use]
    pub fn write_all_held(&self) -> Vec<PlaylistError> {
        let paths = self.lines.borrow().held_paths();
        paths
            .iter()
            .filter_map(|path| self.write_held_at(path).err())
            .collect()
    }

    /// Writes the changes held for the file at `path`, if any; whether there were.
    fn write_held_at(&self, path: &Path) -> Result<bool, PlaylistError> {
        let Some((bytes, base)) = self
            .lines
            .borrow()
            .to_write(path)
            .map(|(bytes, base)| (bytes.to_vec(), base))
        else {
            return Ok(false);
        };
        let on_disk = fs::read(path).ok().map(|bytes| digest(&bytes));
        if on_disk != Some(base) {
            let changes = self.lines.borrow_mut().discard(path);
            self.forget(path);
            return Err(PlaylistError::ChangedOnDisk {
                name: stem(path),
                changes,
            });
        }
        self.write_file(path, &bytes)?;
        self.lines.borrow_mut().written(path);
        Ok(true)
    }

    /// The bytes of the file at `path`: the changes held for it, else what's on disk.
    fn bytes(&self, path: &Path) -> io::Result<Vec<u8>> {
        match self.lines.borrow().held(path) {
            Some(bytes) => Ok(bytes.to_vec()),
            None => fs::read(path),
        }
    }

    /// Renames the playlist at `path` to `name`, in its directory, keeping its extension.
    /// Returns its new path.
    ///
    /// # Errors
    ///
    /// The name is taken or can't be a file name, or the file can't be renamed.
    pub fn rename(&self, path: &Path, name: &str) -> Result<PathBuf, PlaylistError> {
        let name = valid_name(name)?;
        let kind = PlaylistKind::of(path).unwrap_or_default();
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or(kind.extensions()[0]);
        let renamed = path.with_file_name(format!("{name}.{extension}"));
        if renamed == path {
            return Ok(renamed);
        }
        let taken = if parent(path) == self.settings.dir {
            self.named(name, kind)
        } else {
            renamed.exists()
        };
        // Only the case changes: the same file on a case-insensitive file system.
        let same_file = name.eq_ignore_ascii_case(&stem(path));
        if taken && !same_file {
            return Err(PlaylistError::Exists(name.to_owned()));
        }
        self.write_held_at(path)?;
        fs::rename(path, &renamed)?;
        self.forget(path);
        self.lines.borrow_mut().moved(path, &renamed);
        Ok(renamed)
    }

    /// Whether the playlist directory has a playlist file of `kind` called `name`. Playlists
    /// of different kinds can share a name: `Rock.m3u8` and `Rock.flt`.
    fn named(&self, name: &str, kind: PlaylistKind) -> bool {
        self.file_in_dir(name, kind).is_some()
    }

    /// The playlist directory's file of `kind` called `name` (`.m3u8` or `.m3u` for an M3U),
    /// if there is one.
    fn file_in_dir(&self, name: &str, kind: PlaylistKind) -> Option<PathBuf> {
        kind.extensions()
            .iter()
            .map(|extension| self.settings.dir.join(format!("{name}.{extension}")))
            .find(|path| path.exists())
    }

    /// Drops what was read of the file at `path`, which has been written or moved.
    fn forget(&self, path: &Path) {
        self.read.borrow_mut().remove(path);
        self.filters.borrow_mut().remove(path);
        self.matched.borrow_mut().remove(path);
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

    /// What the playlist file at `path` plays, as loading a listed playlist does
    /// ([`PlaylistRead::tracks`]), whether it's listed or not: an M3U's entries (`None` for a
    /// stream), or what a filter playlist's lines match. Its kind is its extension's; a file
    /// without a playlist extension is read as an M3U. Nothing is listed or written.
    ///
    /// # Errors
    ///
    /// The file can't be read, or the library can't be.
    pub fn file_tracks(&self, path: &Path) -> Result<PlaylistTracks, LibraryError> {
        self.tracks_of(PlaylistKind::of(path).unwrap_or_default(), path)
    }

    fn tracks_of(&self, kind: PlaylistKind, path: &Path) -> Result<PlaylistTracks, LibraryError> {
        if kind == PlaylistKind::M3u {
            let tracks = self.read_tracks(path)?;
            return Ok(PlaylistTracks {
                starts: (0..tracks.len()).collect(),
                tracks,
                skipped: Vec::new(),
            });
        }
        let (filters, matched) = self.matched(path)?;
        let skipped = filters
            .lines
            .iter()
            .zip(&matched.adds)
            .enumerate()
            .filter_map(|(index, (line, adds))| {
                let error = adds.as_ref().err()?.clone();
                Some(SkippedLine {
                    number: index + 1,
                    line: line.line,
                    error,
                })
            })
            .collect();
        Ok(PlaylistTracks {
            tracks: matched.tracks.iter().cloned().map(Some).collect(),
            starts: matched.starts.clone(),
            skipped,
        })
    }

    fn write(&self, path: &Path, m3u: &M3u) -> Result<(), PlaylistError> {
        self.write_styled(path, m3u, self.settings.paths)
    }

    fn write_styled(&self, path: &Path, m3u: &M3u, style: PathStyle) -> Result<(), PlaylistError> {
        let text = playlist::write(m3u, parent(path), style);
        self.write_file(path, text.as_bytes())
    }

    /// Writes `bytes` to the file at `path`, whole, through a temporary file renamed over it,
    /// creating its folder if need be.
    fn write_file(&self, path: &Path, bytes: &[u8]) -> Result<(), PlaylistError> {
        let dir = parent(path);
        fs::create_dir_all(dir)?;
        let file_name = path.file_name().map_or_else(
            || "playlist".into(),
            |name| name.to_string_lossy().into_owned(),
        );
        let temporary = dir.join(format!(".{file_name}.tmp"));
        fs::write(&temporary, bytes)?;
        if let Err(error) = fs::rename(&temporary, path) {
            let _ = fs::remove_file(&temporary);
            return Err(error.into());
        }
        self.forget(path);
        Ok(())
    }

    /// The M3U at `path`, read again only if it changed, and when it last changed.
    fn parsed(&self, path: &Path) -> io::Result<(Rc<M3u>, SystemTime)> {
        self.cached(&self.read, path, |bytes| {
            playlist::read(bytes, parent(path))
        })
        .map(|(m3u, stamp)| (m3u, stamp.modified))
    }

    /// The file at `path` (or the changes held for it), read and parsed with `parse` unless
    /// `cache` has it as it is now, and its stamp.
    fn cached<T>(
        &self,
        cache: &Cache<T>,
        path: &Path,
        parse: impl FnOnce(&[u8]) -> T,
    ) -> io::Result<(Rc<T>, FileStamp)> {
        let metadata = fs::metadata(path)?;
        let stamp = FileStamp {
            size: metadata.len(),
            modified: metadata.modified()?,
            held: self.lines.borrow().generation(path),
        };
        if let Some(parsed) = cache.borrow().get(path)
            && parsed.stamp == stamp
        {
            return Ok((Rc::clone(&parsed.content), stamp));
        }
        let content = Rc::new(parse(&self.bytes(path)?));
        cache.borrow_mut().insert(
            path.to_owned(),
            Parsed {
                stamp,
                content: Rc::clone(&content),
            },
        );
        Ok((content, stamp))
    }

    /// The filter playlist at `path`, read again only if it changed, and its stamp.
    fn parsed_filters(&self, path: &Path) -> io::Result<(Rc<FilterList>, FileStamp)> {
        self.cached(&self.filters, path, playlist::read_filters)
    }

    /// The filter playlist at `path`, its lines with what they match in the library, worked
    /// out again only if the file or the library changed.
    fn matched(&self, path: &Path) -> Result<(Rc<FilterList>, Rc<Matched>), LibraryError> {
        let (filters, file) = self.parsed_filters(path).map_err(LibraryError::new)?;
        let version = self.library.data_version().map_err(LibraryError::new)?;
        let stamp = (file, version);
        if let Some(matched) = self.matched.borrow().get(path)
            && matched.stamp == stamp
        {
            return Ok((filters, Rc::clone(matched)));
        }
        let matched = Rc::new(self.run(&filters, stamp)?);
        self.matched
            .borrow_mut()
            .insert(path.to_owned(), Rc::clone(&matched));
        Ok((filters, matched))
    }

    /// Runs each of `filters`' lines against the library: the tracks *All artists* shows under
    /// that filter, in its order (album year → album → disc → track), each kept the first
    /// time a line finds it. A line that doesn't parse adds nothing.
    fn run(&self, filters: &FilterList, stamp: (FileStamp, i64)) -> Result<Matched, LibraryError> {
        let mut seen = HashSet::new();
        let mut matched = Matched {
            stamp,
            tracks: Vec::new(),
            starts: Vec::with_capacity(filters.lines.len()),
            adds: Vec::with_capacity(filters.lines.len()),
        };
        for line in &filters.lines {
            let before = matched.tracks.len();
            matched.starts.push(before);
            let query = match filter::parse(&line.text) {
                Ok(query) => query,
                Err(error) => {
                    matched.adds.push(Err(error));
                    continue;
                }
            };
            let browse = Browse {
                all_copies: self.settings.all_copies,
                filter: query,
            };
            let found = self
                .library
                .tracks(&TrackSet::AllAlbums(ArtistScope::All), &browse)?;
            matched.tracks.extend(
                found
                    .into_iter()
                    .filter(|track| track.id.is_none_or(|id| seen.insert(id))),
            );
            matched.adds.push(Ok(matched.tracks.len() - before));
        }
        Ok(matched)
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

    /// The files of the listed playlists of the kinds sap reads, in the order they were listed,
    /// without reading them: for finding a playlist by its name.
    ///
    /// # Errors
    ///
    /// The library can't be read.
    pub fn listed_files(&self) -> Result<Vec<PathBuf>, LibraryError> {
        let rows = self.library.playlists().map_err(LibraryError::new)?;
        Ok(rows
            .into_iter()
            .filter_map(|row| {
                playlist_kind(&row.kind)?;
                row.path
            })
            .collect())
    }

    /// The file of `playlist`, a row of the library's `playlists`.
    ///
    /// # Errors
    ///
    /// The library can't be read, or the playlist isn't listed or has no file.
    pub fn file(&self, playlist: PlaylistId) -> Result<PathBuf, LibraryError> {
        self.listed(playlist).map(|(_, path)| path)
    }

    /// The kind and the file of `playlist`.
    fn listed(&self, playlist: PlaylistId) -> Result<(PlaylistKind, PathBuf), LibraryError> {
        let row = self.library.playlist(playlist).map_err(LibraryError::new)?;
        match row {
            Some(PlaylistRow {
                kind,
                path: Some(path),
                ..
            }) => match playlist_kind(&kind) {
                Some(kind) => Ok((kind, path)),
                None => Err(LibraryError::new(io::Error::new(
                    io::ErrorKind::Unsupported,
                    format!("a kind of playlist sap doesn't know ({kind})"),
                ))),
            },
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
            kind: PlaylistKind::default(),
            name: row.name.unwrap_or_default(),
            file: None,
            elsewhere: false,
            filters: 0,
            tracks: 0,
            missing: 0,
            duration: Duration::ZERO,
            modified: None,
            problem: None,
            unsaved: false,
            undoable: false,
        };
        let (Some(kind), Some(path)) = (playlist_kind(&row.kind), row.path) else {
            info.problem = Some(format!(
                "a kind of playlist sap doesn't know ({})",
                row.kind
            ));
            return info;
        };
        info.kind = kind;
        info.name = stem(&path);
        let lines = self.lines.borrow();
        info.unsaved = lines.held(&path).is_some();
        info.undoable = lines.undoable(&path);
        drop(lines);
        info.elsewhere = parent(&path) != self.settings.dir;
        if kind == PlaylistKind::Filter {
            match self.parsed_filters(&path) {
                Ok((filters, file)) => {
                    info.filters = filters.lines.len();
                    info.modified = Some(file.modified);
                    match self.matched(&path) {
                        Ok((_, matched)) => {
                            info.tracks = matched.tracks.len();
                            info.duration = matched
                                .tracks
                                .iter()
                                .filter_map(|track| track.duration)
                                .sum();
                        }
                        Err(error) => info.problem = Some(error.to_string()),
                    }
                }
                Err(error) => info.problem = Some(problem(&error)),
            }
            info.file = Some(path);
            return info;
        }
        let entries = self
            .parsed(&path)
            .map_err(|error| problem(&error))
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
        match self.listed(playlist)? {
            (PlaylistKind::M3u, path) => self.file_entries(&path),
            (PlaylistKind::Filter, _) => Ok(Vec::new()),
        }
    }

    fn filters(&self, playlist: PlaylistId) -> Result<Vec<FilterEntry>, LibraryError> {
        let path = match self.listed(playlist)? {
            (PlaylistKind::M3u, _) => return Ok(Vec::new()),
            (PlaylistKind::Filter, path) => path,
        };
        let (filters, matched) = self.matched(&path)?;
        Ok(filters
            .lines
            .iter()
            .zip(&matched.adds)
            .map(|(line, adds)| FilterEntry {
                line: line.line,
                text: line.text.clone(),
                adds: adds.clone(),
            })
            .collect())
    }

    fn file_named(&self, name: &str, kind: PlaylistKind) -> Option<PathBuf> {
        self.file_in_dir(playlist::valid_name(name)?, kind)
    }

    fn tracks(&self, playlist: PlaylistId) -> Result<PlaylistTracks, LibraryError> {
        let (kind, path) = self.listed(playlist)?;
        self.tracks_of(kind, &path)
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

/// `your 3 changes weren't saved`.
fn unsaved_text(changes: usize) -> String {
    if changes == 1 {
        "your change wasn't saved".to_owned()
    } else {
        format!("your {changes} changes weren't saved")
    }
}

/// Why a playlist's file couldn't be read, as its row says it.
fn problem(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::NotFound => "not found".to_owned(),
        _ => error.to_string(),
    }
}

/// Refuses to write a filter to the playlist at `path` unless it's a filter playlist.
fn refuse_tracks(path: &Path) -> Result<(), PlaylistError> {
    match PlaylistKind::of(path) {
        Some(PlaylistKind::Filter) => Ok(()),
        _ => Err(PlaylistError::NotFilters(stem(path))),
    }
}

/// Refuses to write tracks to the filter playlist at `path`.
fn refuse_filters(path: &Path) -> Result<(), PlaylistError> {
    match PlaylistKind::of(path) {
        Some(PlaylistKind::Filter) => Err(PlaylistError::NotM3u(stem(path))),
        _ => Ok(()),
    }
}

/// `name`, trimmed, if it can be a playlist's file name.
fn valid_name(name: &str) -> Result<&str, PlaylistError> {
    playlist::valid_name(name).ok_or_else(|| PlaylistError::BadName(name.to_owned()))
}

/// The playlist files (`.m3u`, `.m3u8`, `.flt`) in `dir` and its subfolders, in natural order
/// by path.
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
            } else if PlaylistKind::of(&path).is_some() && path.is_file() {
                found.push(path);
            }
        }
    }
    found.sort_by(|a, b| natural_cmp(&a.to_string_lossy(), &b.to_string_lossy()));
    found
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
