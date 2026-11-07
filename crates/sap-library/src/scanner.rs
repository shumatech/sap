// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! [`Scanner`]: reading a source's items into the library.

use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use sap_core::model::{Locator, SourceId, Track};
use sap_core::ports::{CancelToken, Skipped, SourceError, SourceItem, SourceProvider};

use crate::album_artist;
use crate::db::{DbError, LibraryDb};

/// How a scan is going, for the progress display.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScanProgress {
    /// Items listed.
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
    /// Tracks written.
    pub tracks: usize,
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
    /// The source can't be listed.
    #[error(transparent)]
    Source(SourceError),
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

    /// Scans `provider` into `source`, which must already be in the library, adding or replacing
    /// a row for every item that reads. `progress` is called when the listing is done, at most
    /// once per interval while reading, and at the end.
    ///
    /// # Errors
    ///
    /// The source can't be listed, the scan is cancelled, or the library can't be written.
    pub fn scan(
        &self,
        db: &mut LibraryDb,
        source: SourceId,
        provider: &dyn SourceProvider,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(&ScanProgress),
    ) -> Result<ScanReport, ScanError> {
        let listing = provider.list(cancel)?;
        for skipped in &listing.skipped {
            tracing::warn!(location = %skipped.location, reason = %skipped.reason, "skipped");
        }
        let mut report = ScanReport {
            skipped: listing.skipped,
            ..ScanReport::default()
        };
        let mut reporter = Reporter::new(listing.items.len(), self.interval, progress);
        reporter.emit();

        for batch in batches(&listing.items, self.batch) {
            let items: Vec<&SourceItem> = batch.iter().flatten().copied().collect();
            let mut results = self
                .read(provider, &items, cancel, &mut reporter)
                .into_iter();
            cancel.check()?;
            let write = db.write()?;
            for directory in batch {
                let mut tracks = Vec::new();
                let mut tokens = Vec::new();
                for (item, result) in directory.iter().zip(results.by_ref()) {
                    match result {
                        Some(Ok(track)) => {
                            tracks.push(track);
                            tokens.push(item.token);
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
                let artists = album_artist::resolve(&tracks);
                for ((track, token), artist) in tracks.iter().zip(tokens).zip(&artists) {
                    write.put_track(source, track, token, artist)?;
                    report.tracks += 1;
                }
            }
            write.commit()?;
        }

        let write = db.write()?;
        write.set_scanned(source, SystemTime::now())?;
        write.commit()?;
        reporter.emit();
        tracing::info!(
            tracks = report.tracks,
            skipped = report.skipped.len(),
            failed = report.failed.len(),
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

/// `items` grouped by directory, in path order, and the directories grouped into batches of at
/// least `size` items (the last can be smaller). A directory is never split.
fn batches(items: &[SourceItem], size: usize) -> Vec<Vec<Vec<&SourceItem>>> {
    let mut directories: BTreeMap<Option<&Path>, Vec<&SourceItem>> = BTreeMap::new();
    for item in items {
        let Locator::File(path) = &item.locator;
        directories.entry(path.parent()).or_default().push(item);
    }
    let mut batches = Vec::new();
    let mut batch: Vec<Vec<&SourceItem>> = Vec::new();
    let mut count = 0;
    for directory in directories.into_values() {
        count += directory.len();
        batch.push(directory);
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

/// An error and its sources, joined with `: `.
fn chain(error: &dyn Error) -> String {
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
