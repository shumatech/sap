// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Writing tag edits to library tracks and updating the library (DESIGN.md §4.11).
//!
//! The edits are planned first: each track with its other copies, an artist rename as each
//! track with a value of the artist's name. Then each directory in turn: the files are written
//! (outside any transaction, since a network mount can take a while), read back, and the
//! directory is rewritten as a scan rewrites one, in one transaction, so album artists, albums
//! and years are resolved again and duplicates re-ranked. A failure stops only its own file; the
//! directories before it are kept.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use sap_core::dedup::normalize;
use sap_core::model::{ArtistId, Locator, SourceId, TagEdit, TagField, Track, TrackId};
use sap_core::ports::{CancelToken, ChangeToken, SourceProvider};

use crate::db::{DbError, LibraryDb};
use crate::scanner::plan::locator_key;
use crate::scanner::{Failed, chain, put_directory};
use crate::tags::TagWriter;

/// What to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrackEdits {
    /// These edits to a track, and to its other copies.
    Track {
        /// The track.
        track: TrackId,
        /// The edits.
        edits: Vec<TagEdit>,
    },
    /// An artist renamed across the library: each album artist, artist and credited artist
    /// value that is the artist's name (as the library groups names) becomes `name`, the others
    /// staying as they are (DESIGN.md §3.6a). Credits such as *A feat. B* aren't touched.
    Rename {
        /// The artist.
        artist: ArtistId,
        /// The new name.
        name: String,
    },
}

/// How a tag write is going.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TagsProgress {
    /// Files to write.
    pub total: usize,
    /// Files done, written or not.
    pub done: usize,
}

/// What a tag write did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TagsReport {
    /// Files written and updated in the library.
    pub written: usize,
    /// Files that weren't, and why. The library keeps their rows as they were.
    pub failed: Vec<Failed>,
}

/// What reading files again did (DESIGN.md §3.6b).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RereadReport {
    /// Files read and updated in the library.
    pub read: usize,
    /// Files that weren't, and why. The library keeps their rows as they were.
    pub failed: Vec<Failed>,
}

/// The provider for a source that can write tags, or `None`.
pub(crate) type Writable<'a> = &'a dyn Fn(SourceId) -> Option<Box<dyn SourceProvider>>;

/// The provider for a source, or `None` when there isn't one.
pub(crate) type Readable<'a> = &'a dyn Fn(SourceId) -> Option<Box<dyn SourceProvider>>;

/// How often progress is reported, at most.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

/// What to do to one file.
#[derive(Debug, Clone)]
enum Change {
    Edits(Vec<TagEdit>),
    Rename { key: String, name: String },
}

/// One file to write.
#[derive(Debug)]
struct Planned {
    locator: String,
    change: Change,
}

/// Writes `edits` to their files and the library, reporting progress as it goes. Stops between
/// files when `cancel` fires (when the service shuts down).
///
/// # Errors
///
/// SQLite fails while planning. Failures after that are per file, in the report.
pub(crate) fn write_tags(
    db: &mut LibraryDb,
    edits: &[TrackEdits],
    writable: Writable<'_>,
    cancel: &CancelToken,
    progress: &mut dyn FnMut(TagsProgress),
) -> Result<TagsReport, DbError> {
    let plan = plan(db, edits)?;
    let mut done = TagsProgress {
        total: plan.values().map(Vec::len).sum(),
        done: 0,
    };
    progress(done);
    let mut last = Instant::now();
    let mut report = TagsReport::default();
    for ((source, directory), files) in plan {
        if cancel.is_cancelled() {
            break;
        }
        let count = files.len();
        write_directory(db, writable, source, &directory, files, &mut report);
        done.done += count;
        if last.elapsed() >= PROGRESS_INTERVAL || done.done == done.total {
            progress(done);
            last = Instant::now();
        }
    }
    Ok(report)
}

/// Every file to write, by source and directory, each once: a track's copies get its edits, and
/// a rename reaches every track that might carry the name.
fn plan(
    db: &mut LibraryDb,
    edits: &[TrackEdits],
) -> Result<BTreeMap<(SourceId, String), Vec<Planned>>, DbError> {
    let write = db.write()?;
    let mut changes: BTreeMap<TrackId, Change> = BTreeMap::new();
    for edit in edits {
        match edit {
            TrackEdits::Track { track, edits } => {
                for copy in write.with_copies(&[*track])? {
                    changes
                        .entry(copy)
                        .or_insert_with(|| Change::Edits(edits.clone()));
                }
            }
            TrackEdits::Rename { artist, name } => {
                let Some((key, tracks)) = write.artist_tracks(*artist)? else {
                    continue;
                };
                for track in tracks {
                    changes.entry(track).or_insert_with(|| Change::Rename {
                        key: key.clone(),
                        name: name.clone(),
                    });
                }
            }
        }
    }
    let ids: Vec<TrackId> = changes.keys().copied().collect();
    let mut plan: BTreeMap<(SourceId, String), Vec<Planned>> = BTreeMap::new();
    for place in write.places(&ids)? {
        if let Some(change) = changes.remove(&place.track) {
            plan.entry((place.source, place.directory))
                .or_default()
                .push(Planned {
                    locator: place.locator,
                    change,
                });
        }
    }
    // Only read: nothing to commit.
    drop(write);
    Ok(plan)
}

/// Writes one directory's files, then rewrites the directory's rows with the files read back.
fn write_directory(
    db: &mut LibraryDb,
    writable: Writable<'_>,
    source: SourceId,
    directory: &str,
    files: Vec<Planned>,
    report: &mut TagsReport,
) {
    let fail = |report: &mut TagsReport, locator: &str, error: String| {
        tracing::warn!(location = %locator, %error, "couldn't write the tags");
        report.failed.push(Failed {
            location: locator.to_owned(),
            error,
        });
    };
    let Some(provider) = writable(source) else {
        for file in &files {
            fail(
                report,
                &file.locator,
                "its source can't write tags".to_owned(),
            );
        }
        return;
    };
    let rows = match directory_rows(db, source, directory) {
        Ok(rows) => rows,
        Err(error) => {
            for file in &files {
                fail(report, &file.locator, chain(&error));
            }
            return;
        }
    };
    let writer = TagWriter::new();
    let mut written: Vec<(String, (Track, ChangeToken))> = Vec::new();
    for file in files {
        let Some((track, _)) = rows.get(&file.locator) else {
            fail(
                report,
                &file.locator,
                "it's no longer in the library".to_owned(),
            );
            continue;
        };
        let edits = match file.change {
            Change::Edits(edits) => edits,
            Change::Rename { key, name } => rename(track, &key, &name),
        };
        if edits.is_empty() {
            continue;
        }
        let path = PathBuf::from(&file.locator);
        if let Err(error) = writer.write(&path, &edits) {
            fail(report, &file.locator, chain(&error));
            continue;
        }
        match read_back(&*provider, path) {
            Ok(read) => written.push((file.locator, read)),
            // The file has the edits; a rescan will bring the library up to date.
            Err(error) => fail(report, &file.locator, format!("written, but {error}")),
        }
    }
    if written.is_empty() {
        return;
    }
    let count = written.len();
    match put_written(db, source, directory, written) {
        Ok(()) => report.written += count,
        Err((locators, error)) => {
            let error = format!(
                "written, but the library couldn't be updated: {}",
                chain(&error)
            );
            for locator in locators {
                fail(report, &locator, error.clone());
            }
        }
    }
}

/// The file at `path` read back, with its size and modification time.
fn read_back(provider: &dyn SourceProvider, path: PathBuf) -> Result<(Track, ChangeToken), String> {
    let metadata = fs::metadata(&path).map_err(|error| chain(&error))?;
    let modified = metadata.modified().map_err(|error| chain(&error))?;
    let token = ChangeToken {
        size: metadata.len(),
        modified,
    };
    let track = provider
        .read(&Locator::File(path))
        .map_err(|error| chain(&error))?;
    Ok((track, token))
}

/// Reads the files at `locators` again, after something outside sap may have changed them (a
/// track or album command, DESIGN.md §3.6b), and rewrites their directories as a tag write does:
/// the art of their albums and artists is forgotten, to be found again. Stops between
/// directories when `cancel` fires.
///
/// # Errors
///
/// SQLite fails while planning. Failures after that are per file, in the report.
pub(crate) fn reread(
    db: &mut LibraryDb,
    locators: &[Locator],
    readable: Readable<'_>,
    cancel: &CancelToken,
) -> Result<RereadReport, DbError> {
    let mut report = RereadReport::default();
    let mut plan: BTreeMap<(SourceId, String), Vec<String>> = BTreeMap::new();
    let write = db.write()?;
    for locator in locators {
        let key = locator_key(locator);
        match write.place_at(&key)? {
            Some(place) => plan
                .entry((place.source, place.directory))
                .or_default()
                .push(place.locator),
            None => report.failed.push(Failed {
                location: key,
                error: "it isn't in the library".to_owned(),
            }),
        }
    }
    // Only read: nothing to commit.
    drop(write);
    for ((source, directory), locators) in plan {
        if cancel.is_cancelled() {
            break;
        }
        reread_directory(db, readable, source, &directory, locators, &mut report);
    }
    Ok(report)
}

/// Reads one directory's files again, then rewrites the directory's rows with them.
fn reread_directory(
    db: &mut LibraryDb,
    readable: Readable<'_>,
    source: SourceId,
    directory: &str,
    locators: Vec<String>,
    report: &mut RereadReport,
) {
    let fail = |report: &mut RereadReport, locator: String, error: String| {
        tracing::warn!(location = %locator, %error, "couldn't read the file again");
        report.failed.push(Failed {
            location: locator,
            error,
        });
    };
    let Some(provider) = readable(source) else {
        for locator in locators {
            fail(report, locator, "its source can't be read".to_owned());
        }
        return;
    };
    let mut read = Vec::new();
    for locator in locators {
        match read_back(&*provider, PathBuf::from(&locator)) {
            Ok(track) => read.push((locator, track)),
            Err(error) => fail(report, locator, error),
        }
    }
    if read.is_empty() {
        return;
    }
    let count = read.len();
    match put_written(db, source, directory, read) {
        Ok(()) => report.read += count,
        Err((locators, error)) => {
            let error = format!("the library couldn't be updated: {}", chain(&error));
            for locator in locators {
                fail(report, locator, error.clone());
            }
        }
    }
}

/// A directory's rows, by locator.
fn directory_rows(
    db: &mut LibraryDb,
    source: SourceId,
    directory: &str,
) -> Result<HashMap<String, (Track, ChangeToken)>, DbError> {
    let write = db.write()?;
    let rows = write.directory_tracks(source, directory)?;
    drop(write);
    Ok(rows
        .into_iter()
        .map(|(track, token)| (locator_key(&track.locator), (track, token)))
        .collect())
}

/// Rewrites a directory with the files written in place of their rows, as a scan would.
fn put_written(
    db: &mut LibraryDb,
    source: SourceId,
    directory: &str,
    written: Vec<(String, (Track, ChangeToken))>,
) -> Result<(), (Vec<String>, DbError)> {
    let locators: Vec<String> = written.iter().map(|(locator, _)| locator.clone()).collect();
    let put = |db: &mut LibraryDb| -> Result<(), DbError> {
        let write = db.write()?;
        write.forget_directory_art(source, directory)?;
        let mut tracks: BTreeMap<String, (Track, ChangeToken)> = write
            .directory_tracks(source, directory)?
            .into_iter()
            .map(|(track, token)| (locator_key(&track.locator), (track, token)))
            .collect();
        tracks.extend(written);
        put_directory(&write, source, tracks)?;
        write.forget_directory_art(source, directory)?;
        write.retitle_albums()?;
        write.remove_orphans()?;
        write.commit()
    };
    put(db).map_err(|error| (locators, error))
}

/// The edits that rename the artist whose key is `key` to `name` on `track`: each album artist,
/// artist and credited artist value equal to it by key becomes `name`. Credits get their own
/// edit only when they differ from the artist's values (a separate `ARTISTS` tag); otherwise the
/// Artist edit carries them. A track with no such value gets none.
/// Whether one of `track`'s album artist, artist or credited artist values is the artist with
/// `key`: whether renaming it would change the track.
pub(crate) fn names(track: &Track, key: &str) -> bool {
    let split = |text: &Option<String>| {
        text.as_deref()
            .map(|text| text.split("; ").map(str::to_owned).collect::<Vec<_>>())
            .unwrap_or_default()
    };
    split(&track.album_artist)
        .iter()
        .chain(&split(&track.artist))
        .chain(&track.artists)
        .any(|value| normalize(value) == key)
}

pub(crate) fn rename(track: &Track, key: &str, name: &str) -> Vec<TagEdit> {
    let swap = |values: &[String]| -> Option<Vec<String>> {
        if !values.iter().any(|value| normalize(value) == key) {
            return None;
        }
        let mut renamed: Vec<String> = Vec::with_capacity(values.len());
        for value in values {
            let value = if normalize(value) == key {
                name.to_owned()
            } else {
                value.clone()
            };
            // Two spellings of one artist become one value.
            if !renamed.contains(&value) {
                renamed.push(value);
            }
        }
        Some(renamed)
    };
    let split = |text: &Option<String>| -> Vec<String> {
        text.as_deref()
            .map(|text| text.split("; ").map(str::to_owned).collect())
            .unwrap_or_default()
    };
    let mut edits = Vec::new();
    if let Some(values) = swap(&split(&track.album_artist)) {
        edits.push(TagEdit::set(TagField::AlbumArtist, values));
    }
    let artist = split(&track.artist);
    if let Some(values) = swap(&artist) {
        edits.push(TagEdit::set(TagField::Artist, values));
    }
    if track.artists != artist
        && let Some(values) = swap(&track.artists)
    {
        edits.push(TagEdit::set(TagField::Artists, values));
    }
    edits
}

#[cfg(test)]
mod tests;
