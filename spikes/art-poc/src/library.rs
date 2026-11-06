// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The albums shown: covers from the sample library, or the committed fixture images.

use std::fs;
use std::path::{Path, PathBuf};

/// One album in the list.
#[derive(Debug, Clone)]
pub(crate) struct Album {
    pub(crate) artist: String,
    pub(crate) title: String,
    pub(crate) cover: PathBuf,
}

/// Up to `limit` albums from `testdata/covers/<artist>/<album>/cover.jpg`, sorted. Without the
/// sample library, the committed fixture images stand in.
pub(crate) fn albums(limit: usize) -> Vec<Album> {
    let mut albums = sample_covers(&sap_fixtures::testdata_dir().join("covers"));
    if albums.is_empty() {
        albums = fixture_covers();
    }
    albums.truncate(limit.max(1));
    albums
}

fn sample_covers(covers: &Path) -> Vec<Album> {
    let mut albums = Vec::new();
    for artist in sorted_dirs(covers) {
        for album in sorted_dirs(&artist) {
            let cover = album.join("cover.jpg");
            if cover.is_file() {
                albums.push(Album {
                    artist: name(&artist),
                    title: name(&album),
                    cover,
                });
            }
        }
    }
    albums
}

/// The committed images, including the odd shapes and the broken ones.
pub(crate) fn fixture_covers() -> Vec<Album> {
    [
        ("cover.jpg", "JPEG cover"),
        ("cover.png", "PNG cover"),
        ("cover.webp", "WebP cover"),
        ("wide.jpg", "Wide cover"),
        ("tall.png", "Tall cover"),
        ("tiny.png", "Tiny cover"),
        ("truncated.jpg", "Truncated JPEG"),
        ("not-an-image.jpg", "Not an image"),
    ]
    .into_iter()
    .map(|(file, title)| Album {
        artist: "Fixtures".to_owned(),
        title: title.to_owned(),
        cover: sap_fixtures::path(&format!("images/{file}")),
    })
    .collect()
}

fn sorted_dirs(dir: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    dirs
}

fn name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_covers_two_levels_down_in_order() {
        let dir = tempfile::tempdir().unwrap();
        for album in ["B/Two", "A/One", "A/No Cover"] {
            fs::create_dir_all(dir.path().join(album)).unwrap();
        }
        fs::write(dir.path().join("A/One/cover.jpg"), "").unwrap();
        fs::write(dir.path().join("B/Two/cover.jpg"), "").unwrap();
        let albums = sample_covers(dir.path());
        let names: Vec<_> = albums
            .iter()
            .map(|album| format!("{}/{}", album.artist, album.title))
            .collect();
        assert_eq!(names, ["A/One", "B/Two"]);
    }

    #[test]
    fn the_fixture_covers_exist() {
        for album in fixture_covers() {
            assert!(album.cover.is_file(), "{}", album.cover.display());
        }
    }
}
