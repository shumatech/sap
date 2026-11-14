// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! `sap ITEM…` (DESIGN.md §3.16): what the command line's paths queue, in order.
//!
//! A file with a playlist's extension (`.m3u`, `.m3u8`, `.flt`) is a playlist, read by the
//! caller. Any other file named on the command line is queued whatever its extension (the
//! decoder looks at its contents). A folder adds every audio file under it, by extension,
//! leaving out hidden files and folders, and playlist files. Each folder's files are in natural
//! order (`Disc 2` before `Disc 10`), and the paths keep the order they were given in.
//!
//! An ITEM that's no file or folder is a listed playlist's name, looked up by the caller, as
//! `-p NAME` always is.
//!
//! `-` stands for the paths on stdin, one a line, so `fd -e flac | sap -` plays what `fd` finds
//! ([`with_stdin`]). A line is a path only, never a name.

use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};

use sap_core::model::PlaylistKind;
use sap_core::text::natural_cmp;
use sap_library::sources::AUDIO_EXTENSIONS;

use crate::cli::CliItem;

/// What the command line names, with `-`'s lines read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// An ITEM: a path, else a listed playlist's name.
    Given(PathBuf),
    /// A line from stdin: a path only.
    Piped(PathBuf),
    /// A `-p` name.
    Name(String),
}

/// What an item plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Play {
    /// Audio files: a folder's, or a file named.
    Files(Vec<PathBuf>),
    /// A playlist file.
    Playlist(PathBuf),
    /// A listed playlist's name, to look up.
    Named {
        /// The name, as given.
        name: String,
        /// Whether it was an ITEM, no file or folder being there, rather than a `-p` name.
        item: bool,
    },
}

/// What the paths play, and what couldn't be read.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct PlayPaths {
    /// What each path plays, in play order. A folder without audio files has none.
    pub items: Vec<Play>,
    /// One line per path that couldn't be read.
    pub problems: Vec<String>,
}

/// Whether `items` asks for the paths on stdin: one of them is `-`.
#[must_use]
pub fn reads_stdin(items: &[CliItem]) -> bool {
    items.iter().any(is_dash)
}

fn is_dash(item: &CliItem) -> bool {
    matches!(item, CliItem::Path(path) if path.as_os_str() == "-")
}

/// `items` with `-` replaced by the paths read from `input`, one a line, in place. Blank lines
/// are skipped, and a line's `\r` before its newline is dropped. A second `-` finds nothing
/// left to read. Without a `-`, `input` isn't read.
///
/// # Errors
///
/// `input` can't be read.
pub fn with_stdin(items: &[CliItem], mut input: impl BufRead) -> io::Result<Vec<Item>> {
    let mut expanded = Vec::new();
    for item in items {
        match item {
            CliItem::Path(path) if !is_dash(item) => {
                expanded.push(Item::Given(path.clone()));
                continue;
            }
            CliItem::Name(name) => {
                expanded.push(Item::Name(name.clone()));
                continue;
            }
            CliItem::Path(_) => {}
        }
        let mut line = Vec::new();
        while input.read_until(b'\n', &mut line)? > 0 {
            let text = line.strip_suffix(b"\n").unwrap_or(&line);
            let text = text.strip_suffix(b"\r").unwrap_or(text);
            if !text.is_empty() {
                expanded.push(Item::Piped(PathBuf::from(os_string(text))));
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

/// What `items` play.
#[must_use]
pub fn collect(items: &[Item]) -> PlayPaths {
    let mut found = PlayPaths::default();
    for item in items {
        let path = match item {
            Item::Given(path) | Item::Piped(path) => path,
            Item::Name(name) => {
                found.items.push(Play::Named {
                    name: name.clone(),
                    item: false,
                });
                continue;
            }
        };
        match fs::metadata(path) {
            Ok(metadata) if metadata.is_dir() => {
                let mut files = Vec::new();
                walk(path, &mut files, &mut found.problems);
                files.sort_by(|a, b| natural_cmp(&relative(a, path), &relative(b, path)));
                if !files.is_empty() {
                    found.items.push(Play::Files(files));
                }
            }
            Ok(_) if PlaylistKind::of(path).is_some() => {
                found.items.push(Play::Playlist(path.clone()));
            }
            Ok(_) => found.items.push(Play::Files(vec![path.clone()])),
            Err(error)
                if error.kind() == io::ErrorKind::NotFound
                    && let Item::Given(_) = item
                    && let Some(name) = path.to_str() =>
            {
                found.items.push(Play::Named {
                    name: name.to_owned(),
                    item: true,
                });
            }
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

    fn given(names: &[&str]) -> Vec<CliItem> {
        names
            .iter()
            .map(|name| CliItem::Path(PathBuf::from(name)))
            .collect()
    }

    fn piped(names: &[&str]) -> Vec<Item> {
        names
            .iter()
            .map(|name| Item::Piped(PathBuf::from(name)))
            .collect()
    }

    /// What `paths` play, each as a line from stdin: a path only.
    fn collect_paths(paths: &[PathBuf]) -> PlayPaths {
        collect(&paths.iter().cloned().map(Item::Piped).collect::<Vec<_>>())
    }

    #[test]
    fn a_dash_is_the_paths_on_stdin_in_place() {
        let input = "Rush/YYZ.flac\n\n  spaced name.flac\r\nlast.flac".as_bytes();
        assert_eq!(
            with_stdin(&given(&["first.flac", "-", "after"]), input).unwrap(),
            [
                Item::Given("first.flac".into()),
                Item::Piped("Rush/YYZ.flac".into()),
                Item::Piped("  spaced name.flac".into()),
                Item::Piped("last.flac".into()),
                Item::Given("after".into()),
            ],
            "blank lines skipped, a CRLF's CR dropped, no newline needed at the end"
        );
        assert_eq!(
            with_stdin(&given(&["-", "-"]), "a\nb\n".as_bytes()).unwrap(),
            piped(&["a", "b"]),
            "the second finds nothing left"
        );
        assert_eq!(with_stdin(&given(&["-"]), "".as_bytes()).unwrap(), []);
        let names = [CliItem::Name("-".into()), CliItem::Name("Rock".into())];
        assert_eq!(
            with_stdin(&names, "unread\n".as_bytes()).unwrap(),
            [Item::Name("-".into()), Item::Name("Rock".into())],
            "a name is never stdin"
        );
        assert!(reads_stdin(&given(&["a", "-"])));
        assert!(!reads_stdin(&given(&["a", "-b", "./-"])));
        assert!(!reads_stdin(&names));
    }

    #[cfg(unix)]
    #[test]
    fn a_path_on_stdin_can_be_any_bytes() {
        use std::os::unix::ffi::OsStrExt as _;
        let read = with_stdin(&given(&["-"]), &b"caf\xe9.flac\n"[..]).unwrap();
        let Item::Piped(path) = &read[0] else {
            panic!("{read:?}");
        };
        assert_eq!(
            path.as_os_str().as_bytes(),
            b"caf\xe9.flac",
            "Latin-1, as it was"
        );
    }

    fn touch(root: &Path, name: &str) {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"").unwrap();
    }

    /// The files and playlists found, under `root`, a playlist's with `▶` before it.
    fn names(found: &PlayPaths, root: &Path) -> Vec<String> {
        let name = |path: &Path| relative(path, root).replace('\\', "/");
        found
            .items
            .iter()
            .flat_map(|item| match item {
                Play::Files(files) => files.iter().map(|file| name(file)).collect(),
                Play::Playlist(path) => vec![format!("▶{}", name(path))],
                Play::Named { name, item } => {
                    vec![format!("?{name}{}", if *item { "" } else { " (-p)" })]
                }
            })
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
        let found = collect_paths(&[root.join("Album")]);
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
        let found = collect_paths(&[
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
        let found = collect_paths(&[root.join("Music")]);
        assert_eq!(names(&found, root), ["Music/Linked/one.flac"]);
    }

    #[test]
    fn playlist_files_are_played_in_their_place_and_a_folders_are_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for name in [
            "a.flac",
            "Road Trip.M3U8",
            "Old.m3u",
            "Rock.Flt",
            "Album/1.flac",
            "Album/Album.m3u",
            "Album/Album.flt",
            "Empty/notes.txt",
        ] {
            touch(root, name);
        }
        let found = collect_paths(&[
            root.join("Road Trip.M3U8"),
            root.join("a.flac"),
            root.join("Album"),
            root.join("Empty"),
            root.join("Rock.Flt"),
            root.join("Old.m3u"),
        ]);
        assert_eq!(
            names(&found, root),
            [
                "▶Road Trip.M3U8",
                "a.flac",
                "Album/1.flac",
                "▶Rock.Flt",
                "▶Old.m3u"
            ],
            "by extension in any case; a folder's playlists aren't played"
        );
        assert_eq!(found.problems, Vec::<String>::new());

        let lines = format!(
            "{}\n{}\n",
            root.join("Old.m3u").display(),
            root.join("a.flac").display()
        );
        let read = with_stdin(&given(&["-"]), lines.as_bytes()).unwrap();
        assert_eq!(
            names(&collect(&read), root),
            ["▶Old.m3u", "a.flac"],
            "stdin's lines too"
        );
    }

    #[test]
    fn an_item_thats_no_file_or_folder_is_a_name_and_a_line_never_is() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        touch(root, "Rock/1.flac");
        let rock = root.join("Rock").display().to_string();
        let found = collect(&[
            Item::Given(rock.clone().into()),
            Item::Name(rock.clone()),
            Item::Given("Road Trip".into()),
            Item::Given(root.join("Rok.flt")),
            Item::Piped("Road Trip".into()),
        ]);
        let shown = names(&found, root);
        assert_eq!(shown[0], "Rock/1.flac", "a folder comes first");
        assert_eq!(shown[1], format!("?{rock} (-p)"), "-p is always a name");
        assert_eq!(shown[2], "?Road Trip");
        assert!(shown[3].starts_with('?') && shown[3].ends_with("Rok.flt"));
        assert_eq!(shown.len(), 4, "the line is a path: {shown:?}");
        assert_eq!(found.problems, ["Road Trip: no such file or folder"]);
    }
}
