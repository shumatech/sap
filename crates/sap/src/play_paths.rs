// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! `sap PATH…` (DESIGN.md §3.5): the files to queue, in natural order.
//!
//! A file named on the command line is queued whatever its extension (the decoder looks at its
//! contents). A folder adds every audio file under it, by extension, leaving out hidden files
//! and folders. Each path's files are in natural order (`Disc 2` before `Disc 10`), and the
//! paths keep the order they were given in.
//!
//! `-` stands for the paths on stdin, one a line, so `fd -e flac | sap -` plays what `fd` finds
//! ([`with_stdin`]).

use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead};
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

/// Whether `paths` asks for the paths on stdin: one of them is `-`.
#[must_use]
pub fn reads_stdin(paths: &[PathBuf]) -> bool {
    paths.iter().any(|path| path.as_os_str() == "-")
}

/// `paths` with `-` replaced by the paths read from `input`, one a line, in place. Blank lines
/// are skipped, and a line's `\r` before its newline is dropped. A second `-` finds nothing
/// left to read.
///
/// # Errors
///
/// `input` can't be read.
pub fn with_stdin(paths: &[PathBuf], mut input: impl BufRead) -> io::Result<Vec<PathBuf>> {
    let mut expanded = Vec::new();
    for path in paths {
        if path.as_os_str() != "-" {
            expanded.push(path.clone());
            continue;
        }
        let mut line = Vec::new();
        while input.read_until(b'\n', &mut line)? > 0 {
            let text = line.strip_suffix(b"\n").unwrap_or(&line);
            let text = text.strip_suffix(b"\r").unwrap_or(text);
            if !text.is_empty() {
                expanded.push(PathBuf::from(os_string(text)));
            }
            line.clear();
        }
    }
    Ok(expanded)
}

/// A line's bytes as a path: as they are on Unix, where a path is any bytes.
#[cfg(unix)]
fn os_string(bytes: &[u8]) -> OsString {
    use std::os::unix::ffi::OsStrExt as _;
    std::ffi::OsStr::from_bytes(bytes).to_owned()
}

#[cfg(not(unix))]
fn os_string(bytes: &[u8]) -> OsString {
    String::from_utf8_lossy(bytes).into_owned().into()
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

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn a_dash_is_the_paths_on_stdin_in_place() {
        let input = "Rush/YYZ.flac\n\n  spaced name.flac\r\nlast.flac".as_bytes();
        assert_eq!(
            with_stdin(&paths(&["first.flac", "-", "after"]), input).unwrap(),
            paths(&[
                "first.flac",
                "Rush/YYZ.flac",
                "  spaced name.flac",
                "last.flac",
                "after"
            ]),
            "blank lines skipped, a CRLF's CR dropped, no newline needed at the end"
        );
        assert_eq!(
            with_stdin(&paths(&["-", "-"]), "a\nb\n".as_bytes()).unwrap(),
            paths(&["a", "b"]),
            "the second finds nothing left"
        );
        assert_eq!(
            with_stdin(&paths(&["-"]), "".as_bytes()).unwrap(),
            paths(&[])
        );
        assert!(reads_stdin(&paths(&["a", "-"])));
        assert!(!reads_stdin(&paths(&["a", "-b", "./-"])));
    }

    #[cfg(unix)]
    #[test]
    fn a_path_on_stdin_can_be_any_bytes() {
        use std::os::unix::ffi::OsStrExt as _;
        let read = with_stdin(&paths(&["-"]), &b"caf\xe9.flac\n"[..]).unwrap();
        assert_eq!(
            read[0].as_os_str().as_bytes(),
            b"caf\xe9.flac",
            "Latin-1, as it was"
        );
    }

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
