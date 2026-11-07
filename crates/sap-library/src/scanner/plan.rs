// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! [`ScanPlan`]: what a scan has to do, from a source's listing and its rows in the library.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use sap_core::model::{Locator, TrackId};
use sap_core::ports::{Skipped, SourceItem};

use crate::write::Stored;

/// Whether a scan re-reads everything.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ScanMode {
    /// Reads only new and changed files: those whose size or mtime differ from their rows.
    #[default]
    Incremental,
    /// Reads every file, for tags edited by a tool that kept the mtime.
    Full,
}

/// The diff of a listing against a source's rows.
#[derive(Debug, Default)]
pub struct ScanPlan {
    /// Items to read: new and changed ones, or every one in a full scan, in listing order.
    pub read: Vec<SourceItem>,
    /// Rows whose files are gone, with their locators.
    pub removed: Vec<(TrackId, String)>,
    /// Items with no row.
    pub added: usize,
    /// Items whose row is out of date, or every item with a row in a full scan.
    pub changed: usize,
    /// Items whose row is up to date (none in a full scan).
    pub unchanged: usize,
    /// Rows not listed but kept, because they're under something the listing skipped, such as a
    /// directory that couldn't be read this time.
    pub kept: usize,
}

impl ScanPlan {
    /// The plan for `items`, given the source's rows by locator (`stored`) and what the listing
    /// skipped.
    #[must_use]
    pub fn new(
        items: Vec<SourceItem>,
        skipped: &[Skipped],
        stored: &HashMap<String, Stored>,
        mode: ScanMode,
    ) -> Self {
        let mut plan = Self::default();
        let mut listed = HashSet::new();
        for item in items {
            let key = locator_key(&item.locator);
            match stored.get(&key) {
                None => plan.added += 1,
                Some(row) if mode == ScanMode::Full || row.token != item.token => plan.changed += 1,
                Some(_) => {
                    plan.unchanged += 1;
                    listed.insert(key);
                    continue;
                }
            }
            listed.insert(key);
            plan.read.push(item);
        }
        let skipped: Vec<&Path> = skipped
            .iter()
            .map(|skipped| Path::new(&skipped.location))
            .collect();
        for (locator, row) in stored {
            if listed.contains(locator) {
                continue;
            }
            if skipped
                .iter()
                .any(|path| Path::new(locator).starts_with(path))
            {
                plan.kept += 1;
            } else {
                plan.removed.push((row.id, locator.clone()));
            }
        }
        plan.removed.sort_by(|a, b| a.1.cmp(&b.1));
        plan
    }
}

/// A locator as the `tracks.locator` column stores it.
pub(crate) fn locator_key(locator: &Locator) -> String {
    let Locator::File(path) = locator;
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime};

    use sap_core::ports::{ChangeToken, SkipReason};

    use super::*;

    fn token(size: u64) -> ChangeToken {
        ChangeToken {
            size,
            modified: SystemTime::UNIX_EPOCH + Duration::from_secs(100),
        }
    }

    fn item(path: &str, size: u64) -> SourceItem {
        SourceItem {
            locator: Locator::File(PathBuf::from(path)),
            token: token(size),
        }
    }

    fn stored(rows: &[(&str, u64)]) -> HashMap<String, Stored> {
        (1..)
            .zip(rows)
            .map(|(id, (path, size))| {
                (
                    (*path).to_owned(),
                    Stored {
                        id: TrackId(id),
                        token: token(*size),
                    },
                )
            })
            .collect()
    }

    fn read(plan: &ScanPlan) -> Vec<String> {
        plan.read
            .iter()
            .map(|item| item.locator.to_string())
            .collect()
    }

    #[test]
    fn new_changed_unchanged_and_removed() {
        let rows = stored(&[
            ("/m/same.flac", 1),
            ("/m/changed.flac", 1),
            ("/m/gone.flac", 1),
        ]);
        let items = vec![
            item("/m/changed.flac", 2),
            item("/m/new.flac", 1),
            item("/m/same.flac", 1),
        ];
        let plan = ScanPlan::new(items, &[], &rows, ScanMode::Incremental);
        assert_eq!(read(&plan), ["/m/changed.flac", "/m/new.flac"]);
        assert_eq!((plan.added, plan.changed, plan.unchanged), (1, 1, 1));
        assert_eq!(plan.removed, [(TrackId(3), "/m/gone.flac".to_owned())]);
        assert_eq!(plan.kept, 0);
    }

    #[test]
    fn a_new_mtime_is_a_change() {
        let rows = stored(&[("/m/a.flac", 1)]);
        let mut touched = item("/m/a.flac", 1);
        touched.token.modified += Duration::from_secs(1);
        let plan = ScanPlan::new(vec![touched], &[], &rows, ScanMode::Incremental);
        assert_eq!(plan.changed, 1);
    }

    #[test]
    fn a_full_scan_reads_everything() {
        let rows = stored(&[("/m/same.flac", 1)]);
        let items = vec![item("/m/same.flac", 1), item("/m/new.flac", 1)];
        let plan = ScanPlan::new(items, &[], &rows, ScanMode::Full);
        assert_eq!(read(&plan), ["/m/same.flac", "/m/new.flac"]);
        assert_eq!((plan.added, plan.changed, plan.unchanged), (1, 1, 0));
    }

    #[test]
    fn rows_under_skipped_paths_are_kept() {
        let rows = stored(&[
            ("/m/Locked/a.flac", 1),
            ("/m/Locked Out/b.flac", 1),
            ("/m/flaky.flac", 1),
        ]);
        let skipped = [
            Skipped {
                location: "/m/Locked".to_owned(),
                reason: SkipReason::Unreadable(std::io::ErrorKind::PermissionDenied.into()),
            },
            Skipped {
                location: "/m/flaky.flac".to_owned(),
                reason: SkipReason::Unreadable(std::io::ErrorKind::Other.into()),
            },
        ];
        let plan = ScanPlan::new(Vec::new(), &skipped, &rows, ScanMode::Incremental);
        assert_eq!(plan.kept, 2);
        assert_eq!(
            plan.removed,
            [(TrackId(2), "/m/Locked Out/b.flac".to_owned())],
            "a prefix of the name isn't a parent directory"
        );
    }
}
