// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The sample library (`cargo xtask sample-library`).
//!
//! Copies a few albums from the music folder into `testdata/` with plain reads, then derives
//! every variant (transcodes, retagged copies, artwork layouts, synthetic files) from those copies.
//! Nothing ever opens a file in the music folder for writing, and ffmpeg never reads from it.

mod config;
mod guard;
mod id3;
mod variants;

use std::ffi::OsStr;
use std::fs::File;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, ensure};
use sap_fixtures::{SAMPLE_FILE, SampleLibrary, SampleTree, count_files, is_audio_file};

pub(crate) use config::Config;

use crate::tools;

/// Builds the sample library from the configured albums.
pub(crate) fn run(root: &Path) -> Result<()> {
    let config = Config::load(&root.join("xtask").join("sample-library.toml"))?;
    let source = music_dir()?;
    let destination = sap_fixtures::testdata_dir();
    println!(
        "Building {} from {} (read-only)",
        destination.display(),
        source.display()
    );
    let library = build(&config, &source, &destination)?;
    let (audio, images) = library.trees.iter().fold((0, 0), |(audio, images), tree| {
        (audio + tree.audio_files, images + tree.image_files)
    });
    println!(
        "Built {} trees: {audio} audio files and {images} images.",
        library.trees.len()
    );
    Ok(())
}

/// The music folder: `$SAP_MUSIC`, or `~/Music`.
fn music_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("SAP_MUSIC") {
        return Ok(PathBuf::from(dir));
    }
    let home = std::env::var_os("HOME").context("neither SAP_MUSIC nor HOME is set")?;
    Ok(Path::new(&home).join("Music"))
}

/// Builds the sample library in `destination` from albums in `source`.
pub(crate) fn build(config: &Config, source: &Path, destination: &Path) -> Result<SampleLibrary> {
    ensure!(
        source.is_dir(),
        "the music folder {} doesn't exist",
        source.display()
    );
    guard::check_destination(source, destination)?;
    tools::require(&["ffmpeg", "metaflac"])?;
    guard::prepare_destination(destination)?;
    // Check again now that the destination exists, in case something changed in between.
    guard::check_destination(source, destination)?;

    let mut builder = Builder {
        source: guard::resolve(source)?,
        destination: guard::resolve(destination)?,
        trees: Vec::new(),
    };
    builder.copy_albums(&config.albums)?;
    if config.copy_all_covers {
        builder.copy_covers()?;
    }
    variants::build(&mut builder, &config.variants)?;
    builder.finish()
}

/// Builds the library's trees and records them.
pub(crate) struct Builder {
    source: PathBuf,
    destination: PathBuf,
    /// Each tree's path and description, in the order built.
    trees: Vec<(String, &'static str)>,
}

impl Builder {
    /// Starts a tree, such as `formats/flac`, and returns its directory.
    pub(crate) fn tree(&mut self, path: &str, description: &'static str) -> Result<PathBuf> {
        println!("  {path}");
        let dir = self.destination.join(path);
        std::fs::create_dir_all(&dir)?;
        self.trees.push((path.to_owned(), description));
        Ok(dir)
    }

    /// A scratch directory for intermediate files, removed when the build finishes.
    pub(crate) fn work_dir(&self) -> Result<PathBuf> {
        let dir = self.destination.join(".work");
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    /// The copy of an album, which every variant is derived from.
    pub(crate) fn copied_album(&self, album: &str) -> PathBuf {
        self.destination.join("music").join(album)
    }

    /// The first `limit` audio files of a copied album, in file name order.
    pub(crate) fn tracks(&self, album: &str, limit: usize) -> Result<Vec<PathBuf>> {
        let mut tracks: Vec<PathBuf> = files_under(&self.copied_album(album))?
            .into_iter()
            .filter(|path| is_audio_file(path))
            .collect();
        tracks.truncate(limit);
        ensure!(!tracks.is_empty(), "album {album:?} has no audio files");
        Ok(tracks)
    }

    /// The copied album's `cover.jpg`, if it has one.
    pub(crate) fn cover(&self, album: &str) -> Option<PathBuf> {
        Some(self.copied_album(album).join("cover.jpg")).filter(|path| path.is_file())
    }

    fn copy_albums(&mut self, albums: &[String]) -> Result<()> {
        let music = self.tree("music", "Albums copied unchanged from the music folder.")?;
        for album in albums {
            let from = self.source.join(album);
            let resolved = guard::resolve(&from)?;
            ensure!(
                resolved.starts_with(&self.source) && resolved.is_dir(),
                "album {album:?} isn't a folder inside {}",
                self.source.display()
            );
            for file in files_under(&resolved)? {
                if is_audio_file(&file) || sap_fixtures::is_image_file(&file) {
                    let relative = file.strip_prefix(&resolved)?;
                    copy_file(&file, &music.join(album).join(relative))?;
                }
            }
        }
        Ok(())
    }

    fn copy_covers(&mut self) -> Result<()> {
        let covers = self.tree("covers", "Every album's cover.jpg from the music folder.")?;
        for file in files_under(&self.source)? {
            if file.file_name() == Some(OsStr::new("cover.jpg")) {
                let relative = file.strip_prefix(&self.source)?;
                copy_file(&file, &covers.join(relative))?;
            }
        }
        Ok(())
    }

    fn finish(self) -> Result<SampleLibrary> {
        let work = self.destination.join(".work");
        if work.exists() {
            std::fs::remove_dir_all(&work)?;
        }
        let mut library = SampleLibrary::default();
        for (path, description) in self.trees {
            let counts = count_files(&self.destination.join(&path))?;
            library.trees.push(SampleTree {
                path,
                description: description.to_owned(),
                audio_files: counts.audio,
                image_files: counts.images,
            });
        }
        std::fs::write(self.destination.join(SAMPLE_FILE), library.to_toml()?)?;
        Ok(library)
    }
}

/// Every regular file under `dir`, sorted. Symlinks aren't followed.
pub(crate) fn files_under(dir: &Path) -> Result<Vec<PathBuf>> {
    fn walk(dir: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
        for entry in
            std::fs::read_dir(dir).with_context(|| format!("couldn't list {}", dir.display()))?
        {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                walk(&entry.path(), files)?;
            } else if kind.is_file() {
                files.push(entry.path());
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    walk(dir, &mut files)?;
    files.sort();
    Ok(files)
}

/// Copies a file with a plain read of `from`. Never overwrites `to`.
pub(crate) fn copy_file(from: &Path, to: &Path) -> Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut reader =
        File::open(from).with_context(|| format!("couldn't read {}", from.display()))?;
    let mut writer =
        File::create_new(to).with_context(|| format!("couldn't create {}", to.display()))?;
    std::io::copy(&mut reader, &mut writer)
        .with_context(|| format!("couldn't copy {}", from.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::SystemTime;

    use super::*;

    #[test]
    fn files_under_lists_regular_files_sorted_without_following_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("b/c")).unwrap();
        for file in ["b/c/2.flac", "a.flac", "b/1.flac"] {
            std::fs::write(root.join(file), "").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("b"), root.join("link")).unwrap();
        let files: Vec<_> = files_under(root)
            .unwrap()
            .into_iter()
            .map(|path| path.strip_prefix(root).unwrap().to_path_buf())
            .collect();
        assert_eq!(
            files,
            [
                PathBuf::from("a.flac"),
                PathBuf::from("b/1.flac"),
                PathBuf::from("b/c/2.flac")
            ]
        );
    }

    #[test]
    fn copy_file_copies_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("from.flac");
        let to = dir.path().join("new/dir/to.flac");
        std::fs::write(&from, "audio").unwrap();
        copy_file(&from, &to).unwrap();
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "audio");
        assert!(copy_file(&from, &to).is_err());
    }

    /// Every path under `dir` with its size and modification time.
    fn snapshot(dir: &Path) -> BTreeMap<PathBuf, (u64, SystemTime)> {
        files_under(dir)
            .unwrap()
            .into_iter()
            .map(|path| {
                let metadata = path.metadata().unwrap();
                (path, (metadata.len(), metadata.modified().unwrap()))
            })
            .collect()
    }

    /// A small music folder made from the committed fixtures.
    fn fixture_music(root: &Path) -> PathBuf {
        let music = root.join("music");
        let files = [
            (
                "audio/same-song-aac.m4a",
                "Fixture Artist/Fixture Album/01 Same Song.m4a",
            ),
            (
                "audio/same-song-alac.m4a",
                "Fixture Artist/Fixture Album/02 Same Song.m4a",
            ),
            (
                "audio/compilation.m4a",
                "Fixture Artist/Fixture Album/03 Various.m4a",
            ),
            ("images/cover.jpg", "Fixture Artist/Fixture Album/cover.jpg"),
            (
                "audio/compilation.m4a",
                "Various Artists/Comp/01 Various Song.m4a",
            ),
            ("images/cover.png", "Various Artists/Comp/cover.jpg"),
            ("audio/same-song-aac.m4a", "The Band/Album/01 Song.m4a"),
            ("images/wide.jpg", "Other/Not Copied/cover.jpg"),
            ("playlists/simple.m3u", "Other/Not Copied/notes.m3u"),
        ];
        for (fixture, path) in files {
            copy_file(&sap_fixtures::path(fixture), &music.join(path)).unwrap();
        }
        music
    }

    fn fixture_config() -> Config {
        Config::parse(
            r#"
albums = ["Fixture Artist/Fixture Album", "Various Artists/Comp", "The Band/Album"]
copy_all_covers = true

[variants]
tracks = 2
transcode = "Fixture Artist/Fixture Album"
overlap = ["Various Artists/Comp"]
retag = "Fixture Artist/Fixture Album"
compilation = "Various Artists/Comp"
sort = "The Band/Album"
tiny_files = 25
deep_levels = 3
"#,
        )
        .unwrap()
    }

    #[test]
    #[ignore = "needs ffmpeg and metaflac (cargo xtask test --sample)"]
    fn builds_every_tree_without_touching_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let music = fixture_music(dir.path());
        let before = snapshot(&music);
        let testdata = dir.path().join("testdata");

        let library = build(&fixture_config(), &music, &testdata).unwrap();

        assert_eq!(snapshot(&music), before, "the music folder changed");
        let counts = |path: &str| {
            let tree = library
                .tree(path)
                .unwrap_or_else(|| panic!("no tree {path}"));
            (tree.audio_files, tree.image_files)
        };
        assert_eq!(counts("music"), (5, 2));
        assert_eq!(counts("covers"), (0, 3));
        assert_eq!(counts("formats/flac"), (2, 1));
        assert_eq!(counts("formats/flac-24-96"), (1, 1));
        assert_eq!(counts("formats/opus"), (2, 1));
        assert_eq!(counts("overlap"), (1, 1));
        assert_eq!(counts("tags/none"), (2, 0));
        assert_eq!(counts("tags/sort"), (1, 0));
        assert_eq!(counts("art/none"), (2, 0));
        assert_eq!(counts("art/multi-disc"), (2, 1));
        assert_eq!(counts("art/artist-image"), (2, 2));
        assert_eq!(counts("scale/deep"), (1, 0));
        assert_eq!(counts("scale/many"), (25, 0));
        assert_eq!(SampleLibrary::read(&testdata).unwrap(), library);
        assert!(!testdata.join(".work").exists());

        // Rebuilding replaces the previous build.
        build(&fixture_config(), &music, &testdata).unwrap();
        assert_eq!(snapshot(&music), before, "the music folder changed");
    }

    #[test]
    fn refuses_to_build_inside_the_source() {
        let dir = tempfile::tempdir().unwrap();
        let music = fixture_music(dir.path());
        let before = snapshot(&music);
        let error = build(&fixture_config(), &music, &music.join("testdata"))
            .unwrap_err()
            .to_string();
        assert!(error.contains("inside the music folder"), "{error}");
        assert_eq!(snapshot(&music), before);
    }
}
