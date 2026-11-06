// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The local sample library that `cargo xtask sample-library` builds from a real music folder.
//!
//! It lives in `testdata/` at the workspace root (or `$SAP_TESTDATA`), is never committed, and
//! is described by `SAMPLE.toml`, which lists each tree the tool built. Tests that need it are
//! marked `#[ignore]` and run with `cargo xtask test --sample`.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{Error, read_toml, workspace_root};

/// The file that marks a directory as a sample library, so the tool may replace it.
pub const MARKER_FILE: &str = ".sap-testdata";

/// The record of what the tool built, at the root of the sample library.
pub const SAMPLE_FILE: &str = "SAMPLE.toml";

/// File extensions counted as audio, in lowercase.
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "aif", "aiff", "flac", "m4a", "m4b", "mp3", "ogg", "opus", "wav",
];

/// File extensions counted as images, in lowercase.
pub const IMAGE_EXTENSIONS: &[&str] = &["jpeg", "jpg", "png", "webp"];

/// The sample library directory: `$SAP_TESTDATA` when set, otherwise `testdata/` at the workspace
/// root.
#[must_use]
pub fn testdata_dir() -> PathBuf {
    std::env::var_os("SAP_TESTDATA")
        .map_or_else(|| workspace_root().join("testdata"), PathBuf::from)
}

/// What the tool built: one entry per tree.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SampleLibrary {
    /// The trees, in `[[tree]]` tables.
    #[serde(default, rename = "tree")]
    pub trees: Vec<SampleTree>,
}

/// A directory tree in the sample library, such as `formats/flac`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SampleTree {
    /// Path relative to the sample library, with `/` separators.
    pub path: String,
    /// What the tree is for.
    pub description: String,
    /// How many audio files the tree holds, counting subdirectories.
    pub audio_files: usize,
    /// How many image files the tree holds, counting subdirectories.
    pub image_files: usize,
}

/// How many audio and image files a directory tree holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FileCounts {
    /// Files with an audio extension.
    pub audio: usize,
    /// Files with an image extension.
    pub images: usize,
}

impl SampleLibrary {
    /// Loads the record from the sample library directory.
    ///
    /// # Errors
    ///
    /// Returns an error when there's no sample library or its record can't be parsed.
    pub fn load() -> Result<Self, Error> {
        Self::read(&testdata_dir())
    }

    /// Loads the record from a sample library directory.
    ///
    /// # Errors
    ///
    /// Returns an error when the record can't be read or parsed.
    pub fn read(dir: &Path) -> Result<Self, Error> {
        read_toml(dir.join(SAMPLE_FILE))
    }

    /// The record as TOML.
    ///
    /// # Errors
    ///
    /// Returns an error when a value can't be represented in TOML.
    pub fn to_toml(&self) -> Result<String, Error> {
        Ok(toml::to_string(self)?)
    }

    /// Finds a tree by its path.
    #[must_use]
    pub fn tree(&self, path: &str) -> Option<&SampleTree> {
        self.trees.iter().find(|tree| tree.path == path)
    }
}

/// Whether a path has an audio file extension (case-insensitive).
#[must_use]
pub fn is_audio_file(path: &Path) -> bool {
    has_extension(path, AUDIO_EXTENSIONS)
}

/// Whether a path has an image file extension (case-insensitive).
#[must_use]
pub fn is_image_file(path: &Path) -> bool {
    has_extension(path, IMAGE_EXTENSIONS)
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extensions
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// Counts the audio and image files under `dir`, including subdirectories. Doesn't follow
/// symlinks.
///
/// # Errors
///
/// Returns the first error from reading a directory.
pub fn count_files(dir: &Path) -> io::Result<FileCounts> {
    let mut counts = FileCounts::default();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            let inner = count_files(&path)?;
            counts.audio += inner.audio;
            counts.images += inner.images;
        } else if kind.is_file() && is_audio_file(&path) {
            counts.audio += 1;
        } else if kind.is_file() && is_image_file(&path) {
            counts.images += 1;
        }
    }
    Ok(counts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_audio_extensions_in_any_case() {
        for name in ["a.flac", "b.M4A", "c.Opus", "d.aif", "e.m4b"] {
            assert!(is_audio_file(Path::new(name)), "{name}");
        }
        for name in ["cover.jpg", "notes", "x.flac.part", ".flac"] {
            assert!(!is_audio_file(Path::new(name)), "{name}");
        }
        assert!(is_image_file(Path::new("cover.JPG")));
        assert!(is_image_file(Path::new("artist.webp")));
        assert!(!is_image_file(Path::new("a.flac")));
    }

    #[test]
    fn counts_audio_and_image_files_recursively() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        for file in [
            "1.flac",
            "cover.jpg",
            "a/2.mp3",
            "a/b/3.ogg",
            "a/b/readme.txt",
        ] {
            std::fs::write(root.join(file), "").unwrap();
        }
        assert_eq!(
            count_files(root).unwrap(),
            FileCounts {
                audio: 3,
                images: 1
            }
        );
        assert!(count_files(&root.join("missing")).is_err());
    }

    #[test]
    fn record_round_trips_through_toml() {
        let library = SampleLibrary {
            trees: vec![SampleTree {
                path: "formats/flac".into(),
                description: "FLAC transcodes.".into(),
                audio_files: 3,
                image_files: 1,
            }],
        };
        let text = library.to_toml().unwrap();
        assert!(text.contains("[[tree]]"), "{text}");
        assert_eq!(toml::from_str::<SampleLibrary>(&text).unwrap(), library);
        assert_eq!(library.tree("formats/flac").map(|t| t.audio_files), Some(3));
        assert!(library.tree("formats/opus").is_none());
    }

    #[test]
    fn read_reports_a_missing_record() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            SampleLibrary::read(dir.path()),
            Err(Error::Io { .. })
        ));
    }
}
