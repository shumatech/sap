// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! [`Scanner`]: reading a source's items into the library.

pub(crate) mod plan;

use std::collections::{BTreeMap, HashMap};
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use sap_core::model::{Locator, SourceId, SourceStatus, Track, TrackId};
use sap_core::ports::{CancelToken, ChangeToken, Skipped, SourceError, SourceItem, SourceProvider};

use self::plan::locator_key;
pub use self::plan::{ScanMode, ScanPlan};
use crate::album;
use crate::db::{DbError, LibraryDb, columns};
use crate::write::Stored;

/// How a scan is going, for the progress display.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScanProgress {
    /// Items to read: new and changed ones, or every one in a full scan.
    pub total: usize,
    /// Items read so far, including those that failed.
    pub read: usize,
    /// Items that couldn't be read.
    pub failed: usize,
}

/// An item that couldn't be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed {
    /// Its path or URI.
    pub location: String,
    /// Why, with the underlying errors.
    pub error: String,
}

/// What a scan did.
#[derive(Debug, Default)]
pub struct ScanReport {
    /// Tracks added.
    pub added: usize,
    /// Tracks re-read and replaced.
    pub updated: usize,
    /// Tracks removed because their files are gone.
    pub removed: usize,
    /// Tracks whose files didn't change, so they weren't read.
    pub unchanged: usize,
    /// What the listing skipped: unreadable entries, links to directories already listed, paths
    /// that aren't UTF-8.
    pub skipped: Vec<Skipped>,
    /// Items listed that couldn't be read as audio.
    pub failed: Vec<Failed>,
}

/// Why a scan stopped.
#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    /// Cancelled through its [`CancelToken`]. Batches already written are kept.
    #[error("the scan was cancelled")]
    Cancelled,
    /// The source can't be listed. It's marked missing and its tracks are kept.
    #[error(transparent)]
    Source(SourceError),
    /// The source lists nothing, but has tracks in the library. That's usually an unmounted
    /// share leaving an empty directory behind, so the source is marked missing and its tracks
    /// are kept. Removing the source removes them.
    #[error("{location} has no audio files now, so its {tracks} tracks were kept (is it mounted?)")]
    Emptied {
        /// The source's path or URI.
        location: String,
        /// The tracks kept.
        tracks: usize,
    },
    /// The library couldn't be written.
    #[error(transparent)]
    Db(#[from] DbError),
}

impl From<SourceError> for ScanError {
    fn from(error: SourceError) -> Self {
        match error {
            SourceError::Cancelled => Self::Cancelled,
            other => Self::Source(other),
        }
    }
}

/// Reads every item of a source into the library: lists it, reads tags with several threads,
/// resolves album artists per directory (DESIGN.md §3.6), and writes in batched transactions.
/// Items that can't be read are logged and reported, and the scan goes on.
#[derive(Debug, Clone)]
pub struct Scanner {
    threads: usize,
    batch: usize,
    interval: Duration,
}

impl Default for Scanner {
    fn default() -> Self {
        Self::new()
    }
}

impl Scanner {
    /// A scanner with 8 reading threads (a 100 Mbps link is full from 4), batches of about 500
    /// tracks, and progress at most 10 times a second.
    #[must_use]
    pub fn new() -> Self {
        Self {
            threads: 8,
            batch: 500,
            interval: Duration::from_millis(100),
        }
    }

    /// How many items are read at once.
    #[must_use]
    pub fn threads(self, threads: usize) -> Self {
        Self {
            threads: threads.max(1),
            ..self
        }
    }

    /// About how many tracks are written per transaction. Directories aren't split, so their
    /// album artists resolve together.
    #[must_use]
    pub fn batch(self, batch: usize) -> Self {
        Self {
            batch: batch.max(1),
            ..self
        }
    }

    /// The least time between progress reports.
    #[must_use]
    pub fn progress_interval(self, interval: Duration) -> Self {
        Self { interval, ..self }
    }

    /// Scans `provider` into `source`, which must already be in the library. Reads new and
    /// changed items (or all of them in a full scan), removes rows whose files are gone, and
    /// rewrites the directories that changed, re-resolving their album artists from the rows and
    /// the files re-read. `progress` is called once the listing is diffed, at most once per
    /// interval while reading, and at the end.
    ///
    /// The source is `scanning` meanwhile, then `ok`; `missing` when it can't be reached or lists
    /// nothing (its tracks are kept); `error` when writing fails; and back to what it was when
    /// cancelled.
    ///
    /// # Errors
    ///
    /// The source can't be listed or lists nothing, the scan is cancelled, or the library can't
    /// be written.
    pub fn scan(
        &self,
        db: &mut LibraryDb,
        source: SourceId,
        provider: &dyn SourceProvider,
        mode: ScanMode,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(&ScanProgress),
    ) -> Result<ScanReport, ScanError> {
        let previous = {
            let write = db.write()?;
            let previous = write.status(source)?;
            write.set_status(source, SourceStatus::Scanning)?;
            write.commit()?;
            previous
        };
        let result = self.run(db, source, provider, mode, cancel, progress);
        let status = match &result {
            Ok(_) => SourceStatus::Ok,
            Err(ScanError::Cancelled) => previous,
            Err(ScanError::Source(_) | ScanError::Emptied { .. }) => SourceStatus::Missing,
            Err(ScanError::Db(_)) => SourceStatus::Error,
        };
        let saved = db.write().and_then(|write| {
            write.set_status(source, status)?;
            write.commit()
        });
        match (result, saved) {
            (Ok(_), Err(error)) => Err(error.into()),
            (result, Err(error)) => {
                tracing::warn!(%error, "couldn't record the source's status");
                result
            }
            (result, Ok(())) => result,
        }
    }

    fn run(
        &self,
        db: &mut LibraryDb,
        source: SourceId,
        provider: &dyn SourceProvider,
        mode: ScanMode,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(&ScanProgress),
    ) -> Result<ScanReport, ScanError> {
        let listing = provider.list(cancel)?;
        for skipped in &listing.skipped {
            tracing::warn!(location = %skipped.location, reason = %skipped.reason, "skipped");
        }
        let stored = {
            let write = db.write()?;
            write.stored(source)?
        };
        if listing.items.is_empty() && !stored.is_empty() {
            return Err(ScanError::Emptied {
                location: provider.info().location,
                tracks: stored.len(),
            });
        }
        let plan = ScanPlan::new(listing.items, &listing.skipped, &stored, mode);
        let mut report = ScanReport {
            unchanged: plan.unchanged,
            skipped: listing.skipped,
            ..ScanReport::default()
        };
        let mut reporter = Reporter::new(plan.read.len(), self.interval, progress);
        reporter.emit();

        for batch in batches(directories(&plan), self.batch) {
            let items: Vec<&SourceItem> = batch
                .iter()
                .flat_map(|(_, work)| work.read.iter().copied())
                .collect();
            let mut results = self
                .read(provider, &items, cancel, &mut reporter)
                .into_iter();
            cancel.check()?;
            let write = db.write()?;
            for (directory, work) in batch {
                let read: Vec<_> = results.by_ref().take(work.read.len()).collect();
                write_directory(
                    &write,
                    source,
                    &directory,
                    &work,
                    read,
                    &stored,
                    &mut report,
                )?;
            }
            write.commit()?;
        }

        let write = db.write()?;
        write.retitle_albums()?;
        write.remove_orphans()?;
        // Artwork files aren't tracks: what was found is searched for again, as it's shown.
        write.forget_source_art(source)?;
        write.set_scanned(source, SystemTime::now())?;
        write.commit()?;
        reporter.emit();
        tracing::info!(
            added = report.added,
            updated = report.updated,
            removed = report.removed,
            unchanged = report.unchanged,
            skipped = report.skipped.len(),
            failed = report.failed.len(),
            kept = plan.kept,
            "scanned"
        );
        Ok(report)
    }

    /// Reads `items` with several threads, reporting progress meanwhile. An item is `None` only
    /// when cancelled before it was read.
    fn read(
        &self,
        provider: &dyn SourceProvider,
        items: &[&SourceItem],
        cancel: &CancelToken,
        reporter: &mut Reporter<'_>,
    ) -> Vec<Option<Result<Track, SourceError>>> {
        let mut results: Vec<Option<Result<Track, SourceError>>> =
            items.iter().map(|_| None).collect();
        let next = AtomicUsize::new(0);
        let (sender, receiver) = mpsc::channel();
        thread::scope(|scope| {
            for _ in 0..self.threads.min(items.len()) {
                let sender = sender.clone();
                let next = &next;
                scope.spawn(move || {
                    while !cancel.is_cancelled() {
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(index) else {
                            break;
                        };
                        if sender.send((index, provider.read(&item.locator))).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(sender);
            loop {
                match receiver.recv_timeout(self.interval.max(Duration::from_millis(1))) {
                    Ok((index, result)) => {
                        reporter.progress.read += 1;
                        reporter.progress.failed += usize::from(result.is_err());
                        results[index] = Some(result);
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                reporter.emit_if_due();
            }
        });
        results
    }
}

/// Calls the progress callback, at most once per interval except when forced.
struct Reporter<'a> {
    progress: ScanProgress,
    interval: Duration,
    last: Instant,
    callback: &'a mut dyn FnMut(&ScanProgress),
}

impl<'a> Reporter<'a> {
    fn new(total: usize, interval: Duration, callback: &'a mut dyn FnMut(&ScanProgress)) -> Self {
        Self {
            progress: ScanProgress {
                total,
                ..ScanProgress::default()
            },
            interval,
            last: Instant::now(),
            callback,
        }
    }

    fn emit(&mut self) {
        (self.callback)(&self.progress);
        self.last = Instant::now();
    }

    fn emit_if_due(&mut self) {
        if self.last.elapsed() >= self.interval {
            self.emit();
        }
    }
}

/// What a scan does in one directory.
#[derive(Debug, Default)]
struct DirectoryWork<'a> {
    /// Items to read.
    read: Vec<&'a SourceItem>,
    /// Rows to remove.
    removed: Vec<TrackId>,
}

/// The directories a plan touches, in path order: those with items to read or rows to remove.
fn directories(plan: &ScanPlan) -> BTreeMap<PathBuf, DirectoryWork<'_>> {
    let mut directories: BTreeMap<PathBuf, DirectoryWork<'_>> = BTreeMap::new();
    for item in &plan.read {
        let Locator::File(path) = &item.locator;
        let directory = path.parent().unwrap_or(Path::new("")).to_owned();
        directories.entry(directory).or_default().read.push(item);
    }
    for (id, locator) in &plan.removed {
        let directory = Path::new(locator)
            .parent()
            .unwrap_or(Path::new(""))
            .to_owned();
        directories.entry(directory).or_default().removed.push(*id);
    }
    directories
}

/// Directories grouped into batches of at least `size` items to read (a directory with only
/// removals counts as one); the last can be smaller. A directory is never split.
fn batches(
    directories: BTreeMap<PathBuf, DirectoryWork<'_>>,
    size: usize,
) -> Vec<Vec<(PathBuf, DirectoryWork<'_>)>> {
    let mut batches = Vec::new();
    let mut batch = Vec::new();
    let mut count = 0;
    for (directory, work) in directories {
        count += work.read.len().max(1);
        batch.push((directory, work));
        if count >= size {
            batches.push(std::mem::take(&mut batch));
            count = 0;
        }
    }
    if !batch.is_empty() {
        batches.push(batch);
    }
    batches
}

/// Rewrites one directory: its rows, minus those removed, with the files re-read replacing their
/// rows (a file that no longer reads keeps its old row), album artists re-resolved over all of
/// them.
fn write_directory(
    write: &crate::WriteConn<'_>,
    source: SourceId,
    directory: &Path,
    work: &DirectoryWork<'_>,
    read: Vec<Option<Result<Track, SourceError>>>,
    stored: &HashMap<String, Stored>,
    report: &mut ScanReport,
) -> Result<(), ScanError> {
    let directory = columns::path_text(directory)?;
    write.forget_directory_art(source, directory)?;
    let mut tracks: BTreeMap<String, (Track, ChangeToken)> = write
        .directory_tracks(source, directory)?
        .into_iter()
        .filter(|(track, _)| !track.id.is_some_and(|id| work.removed.contains(&id)))
        .map(|(track, token)| (locator_key(&track.locator), (track, token)))
        .collect();
    for (item, result) in work.read.iter().zip(read) {
        match result {
            Some(Ok(track)) => {
                let key = locator_key(&item.locator);
                if stored.contains_key(&key) {
                    report.updated += 1;
                } else {
                    report.added += 1;
                }
                tracks.insert(key, (track, item.token));
            }
            Some(Err(error)) => {
                let failed = Failed {
                    location: item.locator.to_string(),
                    error: chain(&error),
                };
                tracing::warn!(location = %failed.location, error = %failed.error, "unreadable");
                report.failed.push(failed);
            }
            None => return Err(ScanError::Cancelled),
        }
    }
    put_directory(write, source, tracks)?;
    write.remove_tracks(&work.removed)?;
    write.forget_directory_art(source, directory)?;
    report.removed += work.removed.len();
    Ok(())
}

/// Writes one directory's tracks, keyed by locator, with their album artists, albums and years
/// resolved over all of them (DESIGN.md §3.6, §4.7): what a scan and a tag edit both do.
///
/// # Errors
///
/// SQLite fails, or a path isn't UTF-8.
pub(crate) fn put_directory(
    write: &crate::WriteConn<'_>,
    source: SourceId,
    tracks: BTreeMap<String, (Track, ChangeToken)>,
) -> Result<(), DbError> {
    let (tracks, tokens): (Vec<Track>, Vec<ChangeToken>) = tracks.into_values().unzip();
    let albums = album::resolve(&tracks);
    for ((track, token), album) in tracks.iter().zip(tokens).zip(&albums) {
        write.put_track(source, track, token, album)?;
    }
    Ok(())
}

/// An error and its sources, joined with `: `.
pub(crate) fn chain(error: &dyn Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

#[cfg(test)]
mod tests;
