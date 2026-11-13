// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The changes made to playlists' lines (DESIGN.md §3.8 *Deleting a line*, *Undoing line
//! changes*): a file's changed bytes, held until they're written, and the versions before each
//! change, for undo. Nothing here reads or writes a file; the store does, and says what it found.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash as _, Hasher as _};
use std::path::{Path, PathBuf};

use sap_core::ports::PreviewLine;

/// How many changes a playlist's history keeps, as the queue's undo does.
pub(super) const HISTORY: usize = 50;

/// What an undo put back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Undone {
    /// The line's place in the preview, counting from 0.
    pub index: usize,
    /// The line as it came back.
    pub line: PreviewLine,
    /// Whether there's more to undo.
    pub more: bool,
}

/// What [`LineChanges::undo`] did.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Undo {
    /// There was nothing to undo.
    Nothing,
    /// The file changed on disk since sap last wrote it, so the history was dropped.
    Stale,
    /// The playlist is back as it was before its last change.
    Done(Undone),
}

/// A version of a file from before a change, and the line the change took away.
#[derive(Debug)]
struct Version {
    bytes: Vec<u8>,
    index: usize,
    line: PreviewLine,
}

/// One file's changes.
#[derive(Debug)]
struct Changes {
    /// The changed bytes, while they're held.
    held: Option<Vec<u8>>,
    /// The digest of the file as sap last knew it on disk: what the held bytes were made from,
    /// and what the history is good for.
    base: u64,
    /// How many changes the held bytes have.
    count: usize,
    /// Goes up with each change, for the reads of the held bytes.
    generation: u64,
    /// The versions before each change, the last change's last.
    history: VecDeque<Version>,
}

/// Every playlist's line changes, by file.
#[derive(Debug, Default)]
pub(super) struct LineChanges {
    files: HashMap<PathBuf, Changes>,
    /// The last change's generation.
    generation: u64,
}

impl LineChanges {
    /// The bytes held for the file at `path`, if any.
    pub(super) fn held(&self, path: &Path) -> Option<&[u8]> {
        self.files.get(path)?.held.as_deref()
    }

    /// The generation of the bytes held for `path`: 0 when there are none.
    pub(super) fn generation(&self, path: &Path) -> u64 {
        self.files
            .get(path)
            .filter(|changes| changes.held.is_some())
            .map_or(0, |changes| changes.generation)
    }

    /// Whether any file has changes held.
    pub(super) fn any_held(&self) -> bool {
        self.files.values().any(|changes| changes.held.is_some())
    }

    /// The files with changes held.
    pub(super) fn held_paths(&self) -> Vec<PathBuf> {
        self.files
            .iter()
            .filter(|(_, changes)| changes.held.is_some())
            .map(|(path, _)| path.clone())
            .collect()
    }

    /// Whether the file at `path` has a change to undo.
    pub(super) fn undoable(&self, path: &Path) -> bool {
        self.files
            .get(path)
            .is_some_and(|changes| !changes.history.is_empty())
    }

    /// The bytes held for `path` and the digest of the file they were made from, to write them.
    pub(super) fn to_write(&self, path: &Path) -> Option<(&[u8], u64)> {
        let changes = self.files.get(path)?;
        Some((changes.held.as_deref()?, changes.base))
    }

    /// Holds `after` for the file at `path`, changed from `before` (its held bytes, else the
    /// file's) by taking away the preview's line `index`, `line`.
    pub(super) fn hold(
        &mut self,
        path: &Path,
        before: Vec<u8>,
        after: Vec<u8>,
        index: usize,
        line: PreviewLine,
    ) {
        let generation = self.next_generation();
        let changes = self.record(path, before, index, line);
        changes.count = if changes.held.is_some() {
            changes.count + 1
        } else {
            1
        };
        changes.held = Some(after);
        changes.generation = generation;
    }

    /// The file at `path` was written from `before` (nothing held) to `after`, its line `index`,
    /// `line`, saved over: undoing puts `before` back.
    pub(super) fn saved_over(
        &mut self,
        path: &Path,
        before: Vec<u8>,
        after: &[u8],
        index: usize,
        line: PreviewLine,
    ) {
        self.record(path, before, index, line).base = digest(after);
    }

    /// The bytes held for `path` were written. The history stays.
    pub(super) fn written(&mut self, path: &Path) {
        if let Some(changes) = self.files.get_mut(path)
            && let Some(bytes) = changes.held.take()
        {
            changes.base = digest(&bytes);
            changes.count = 0;
        }
        self.tidy(path);
    }

    /// Drops what's held for `path` and its history. The answer is how many changes were held.
    pub(super) fn discard(&mut self, path: &Path) -> usize {
        self.files.remove(path).map_or(0, |changes| {
            if changes.held.is_some() {
                changes.count
            } else {
                0
            }
        })
    }

    /// The file at `from` is at `to` now, its history with it. Nothing may be held for it.
    pub(super) fn moved(&mut self, from: &Path, to: &Path) {
        if let Some(changes) = self.files.remove(from) {
            self.files.insert(to.to_owned(), changes);
        }
    }

    /// Undoes the last change to the file at `path`. `on_disk` is the file's bytes as they are
    /// now, needed when nothing's held, to tell whether the history is still good for it.
    pub(super) fn undo(&mut self, path: &Path, on_disk: impl FnOnce() -> Option<Vec<u8>>) -> Undo {
        let generation = self.next_generation();
        let Some(changes) = self.files.get_mut(path) else {
            return Undo::Nothing;
        };
        if changes.history.is_empty() {
            return Undo::Nothing;
        }
        if changes.held.is_none() && on_disk().map(|bytes| digest(&bytes)) != Some(changes.base) {
            self.files.remove(path);
            return Undo::Stale;
        }
        let Some(version) = changes.history.pop_back() else {
            return Undo::Nothing;
        };
        if digest(&version.bytes) == changes.base {
            // Back as the file is: nothing to write.
            changes.held = None;
            changes.count = 0;
        } else {
            changes.count = if changes.held.is_some() {
                changes.count.saturating_sub(1).max(1)
            } else {
                1
            };
            changes.held = Some(version.bytes);
        }
        changes.generation = generation;
        let more = !changes.history.is_empty();
        self.tidy(path);
        Undo::Done(Undone {
            index: version.index,
            line: version.line,
            more,
        })
    }

    /// The changes for `path` with a version, `before` taking away `line`, on its history.
    /// A history made for a file that has changed on disk since (`before` isn't what sap
    /// last knew of it, and nothing's held) is dropped first.
    fn record(
        &mut self,
        path: &Path,
        before: Vec<u8>,
        index: usize,
        line: PreviewLine,
    ) -> &mut Changes {
        let base = digest(&before);
        let changes = self
            .files
            .entry(path.to_owned())
            .or_insert_with(|| Changes {
                held: None,
                base,
                count: 0,
                generation: 0,
                history: VecDeque::new(),
            });
        if changes.held.is_none() && changes.base != base {
            changes.base = base;
            changes.history.clear();
        }
        if changes.history.len() == HISTORY {
            changes.history.pop_front();
        }
        changes.history.push_back(Version {
            bytes: before,
            index,
            line,
        });
        changes
    }

    /// Forgets `path` once it has nothing held and nothing to undo.
    fn tidy(&mut self, path: &Path) {
        if self
            .files
            .get(path)
            .is_some_and(|changes| changes.held.is_none() && changes.history.is_empty())
        {
            self.files.remove(path);
        }
    }

    fn next_generation(&mut self) -> u64 {
        self.generation += 1;
        self.generation
    }
}

/// A digest of a file's bytes, to tell whether it changed.
pub(super) fn digest(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}
