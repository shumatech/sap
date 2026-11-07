// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Where a new folder source sits among the existing ones (DESIGN.md §3.9): a folder inside one
//! is refused, and a parent of some offers to merge them into it.

use std::fs;
use std::path::{Path, PathBuf};

use sap_core::model::{SourceId, SourceRow};

use super::FOLDER_KIND;

/// Where a candidate folder sits relative to the existing folder sources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Placement {
    /// It overlaps none of them: add it.
    New,
    /// It's already a source.
    Same(SourceId),
    /// It's inside a source, which already covers it: refuse ("already covered by ~/Music").
    Inside {
        /// The source covering it.
        source: SourceId,
        /// That source's location, for the message.
        location: String,
    },
    /// It contains these sources: offer to merge them into it.
    Contains(Vec<SourceId>),
}

/// Where `candidate` sits among the folder sources in `existing`. Paths are compared after
/// resolving symlinks, so an alias of a source is caught; a source whose folder can't be reached
/// right now is compared by its stored path. Sources of other kinds are ignored.
#[must_use]
pub fn place_folder(candidate: &Path, existing: &[SourceRow]) -> Placement {
    let candidate = resolved(candidate);
    let mut contained = Vec::new();
    for source in existing.iter().filter(|source| source.kind == FOLDER_KIND) {
        let location = resolved(Path::new(&source.location));
        if candidate == location {
            return Placement::Same(source.id);
        }
        if candidate.starts_with(&location) {
            return Placement::Inside {
                source: source.id,
                location: source.location.clone(),
            };
        }
        if location.starts_with(&candidate) {
            contained.push(source.id);
        }
    }
    if contained.is_empty() {
        Placement::New
    } else {
        Placement::Contains(contained)
    }
}

/// The canonical path. For a path that doesn't exist (an unmounted share), the longest part that
/// does is resolved and the rest appended, so it still compares with resolved paths.
fn resolved(path: &Path) -> PathBuf {
    let path: PathBuf = path.components().collect();
    for ancestor in path.ancestors() {
        if let Ok(base) = fs::canonicalize(ancestor) {
            let rest = path.strip_prefix(ancestor).unwrap_or(Path::new(""));
            return base.join(rest);
        }
    }
    path
}

#[cfg(test)]
mod tests {
    use sap_core::model::SourceStatus;
    use tempfile::TempDir;

    use super::*;

    fn row(id: i64, kind: &str, location: &Path) -> SourceRow {
        SourceRow {
            id: SourceId(id),
            kind: kind.to_owned(),
            name: format!("source {id}"),
            location: location.display().to_string(),
            artist_count: 0,
            album_count: 0,
            track_count: 0,
            hidden_count: 0,
            size: 0,
            last_scan: None,
            status: SourceStatus::Ok,
        }
    }

    struct Tree(TempDir);

    impl Tree {
        fn new(dirs: &[&str]) -> Self {
            let tree = Self(tempfile::tempdir().unwrap());
            for dir in dirs {
                fs::create_dir_all(tree.path(dir)).unwrap();
            }
            tree
        }

        fn path(&self, relative: &str) -> PathBuf {
            self.0.path().join(relative)
        }
    }

    #[test]
    fn unrelated_folders_are_new() {
        let tree = Tree::new(&["Music", "Music2", "Other"]);
        let existing = [row(1, FOLDER_KIND, &tree.path("Music"))];
        assert_eq!(place_folder(&tree.path("Other"), &existing), Placement::New);
        assert_eq!(
            place_folder(&tree.path("Music2"), &existing),
            Placement::New,
            "a shared prefix isn't nesting"
        );
        assert_eq!(place_folder(&tree.path("Other"), &[]), Placement::New);
    }

    #[test]
    fn the_same_folder_is_caught_however_it_is_written() {
        let tree = Tree::new(&["Music"]);
        let existing = [row(1, FOLDER_KIND, &tree.path("Music"))];
        for spelling in [
            tree.path("Music"),
            tree.path("Music/"),
            tree.path("Music/./"),
            tree.path("Other/../Music"),
        ] {
            fs::create_dir_all(tree.path("Other")).unwrap();
            assert_eq!(
                place_folder(&spelling, &existing),
                Placement::Same(SourceId(1)),
                "{}",
                spelling.display()
            );
        }
    }

    #[test]
    fn a_folder_inside_a_source_is_covered() {
        let tree = Tree::new(&["Music/Rock/Rush"]);
        let existing = [row(1, FOLDER_KIND, &tree.path("Music"))];
        assert_eq!(
            place_folder(&tree.path("Music/Rock/Rush"), &existing),
            Placement::Inside {
                source: SourceId(1),
                location: tree.path("Music").display().to_string()
            }
        );
    }

    #[test]
    fn a_parent_of_sources_contains_them() {
        let tree = Tree::new(&["Media/Music", "Media/Downloads/Bandcamp", "Elsewhere"]);
        let existing = [
            row(1, FOLDER_KIND, &tree.path("Media/Music")),
            row(2, FOLDER_KIND, &tree.path("Elsewhere")),
            row(3, FOLDER_KIND, &tree.path("Media/Downloads/Bandcamp")),
        ];
        assert_eq!(
            place_folder(&tree.path("Media"), &existing),
            Placement::Contains(vec![SourceId(1), SourceId(3)])
        );
    }

    #[test]
    fn missing_sources_compare_by_their_stored_path() {
        let tree = Tree::new(&["Music"]);
        let existing = [row(1, FOLDER_KIND, &tree.path("Unmounted/NAS"))];
        assert_eq!(
            place_folder(&tree.path("Unmounted/NAS/Rock"), &existing),
            Placement::Inside {
                source: SourceId(1),
                location: tree.path("Unmounted/NAS").display().to_string()
            }
        );
    }

    #[cfg(unix)]
    #[test]
    fn missing_sources_under_a_symlink_still_compare() {
        let tree = Tree::new(&["Real"]);
        std::os::unix::fs::symlink(tree.path("Real"), tree.path("Link")).unwrap();
        // Stored through the link, and not there right now.
        let existing = [row(1, FOLDER_KIND, &tree.path("Link/NAS"))];
        fs::create_dir_all(tree.path("Real/NAS/Rock")).unwrap();
        assert!(matches!(
            place_folder(&tree.path("Real/NAS/Rock"), &existing),
            Placement::Inside { .. }
        ));
        fs::remove_dir_all(tree.path("Real/NAS")).unwrap();
        assert!(matches!(
            place_folder(&tree.path("Real/NAS/Rock"), &existing),
            Placement::Inside { .. }
        ));
    }

    #[test]
    fn other_kinds_are_ignored() {
        let tree = Tree::new(&["Music"]);
        let existing = [row(1, "dlna", &tree.path("Music"))];
        assert_eq!(place_folder(&tree.path("Music"), &existing), Placement::New);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_aliases_are_resolved() {
        let tree = Tree::new(&["Media/Music/Rock"]);
        std::os::unix::fs::symlink(tree.path("Media/Music"), tree.path("Alias")).unwrap();
        let existing = [row(1, FOLDER_KIND, &tree.path("Media/Music"))];
        assert_eq!(
            place_folder(&tree.path("Alias"), &existing),
            Placement::Same(SourceId(1))
        );
        assert!(matches!(
            place_folder(&tree.path("Alias/Rock"), &existing),
            Placement::Inside { .. }
        ));
    }
}
