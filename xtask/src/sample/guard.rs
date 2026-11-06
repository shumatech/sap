// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Keeps the sample library tool away from the music folder.
//!
//! The music folder is only ever read. These checks make sure the destination can't be inside it
//! (where writes would land in it) or contain it (where clearing the destination would delete it),
//! however the paths are spelled, and that only a directory the tool created is ever replaced.

use std::io;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use sap_fixtures::MARKER_FILE;

/// Makes a path absolute and resolves symlinks and `.`/`..` in the part that exists. The part
/// that doesn't exist yet can't contain symlinks, so it's resolved lexically.
pub(crate) fn resolve(path: &Path) -> Result<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let components: Vec<Component<'_>> = absolute.components().collect();
    for split in (1..=components.len()).rev() {
        let prefix: PathBuf = components[..split].iter().collect();
        match prefix.canonicalize() {
            Ok(mut resolved) => {
                for component in &components[split..] {
                    match component {
                        Component::ParentDir => {
                            resolved.pop();
                        }
                        Component::Normal(name) => resolved.push(name),
                        _ => {}
                    }
                }
                return Ok(resolved);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                // A dangling symlink could point anywhere once its target is created.
                if prefix.symlink_metadata().is_ok() {
                    bail!("{} is a dangling symlink", prefix.display());
                }
            }
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("couldn't resolve {}", prefix.display()));
            }
        }
    }
    bail!("couldn't resolve {}", path.display())
}

/// Fails unless `destination` and `source` are separate trees.
pub(crate) fn check_destination(source: &Path, destination: &Path) -> Result<()> {
    let source = resolve(source)?;
    let destination = resolve(destination)?;
    ensure!(
        !destination.starts_with(&source),
        "refusing to write to {}: it's inside the music folder {}",
        destination.display(),
        source.display()
    );
    ensure!(
        !source.starts_with(&destination),
        "refusing to use {}: it contains the music folder {}",
        destination.display(),
        source.display()
    );
    Ok(())
}

/// Leaves `destination` as an empty directory holding only the marker file.
///
/// A missing or empty directory is fine. An existing one is replaced only if it has the marker,
/// which shows the tool created it.
pub(crate) fn prepare_destination(destination: &Path) -> Result<()> {
    if destination.exists() {
        ensure!(
            destination.is_dir(),
            "{} exists and isn't a directory",
            destination.display()
        );
        if destination.join(MARKER_FILE).is_file() {
            std::fs::remove_dir_all(destination)
                .with_context(|| format!("couldn't clear {}", destination.display()))?;
        } else if std::fs::read_dir(destination)?.next().is_some() {
            bail!(
                "refusing to replace {}: it isn't empty and has no {MARKER_FILE}, so it wasn't \
                 made by this tool",
                destination.display()
            );
        }
    }
    std::fs::create_dir_all(destination)
        .with_context(|| format!("couldn't create {}", destination.display()))?;
    std::fs::write(
        destination.join(MARKER_FILE),
        "Built by `cargo xtask sample-library`. The tool deletes and rebuilds this directory.\n",
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;

    use super::*;

    /// A temporary directory with a `music` folder inside it.
    fn setup() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let music = dir.path().join("music");
        std::fs::create_dir_all(music.join("Artist/Album")).unwrap();
        (dir, music)
    }

    fn refused(source: &Path, destination: &Path) -> String {
        check_destination(source, destination)
            .unwrap_err()
            .to_string()
    }

    #[test]
    fn allows_a_separate_destination() {
        let (dir, music) = setup();
        check_destination(&music, &dir.path().join("testdata")).unwrap();
        check_destination(&music, &dir.path().join("musicals")).unwrap();
        check_destination(&music, &dir.path().join("new/deeper/testdata")).unwrap();
    }

    #[test]
    fn refuses_the_source_itself_and_anything_inside_it() {
        let (_dir, music) = setup();
        assert!(refused(&music, &music).contains("inside the music folder"));
        assert!(refused(&music, &music.join("Artist")).contains("inside"));
        assert!(refused(&music, &music.join("not/yet/created")).contains("inside"));
    }

    #[test]
    fn refuses_a_destination_that_contains_the_source() {
        let (dir, music) = setup();
        assert!(refused(&music, dir.path()).contains("contains the music folder"));
        assert!(refused(&music, Path::new("/")).contains("contains"));
    }

    #[test]
    fn sees_through_dot_dot() {
        let (dir, music) = setup();
        let sneaky = dir.path().join("elsewhere/../music/Artist");
        assert!(refused(&music, &sneaky).contains("inside"));
        let nonexistent = dir.path().join("nope/../music/new");
        assert!(refused(&music, &nonexistent).contains("inside"));
        let from_inside = music.join("Artist/../../testdata");
        check_destination(&music, &from_inside).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn sees_through_symlinks_on_either_side() {
        let (dir, music) = setup();
        let link_to_music = dir.path().join("link");
        symlink(&music, &link_to_music).unwrap();
        assert!(refused(&music, &link_to_music.join("testdata")).contains("inside"));
        assert!(refused(&link_to_music, &music.join("x")).contains("inside"));

        let link_to_album = dir.path().join("album-link");
        symlink(music.join("Artist/Album"), &link_to_album).unwrap();
        assert!(refused(&music, &link_to_album).contains("inside"));
    }

    #[test]
    #[cfg(unix)]
    fn refuses_a_dangling_symlink() {
        let (dir, music) = setup();
        let dangling = dir.path().join("dangling");
        symlink(music.join("Artist/New"), &dangling).unwrap();
        assert!(refused(&music, &dangling.join("testdata")).contains("dangling symlink"));
    }

    #[test]
    fn resolves_relative_paths_against_the_current_directory() {
        let resolved = resolve(Path::new("some/new/dir")).unwrap();
        assert_eq!(
            resolved,
            std::env::current_dir()
                .unwrap()
                .canonicalize()
                .unwrap()
                .join("some/new/dir")
        );
    }

    #[test]
    fn prepares_a_missing_or_empty_destination() {
        let (dir, _music) = setup();
        let missing = dir.path().join("a/b/testdata");
        prepare_destination(&missing).unwrap();
        assert!(missing.join(MARKER_FILE).is_file());

        let empty = dir.path().join("empty");
        std::fs::create_dir(&empty).unwrap();
        prepare_destination(&empty).unwrap();
        assert!(empty.join(MARKER_FILE).is_file());
    }

    #[test]
    fn replaces_a_marked_destination() {
        let (dir, _music) = setup();
        let testdata = dir.path().join("testdata");
        prepare_destination(&testdata).unwrap();
        std::fs::write(testdata.join("old.flac"), "").unwrap();
        prepare_destination(&testdata).unwrap();
        assert!(!testdata.join("old.flac").exists());
        assert!(testdata.join(MARKER_FILE).is_file());
    }

    #[test]
    fn refuses_to_replace_an_unmarked_directory_or_a_file() {
        let (dir, music) = setup();
        let error = prepare_destination(&music).unwrap_err().to_string();
        assert!(error.contains("wasn't made by this tool"), "{error}");
        assert!(music.join("Artist/Album").is_dir());

        let file = dir.path().join("file");
        std::fs::write(&file, "keep").unwrap();
        assert!(prepare_destination(&file).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "keep");
    }
}
