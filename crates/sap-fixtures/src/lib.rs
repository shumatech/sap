// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Test support for sap: the committed test fixtures in `tests/fixtures/` and the manifest that
//! describes them.
//!
//! `cargo xtask fixtures` generates the fixture files with ffmpeg and writes `MANIFEST.toml`,
//! which records each file's checksum and what a reader should find in it: tags, audio
//! properties, image dimensions and playlist entries. Tests take their expectations from the
//! manifest instead of repeating them.
//!
//! ```
//! let manifest = sap_fixtures::Manifest::load()?;
//! let flac = manifest.audio("audio/same-song.flac").expect("listed in the manifest");
//! assert_eq!(flac.sample_rate, 44_100);
//! let path = sap_fixtures::path(&flac.path);
//! # assert!(path.is_file());
//! # Ok::<(), sap_fixtures::Error>(())
//! ```

mod check;
mod manifest;
mod sample;

use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest as _, Sha256};

pub use check::Problem;
pub use manifest::{
    AudioFixture, BitrateMode, Codec, Entry, ImageFixture, ImageFormat, Manifest, PlaylistFixture,
    Tags,
};
pub use sample::{
    AUDIO_EXTENSIONS, FileCounts, IMAGE_EXTENSIONS, MARKER_FILE, SAMPLE_FILE, SampleLibrary,
    SampleTree, count_files, is_audio_file, is_image_file, testdata_dir,
};

/// The manifest's file name inside the fixtures directory.
pub const MANIFEST_FILE: &str = "MANIFEST.toml";

/// An error loading or saving the manifest or the sample library record.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The file couldn't be read or written.
    #[error("couldn't access {}", path.display())]
    Io {
        /// The file that failed.
        path: PathBuf,
        /// The underlying error.
        source: io::Error,
    },
    /// The file isn't valid TOML or doesn't match the schema.
    #[error("invalid {}", path.display())]
    Parse {
        /// The file.
        path: PathBuf,
        /// The underlying error.
        source: Box<toml::de::Error>,
    },
    /// A value couldn't be converted to TOML.
    #[error("couldn't serialize to TOML")]
    Serialize(#[from] toml::ser::Error),
}

/// The workspace root.
fn workspace_root() -> &'static Path {
    // This crate lives at `<root>/crates/sap-fixtures`.
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    crate_dir.ancestors().nth(2).unwrap_or(crate_dir)
}

/// The committed fixtures directory, `tests/fixtures/` at the workspace root.
#[must_use]
pub fn fixtures_dir() -> PathBuf {
    workspace_root().join("tests").join("fixtures")
}

/// Reads and parses a TOML file.
fn read_toml<T: serde::de::DeserializeOwned>(path: PathBuf) -> Result<T, Error> {
    let text = std::fs::read_to_string(&path).map_err(|source| Error::Io {
        path: path.clone(),
        source,
    })?;
    toml::from_str(&text).map_err(|source| Error::Parse {
        path,
        source: Box::new(source),
    })
}

/// The absolute path of a fixture, given its manifest path such as `audio/same-song.flac`.
#[must_use]
pub fn path(relative: &str) -> PathBuf {
    fixtures_dir().join(relative)
}

/// The SHA-256 of `bytes` as lowercase hex.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;

    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            // Writing to a String can't fail.
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

/// The SHA-256 of a file's contents as lowercase hex.
///
/// # Errors
///
/// Returns the error from reading the file.
pub fn sha256_file(path: &Path) -> io::Result<String> {
    std::fs::read(path).map(|bytes| sha256_hex(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_hex_matches_known_digests() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn fixtures_dir_is_tests_fixtures_at_the_workspace_root() {
        let dir = fixtures_dir();
        assert!(dir.ends_with("tests/fixtures"));
        assert!(
            dir.parent()
                .and_then(Path::parent)
                .is_some_and(|root| root.join("Cargo.lock").is_file())
        );
    }

    #[test]
    fn path_joins_onto_the_fixtures_dir() {
        assert_eq!(path("audio/a.flac"), fixtures_dir().join("audio/a.flac"));
    }
}
