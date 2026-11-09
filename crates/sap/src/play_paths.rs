// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! `sap PATH…` (DESIGN.md §3.5): the files to queue, in natural order.
//!
//! A file named on the command line is queued whatever its extension (the decoder looks at its
//! contents). A folder adds every audio file under it, by extension, leaving out hidden files
//! and folders. Each path's files are in natural order (`Disc 2` before `Disc 10`), and the
//! paths keep the order they were given in.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use sap_core::text::natural_cmp;
use sap_library::sources::AUDIO_EXTENSIONS;

/// The files to play, and what couldn't be read.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct PlayPaths {
    /// The files, in play order.
    pub files: Vec<PathBuf>,
    /// One line per path that couldn't be read.
    pub problems: Vec<String>,
}

/// The files under `paths`.
#[must_use]
pub fn collect(paths: &[PathBuf]) -> PlayPaths {
    let mut found = PlayPaths::default();
    for path in paths {
        match fs::metadata(path) {
            Ok(metadata) if metadata.is_dir() => {
                let mut files = Vec::new();
                walk(path, &mut files, &mut found.problems);
                files.sort_by(|a, b| natural_cmp(&relative(a, path), &relative(b, path)));
                found.files.extend(files);
            }
            Ok(_) => found.files.push(path.clone()),
            Err(error) => found
                .problems
                .push(format!("{}: {}", path.display(), describe(&error))),
        }
    }
    found
}

/// Adds the audio files under `dir`, in no particular order.
fn walk(dir: &Path, files: &mut Vec<PathBuf>, problems: &mut Vec<String>) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            problems.push(format!("{}: {}", dir.display(), describe(&error)));
            return;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        // Follows symbolic links, as a music folder often has them.
        match fs::metadata(&path) {
            Ok(metadata) if metadata.is_dir() => walk(&path, files, problems),
            Ok(_) if is_audio(&path) => files.push(path),
            Ok(_) => {}
            Err(error) => problems.push(format!("{}: {}", path.display(), describe(&error))),
        }
    }
}

fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            AUDIO_EXTENSIONS
                .iter()
                .any(|audio| extension.eq_ignore_ascii_case(audio))
        })
}

/// `path` under `root`, for sorting.
fn relative(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}

fn describe(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::NotFound => "no such file or folder".to_owned(),
        io::ErrorKind::PermissionDenied => "permission denied".to_owned(),
        _ => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(root: &Path, name: &str) {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"").unwrap();
    }

    fn names(found: &PlayPaths, root: &Path) -> Vec<String> {
        found
            .files
            .iter()
            .map(|path| relative(path, root).replace('\\', "/"))
            .collect()
    }

    #[test]
    fn folders_add_their_audio_files_in_natural_order() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for name in [
            "Album/10 Ten.flac",
            "Album/2 Two.mp3",
            "Album/1 One.FLAC",
            "Album/cover.jpg",
            "Album/notes.txt",
            "Album/.hidden.flac",
            "Album/.Trash/x.flac",
            "Album/Disc 10/01.ogg",
            "Album/Disc 2/01.opus",
            "Loose.m4a",
        ] {
            touch(root, name);
        }
        let found = collect(&[root.join("Album")]);
        assert_eq!(
            names(&found, root),
            [
                "Album/1 One.FLAC",
                "Album/2 Two.mp3",
                "Album/10 Ten.flac",
                "Album/Disc 2/01.opus",
                "Album/Disc 10/01.ogg",
            ]
        );
        assert_eq!(found.problems, Vec::<String>::new());
    }

    #[test]
    fn named_files_are_queued_as_given_and_missing_paths_reported() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        touch(root, "b.flac");
        touch(root, "a.flac");
        touch(root, "song.weird");
        touch(root, "Folder/x.wav");
        let found = collect(&[
            root.join("b.flac"),
            root.join("nowhere.flac"),
            root.join("song.weird"),
            root.join("Folder"),
            root.join("a.flac"),
        ]);
        assert_eq!(
            names(&found, root),
            ["b.flac", "song.weird", "Folder/x.wav", "a.flac"],
            "in the order given; a named file whatever its extension"
        );
        assert_eq!(found.problems.len(), 1);
        assert!(
            found.problems[0].ends_with("nowhere.flac: no such file or folder"),
            "{:?}",
            found.problems
        );
    }

    #[cfg(unix)]
    #[test]
    fn links_to_folders_are_followed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        touch(root, "Real/one.flac");
        fs::create_dir(root.join("Music")).unwrap();
        std::os::unix::fs::symlink(root.join("Real"), root.join("Music/Linked")).unwrap();
        let found = collect(&[root.join("Music")]);
        assert_eq!(names(&found, root), ["Music/Linked/one.flac"]);
    }
}
