// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Listing a folder with several threads. Over a network mount each directory costs a round trip,
//! so walking several at once is what makes a cold listing fast.
//!
//! The walk goes in rounds so that it's deterministic. Round 0 walks the real directories under the
//! root. Symlinked directories found along the way wait for the next round, where they're sorted
//! and each claims its target in that order; a target already listed is skipped. So a directory
//! reachable both ways is always listed under its real path, and locators stay the same from scan
//! to scan.

use std::collections::HashSet;
use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use sap_core::model::Locator;
use sap_core::ports::{
    CancelToken, ChangeToken, Listing, SkipReason, Skipped, SourceError, SourceItem,
};

use super::is_audio;

/// How many directories are listed at once.
const THREADS: usize = 8;

/// Lists every audio file under `root`, which must be a directory.
pub(super) fn walk(root: &Path, cancel: &CancelToken) -> Result<Listing, SourceError> {
    let seen = Mutex::new(HashSet::new());
    let mut listing = Listing::default();
    let mut links = vec![root.to_path_buf()];
    while !links.is_empty() {
        links.sort();
        let mut trees = Vec::new();
        for dir in links {
            match fs::metadata(&dir).and_then(|metadata| dir_id(&dir, &metadata)) {
                Ok(id) if lock(&seen).insert(id) => trees.push(dir),
                Ok(_) => skip(&mut listing.skipped, &dir, SkipReason::AlreadyListed),
                Err(error) => skip(&mut listing.skipped, &dir, SkipReason::Unreadable(error)),
            }
        }
        let found = walk_trees(trees, &seen, cancel);
        cancel.check()?;
        listing.items.extend(found.items);
        listing.skipped.extend(found.skipped);
        links = found.links;
    }
    listing.items.sort_by(|a, b| a.locator.cmp(&b.locator));
    listing.skipped.sort_by(|a, b| a.location.cmp(&b.location));
    Ok(listing)
}

/// What some directories held.
#[derive(Default)]
struct Found {
    items: Vec<SourceItem>,
    skipped: Vec<Skipped>,
    /// Symlinked directories, for the next round.
    links: Vec<PathBuf>,
}

/// Directories waiting to be listed, and how many are being listed now.
struct Queue {
    dirs: Vec<PathBuf>,
    busy: usize,
}

/// Walks the real directories under each of `trees`, which are already claimed in `seen`.
fn walk_trees(trees: Vec<PathBuf>, seen: &Mutex<HashSet<DirId>>, cancel: &CancelToken) -> Found {
    let queue = Mutex::new(Queue {
        dirs: trees,
        busy: 0,
    });
    let changed = Condvar::new();
    let mut found = Found::default();
    thread::scope(|scope| {
        let workers: Vec<_> = (0..THREADS)
            .map(|_| scope.spawn(|| worker(&queue, &changed, seen, cancel)))
            .collect();
        for worker in workers {
            let part = worker
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            found.items.extend(part.items);
            found.skipped.extend(part.skipped);
            found.links.extend(part.links);
        }
    });
    found
}

/// Lists directories from the queue until it's empty and no other worker can add to it.
fn worker(
    queue: &Mutex<Queue>,
    changed: &Condvar,
    seen: &Mutex<HashSet<DirId>>,
    cancel: &CancelToken,
) -> Found {
    let mut found = Found::default();
    loop {
        let dir = {
            let mut state = lock(queue);
            loop {
                if cancel.is_cancelled() {
                    state.dirs.clear();
                }
                if let Some(dir) = state.dirs.pop() {
                    state.busy += 1;
                    break dir;
                }
                if state.busy == 0 {
                    changed.notify_all();
                    return found;
                }
                state = changed.wait(state).unwrap_or_else(PoisonError::into_inner);
            }
        };
        let mut subdirs = Vec::new();
        list_directory(&dir, seen, &mut found, &mut subdirs);
        let mut state = lock(queue);
        state.dirs.extend(subdirs);
        state.busy -= 1;
        changed.notify_all();
    }
}

/// Lists one directory: audio files become items, real subdirectories are claimed and queued,
/// and symlinked ones wait for the next round. Hidden entries (`.name`) are skipped. Only audio
/// files, symlinks and directories cost a `stat`; the directory listing says what else is there.
fn list_directory(
    dir: &Path,
    seen: &Mutex<HashSet<DirId>>,
    found: &mut Found,
    subdirs: &mut Vec<PathBuf>,
) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => return skip(&mut found.skipped, dir, SkipReason::Unreadable(error)),
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                skip(&mut found.skipped, dir, SkipReason::Unreadable(error));
                continue;
            }
        };
        if entry.file_name().as_encoded_bytes().starts_with(b".") {
            continue;
        }
        let path = entry.path();
        let kind = match entry.file_type() {
            Ok(kind) => kind,
            Err(error) => {
                skip(&mut found.skipped, &path, SkipReason::Unreadable(error));
                continue;
            }
        };
        if kind.is_symlink() {
            // Follows the link, so a dangling one is unreadable.
            match fs::metadata(&path) {
                Ok(metadata) if metadata.is_dir() => found.links.push(path),
                Ok(metadata) if metadata.is_file() && is_audio(&path) => {
                    file(found, path, &metadata);
                }
                Ok(_) => {}
                Err(error) => skip(&mut found.skipped, &path, SkipReason::Unreadable(error)),
            }
        } else if kind.is_dir() {
            match entry
                .metadata()
                .and_then(|metadata| dir_id(&path, &metadata))
            {
                Ok(id) if lock(seen).insert(id) => subdirs.push(path),
                // Only a bind mount makes one real directory appear twice.
                Ok(_) => skip(&mut found.skipped, &path, SkipReason::AlreadyListed),
                Err(error) => skip(&mut found.skipped, &path, SkipReason::Unreadable(error)),
            }
        } else if kind.is_file() && is_audio(&path) {
            match entry.metadata() {
                Ok(metadata) => file(found, path, &metadata),
                Err(error) => skip(&mut found.skipped, &path, SkipReason::Unreadable(error)),
            }
        }
    }
}

/// Adds an audio file.
fn file(found: &mut Found, path: PathBuf, metadata: &Metadata) {
    if path.to_str().is_none() {
        return skip(&mut found.skipped, &path, SkipReason::NotUtf8);
    }
    match metadata.modified() {
        Ok(modified) => found.items.push(SourceItem {
            locator: Locator::File(path),
            token: ChangeToken {
                size: metadata.len(),
                modified,
            },
        }),
        Err(error) => skip(&mut found.skipped, &path, SkipReason::Unreadable(error)),
    }
}

fn skip(skipped: &mut Vec<Skipped>, path: &Path, reason: SkipReason) {
    skipped.push(Skipped {
        location: path.display().to_string(),
        reason,
    });
}

/// Locks a mutex, carrying on if another walker panicked: the panic is re-raised when its thread
/// is joined.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Identifies a directory however it's reached.
#[cfg(unix)]
type DirId = (u64, u64);

/// The device and inode: no extra system calls, given the metadata.
#[cfg(unix)]
#[expect(clippy::unnecessary_wraps, reason = "fallible on other platforms")]
fn dir_id(_: &Path, metadata: &Metadata) -> io::Result<DirId> {
    use std::os::unix::fs::MetadataExt as _;
    Ok((metadata.dev(), metadata.ino()))
}

/// Identifies a directory however it's reached.
#[cfg(not(unix))]
type DirId = PathBuf;

/// The canonical path, where there are no inode numbers.
#[cfg(not(unix))]
fn dir_id(path: &Path, _: &Metadata) -> io::Result<DirId> {
    fs::canonicalize(path)
}
