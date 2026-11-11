// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::time::{Duration, SystemTime};

use sap_core::model::Codec;
use sap_core::ports::{ChangeToken, SkipReason};
use tempfile::TempDir;

use super::*;

/// A temporary folder of fixture copies.
struct Tree(TempDir);

impl Tree {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.0.path().join(relative)
    }

    /// Copies a fixture to `relative`, creating directories.
    fn copy(&self, fixture: &str, relative: &str) -> &Self {
        let to = self.path(relative);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(sap_fixtures::path(fixture), &to).unwrap();
        self
    }

    /// Writes a small text file to `relative`.
    fn write(&self, relative: &str) -> &Self {
        let to = self.path(relative);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::write(&to, "not audio").unwrap();
        self
    }

    fn source(&self) -> FolderSource {
        FolderSource::new(self.0.path())
    }

    fn list(&self) -> Listing {
        self.source().list(&CancelToken::new()).unwrap()
    }

    /// The listed items, relative to the tree.
    fn items(&self) -> Vec<String> {
        self.list()
            .items
            .iter()
            .map(|item| self.relative(&item.locator.to_string()))
            .collect()
    }

    /// What was skipped, as `path: reason kind`, relative to the tree.
    fn skipped(&self) -> Vec<String> {
        self.list()
            .skipped
            .iter()
            .map(|skipped| {
                let reason = match skipped.reason {
                    SkipReason::Unreadable(_) => "unreadable",
                    SkipReason::AlreadyListed => "already listed",
                    SkipReason::NotUtf8 => "not UTF-8",
                };
                format!("{}: {reason}", self.relative(&skipped.location))
            })
            .collect()
    }

    fn relative(&self, location: &str) -> String {
        location
            .strip_prefix(&self.0.path().display().to_string())
            .unwrap_or(location)
            .trim_start_matches('/')
            .to_owned()
    }
}

#[test]
fn audio_files_are_listed_by_extension_in_path_order() {
    let tree = Tree::new();
    tree.copy("audio/same-song.flac", "Artist/Album/01 Song.flac")
        .copy("audio/same-song-128.mp3", "Artist/Album/02 Song.MP3")
        .copy("audio/misnamed.mp3", "Artist/Album/03 Misnamed.mp3")
        .copy("audio/same-song.opus", "Other/b.opus")
        .copy("audio/same-song-aac.m4a", "Other/a.m4a")
        .copy("audio/same-song.wav", "top.wav")
        .copy("images/cover.jpg", "Artist/Album/cover.jpg")
        .write("Artist/Album/notes.txt")
        .write("Artist/Album/rip.log");
    assert_eq!(
        tree.items(),
        [
            "Artist/Album/01 Song.flac",
            "Artist/Album/02 Song.MP3",
            "Artist/Album/03 Misnamed.mp3",
            "Other/a.m4a",
            "Other/b.opus",
            "top.wav",
        ]
    );
    assert_eq!(tree.skipped(), Vec::<String>::new());
}

#[test]
fn wide_and_deep_trees_are_listed_in_full() {
    let tree = Tree::new();
    let mut expected = Vec::new();
    for artist in 0..12 {
        for album in 0..4 {
            for track in 0..3 {
                let path = format!("Artist {artist:02}/Album {album}/CD1/{track:02}.flac");
                tree.write(&path);
                expected.push(path);
            }
        }
    }
    expected.sort();
    for _ in 0..3 {
        assert_eq!(tree.items(), expected);
    }
}

#[test]
fn hidden_entries_are_skipped() {
    let tree = Tree::new();
    tree.copy("audio/same-song.flac", "Album/song.flac")
        .write("Album/._song.flac")
        .copy("audio/same-song.flac", ".Trash-1000/files/old.flac")
        .copy("audio/same-song.flac", "Album/.hidden/song.flac");
    assert_eq!(tree.items(), ["Album/song.flac"]);
}

#[test]
fn change_tokens_are_size_and_mtime() {
    let tree = Tree::new();
    tree.copy("audio/same-song.flac", "a.flac");
    let when = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    File::options()
        .write(true)
        .open(tree.path("a.flac"))
        .unwrap()
        .set_modified(when)
        .unwrap();
    let listing = tree.list();
    let size = fs::metadata(sap_fixtures::path("audio/same-song.flac"))
        .unwrap()
        .len();
    assert_eq!(
        listing.items[0].token,
        ChangeToken {
            size,
            modified: when
        }
    );
}

#[test]
fn an_unreachable_root_is_unavailable() {
    let tree = Tree::new();
    tree.write("file.flac");
    for root in [tree.path("gone"), tree.path("file.flac")] {
        let error = FolderSource::new(&root)
            .list(&CancelToken::new())
            .unwrap_err();
        assert!(
            matches!(&error, SourceError::Unavailable { location, .. }
                if *location == root.display().to_string()),
            "{error:?}"
        );
    }
}

#[test]
fn listing_can_be_cancelled() {
    let tree = Tree::new();
    tree.copy("audio/same-song.flac", "a.flac");
    let cancel = CancelToken::new();
    cancel.cancel();
    assert!(matches!(
        tree.source().list(&cancel),
        Err(SourceError::Cancelled)
    ));
}

#[test]
fn the_source_describes_itself() {
    let tree = Tree::new();
    let info = tree.source().info();
    assert_eq!(info.kind, FOLDER_KIND);
    assert_eq!(info.location, tree.0.path().display().to_string());
    assert!(info.capabilities.seekable && info.capabilities.known_durations);
    assert_eq!(tree.source().root(), tree.0.path());
}

#[test]
fn items_read_as_tracks() {
    let tree = Tree::new();
    tree.copy("audio/misnamed.mp3", "x/misnamed.mp3")
        .write("x/broken.flac");
    let source = tree.source();
    let track = source
        .read(&Locator::File(tree.path("x/misnamed.mp3")))
        .unwrap();
    assert_eq!(track.audio.codec, Codec::Flac);
    assert_eq!(track.title.as_deref(), Some("Misnamed"));
    let broken = Locator::File(tree.path("x/broken.flac"));
    let error = source.read(&broken).unwrap_err();
    assert!(
        matches!(&error, SourceError::Item { location, .. } if *location == broken.to_string()),
        "{error:?}"
    );
}

#[test]
fn items_open_as_seekable_streams() {
    let tree = Tree::new();
    tree.copy("audio/same-song.flac", "a.flac");
    let expected = fs::read(tree.path("a.flac")).unwrap();
    let mut stream = tree
        .source()
        .open(&Locator::File(tree.path("a.flac")))
        .unwrap();
    assert!(stream.is_seekable());
    assert_eq!(stream.byte_len(), u64::try_from(expected.len()).ok());
    let mut bytes = Vec::new();
    stream.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, expected);
    stream.seek(SeekFrom::Start(0)).unwrap();
    let mut magic = [0; 4];
    stream.read_exact(&mut magic).unwrap();
    assert_eq!(&magic, b"fLaC");
    let missing = tree.source().open(&Locator::File(tree.path("gone.flac")));
    assert!(matches!(missing, Err(SourceError::Item { .. })));
}

#[cfg(unix)]
mod unix {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt as _;
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    use super::*;

    #[test]
    fn symlinked_directories_are_followed_once() {
        let outside = Tree::new();
        outside.copy("audio/same-song.flac", "Album/song.flac");
        let tree = Tree::new();
        tree.copy("audio/same-song.flac", "Real/song.flac");
        symlink(outside.path("Album"), tree.path("Linked")).unwrap();
        // A second way into Real, and a loop back to the root.
        symlink(tree.path("Real"), tree.path("Alias")).unwrap();
        symlink(tree.0.path(), tree.path("Real/Up")).unwrap();
        assert_eq!(tree.items(), ["Linked/song.flac", "Real/song.flac"]);
        assert_eq!(
            tree.skipped(),
            ["Alias: already listed", "Real/Up: already listed"]
        );
    }

    #[test]
    fn links_to_one_directory_list_it_under_the_first_name() {
        let outside = Tree::new();
        outside.copy("audio/same-song.flac", "Album/song.flac");
        let tree = Tree::new();
        symlink(outside.path("Album"), tree.path("B")).unwrap();
        symlink(outside.path("Album"), tree.path("A")).unwrap();
        for _ in 0..5 {
            assert_eq!(tree.items(), ["A/song.flac"]);
            assert_eq!(tree.skipped(), ["B: already listed"]);
        }
    }

    #[test]
    fn network_mounts_cant_be_watched() {
        let tree = Tree::new();
        assert!(tree.source().info().capabilities.can_watch);
        let gone = FolderSource::new(tree.path("gone"));
        assert!(!gone.info().capabilities.can_watch);
    }

    #[test]
    fn symlinked_files_are_listed_and_dangling_links_skipped() {
        let tree = Tree::new();
        tree.copy("audio/same-song.flac", "a.flac");
        symlink(tree.path("a.flac"), tree.path("b.flac")).unwrap();
        symlink(tree.path("gone.flac"), tree.path("c.flac")).unwrap();
        symlink(tree.path("gone"), tree.path("d")).unwrap();
        assert_eq!(tree.items(), ["a.flac", "b.flac"]);
        assert_eq!(tree.skipped(), ["c.flac: unreadable", "d: unreadable"]);
    }

    #[test]
    fn unreadable_directories_are_skipped() {
        let tree = Tree::new();
        tree.copy("audio/same-song.flac", "Open/a.flac")
            .copy("audio/same-song.flac", "Locked/b.flac");
        let locked = tree.path("Locked");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        // Root can read anything, which would make this test meaningless.
        let readable_anyway = fs::read_dir(&locked).is_ok();
        let (items, skipped) = (tree.items(), tree.skipped());
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        if !readable_anyway {
            assert_eq!(items, ["Open/a.flac"]);
            assert_eq!(skipped, ["Locked: unreadable"]);
        }
    }

    #[test]
    fn paths_that_arent_utf8_are_skipped() {
        let tree = Tree::new();
        tree.copy("audio/same-song.flac", "ok.flac");
        let bad = tree.0.path().join(OsStr::from_bytes(b"bad\xFF.flac"));
        fs::copy(sap_fixtures::path("audio/same-song.flac"), &bad).unwrap();
        assert_eq!(tree.items(), ["ok.flac"]);
        assert_eq!(tree.skipped(), ["bad\u{FFFD}.flac: not UTF-8"]);
    }
}
