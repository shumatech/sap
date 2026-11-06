// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Checks a fixtures directory against its manifest.

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Component, Path};

use crate::{MANIFEST_FILE, Manifest, sha256_file};

/// A difference between a fixtures directory and its manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// A path isn't a plain relative path with `/` separators.
    InvalidPath(String),
    /// A path is listed more than once.
    Duplicate(String),
    /// A listed file doesn't exist.
    Missing(String),
    /// A listed file couldn't be read.
    Unreadable {
        /// The listed path.
        path: String,
        /// The read error.
        error: String,
    },
    /// A listed file's contents don't match its checksum.
    Checksum {
        /// The listed path.
        path: String,
        /// The checksum in the manifest.
        expected: String,
        /// The checksum of the file.
        actual: String,
    },
    /// A file in the directory isn't listed.
    Unlisted(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPath(path) => write!(f, "{path}: not a plain relative path"),
            Self::Duplicate(path) => write!(f, "{path}: listed more than once"),
            Self::Missing(path) => write!(f, "{path}: listed but missing"),
            Self::Unreadable { path, error } => write!(f, "{path}: unreadable ({error})"),
            Self::Checksum {
                path,
                expected,
                actual,
            } => write!(f, "{path}: checksum {actual}, manifest says {expected}"),
            Self::Unlisted(path) => write!(f, "{path}: present but not listed"),
        }
    }
}

impl Manifest {
    /// Compares the files in `dir` with the manifest. Returns nothing when every listed file
    /// exists with the recorded checksum and every file in `dir`, apart from the manifest itself,
    /// is listed.
    #[must_use]
    pub fn check(&self, dir: &Path) -> Vec<Problem> {
        let mut problems = Vec::new();
        let mut listed = BTreeSet::new();
        for entry in self.entries() {
            if !is_plain_relative(entry.path) {
                problems.push(Problem::InvalidPath(entry.path.to_owned()));
                continue;
            }
            if !listed.insert(entry.path) {
                problems.push(Problem::Duplicate(entry.path.to_owned()));
                continue;
            }
            let file = dir.join(entry.path);
            if !file.is_file() {
                problems.push(Problem::Missing(entry.path.to_owned()));
                continue;
            }
            match sha256_file(&file) {
                Ok(actual) if actual == entry.sha256 => {}
                Ok(actual) => problems.push(Problem::Checksum {
                    path: entry.path.to_owned(),
                    expected: entry.sha256.to_owned(),
                    actual,
                }),
                Err(error) => problems.push(Problem::Unreadable {
                    path: entry.path.to_owned(),
                    error: error.to_string(),
                }),
            }
        }
        let mut present = Vec::new();
        collect_files(dir, "", &mut present, &mut problems);
        present.sort();
        problems.extend(
            present
                .into_iter()
                .filter(|path| path != MANIFEST_FILE && !listed.contains(path.as_str()))
                .map(Problem::Unlisted),
        );
        problems
    }
}

/// Whether a manifest path is relative, uses `/` separators, and has no `.` or `..` parts.
fn is_plain_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.contains('\\')
        && Path::new(path)
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
        && path.split('/').all(|part| !part.is_empty())
}

/// Adds every file under `dir` to `files` as a `/`-separated path prefixed with `prefix`.
fn collect_files(dir: &Path, prefix: &str, files: &mut Vec<String>, problems: &mut Vec<Problem>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            problems.push(Problem::Unreadable {
                path: if prefix.is_empty() {
                    ".".to_owned()
                } else {
                    prefix.to_owned()
                },
                error: error.to_string(),
            });
            return;
        }
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let relative = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, &relative, files, problems);
        } else {
            files.push(relative);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ImageFixture, sha256_hex};

    fn image(path: &str, contents: &[u8]) -> ImageFixture {
        ImageFixture {
            path: path.to_owned(),
            sha256: sha256_hex(contents),
            description: String::new(),
            format: None,
            decodable: false,
            width: None,
            height: None,
        }
    }

    /// A directory holding `files`, and a manifest that lists them with correct checksums.
    fn setup(files: &[(&str, &[u8])]) -> (tempfile::TempDir, Manifest) {
        let dir = tempfile::tempdir().unwrap();
        let mut manifest = Manifest::default();
        for (path, contents) in files {
            let file = dir.path().join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, contents).unwrap();
            manifest.images.push(image(path, contents));
        }
        (dir, manifest)
    }

    #[test]
    fn a_matching_directory_has_no_problems() {
        let (dir, manifest) = setup(&[("images/a.jpg", b"a"), ("b.png", b"b")]);
        std::fs::write(dir.path().join(MANIFEST_FILE), "").unwrap();
        assert_eq!(manifest.check(dir.path()), []);
    }

    #[test]
    fn reports_missing_files() {
        let (dir, manifest) = setup(&[("images/a.jpg", b"a")]);
        std::fs::remove_file(dir.path().join("images/a.jpg")).unwrap();
        assert_eq!(
            manifest.check(dir.path()),
            [Problem::Missing("images/a.jpg".into())]
        );
    }

    #[test]
    fn reports_changed_files() {
        let (dir, manifest) = setup(&[("images/a.jpg", b"a")]);
        std::fs::write(dir.path().join("images/a.jpg"), b"changed").unwrap();
        assert_eq!(
            manifest.check(dir.path()),
            [Problem::Checksum {
                path: "images/a.jpg".into(),
                expected: sha256_hex(b"a"),
                actual: sha256_hex(b"changed"),
            }]
        );
    }

    #[test]
    fn reports_unlisted_files_in_subdirectories() {
        let (dir, manifest) = setup(&[("images/a.jpg", b"a")]);
        std::fs::create_dir_all(dir.path().join("audio/deep")).unwrap();
        std::fs::write(dir.path().join("audio/deep/stray.flac"), b"x").unwrap();
        assert_eq!(
            manifest.check(dir.path()),
            [Problem::Unlisted("audio/deep/stray.flac".into())]
        );
    }

    #[test]
    fn reports_duplicate_entries_once() {
        let (dir, mut manifest) = setup(&[("images/a.jpg", b"a")]);
        manifest.images.push(image("images/a.jpg", b"a"));
        assert_eq!(
            manifest.check(dir.path()),
            [Problem::Duplicate("images/a.jpg".into())]
        );
    }

    #[test]
    fn rejects_paths_that_are_not_plain_and_relative() {
        for path in [
            "",
            "/abs.jpg",
            "../up.jpg",
            "images/../a.jpg",
            "./a.jpg",
            "images\\a.jpg",
            "images//a.jpg",
        ] {
            let (dir, mut manifest) = setup(&[]);
            manifest.images.push(image(path, b""));
            assert_eq!(
                manifest.check(dir.path()),
                [Problem::InvalidPath(path.into())],
                "{path:?}"
            );
        }
    }

    #[test]
    fn problems_describe_the_file() {
        let problem = Problem::Unlisted("audio/x.flac".into());
        assert_eq!(problem.to_string(), "audio/x.flac: present but not listed");
    }
}
