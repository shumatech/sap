// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use sap_core::model::GenericArt;
use tempfile::TempDir;

use super::*;
use crate::fixture::{LibraryFixture, track};

/// A music folder, a library over it, and a thumbnail cache.
struct Setup {
    music: TempDir,
    cache: TempDir,
    library: LibraryFixture,
    source: sap_core::model::SourceId,
}

impl Setup {
    fn new() -> Self {
        let music = tempfile::tempdir().unwrap();
        let mut library = LibraryFixture::new();
        let source = library.source("Music", &music.path().display().to_string());
        Self {
            music,
            cache: tempfile::tempdir().unwrap(),
            library,
            source,
        }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.music.path().join(relative)
    }

    /// Copies a fixture to `relative`.
    fn copy(&self, fixture: &str, relative: &str) -> &Self {
        let to = self.path(relative);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(sap_fixtures::path(fixture), &to).unwrap();
        self
    }

    /// Adds an audio file at `relative` (copied from `fixture`) as track `number` of album "A".
    fn track(&mut self, fixture: &str, relative: &str, number: u32) -> AlbumId {
        self.copy(fixture, relative);
        let path = self.path(relative);
        self.library.add(
            self.source,
            track(&path.display().to_string())
                .artist("X")
                .album("A")
                .title(&format!("T{number}"))
                .number(number),
        );
        self.library.reader_albums()[0]
    }

    fn resolver(&self, settings: ArtSettings) -> ArtResolver {
        ArtResolver::open(self.library.path(), self.cache.path(), settings).unwrap()
    }

    /// The album's cover as `width×height`, or `none`.
    fn cover(&self, album: AlbumId, settings: ArtSettings) -> String {
        size(self.resolver(settings).load(&ArtKey::Album(album)).unwrap())
    }
}

trait Albums {
    fn reader_albums(&self) -> Vec<AlbumId>;
}

impl Albums for LibraryFixture {
    fn reader_albums(&self) -> Vec<AlbumId> {
        use sap_core::ports::{ArtistScope, Browse, LibraryRead as _};
        self.reader()
            .albums(ArtistScope::All, &Browse::default())
            .unwrap()
            .into_iter()
            .map(|album| album.id)
            .collect()
    }
}

/// An image's size as `width×height`, or `none`.
fn size(bytes: Option<Vec<u8>>) -> String {
    bytes.map_or_else(
        || "none".to_owned(),
        |bytes| {
            let image = image::load_from_memory(&bytes).unwrap();
            format!("{}×{}", image.width(), image.height())
        },
    )
}

#[test]
fn a_cover_file_wins_by_name_whatever_its_case() {
    let mut setup = Setup::new();
    let album = setup.track("audio/no-tags.flac", "A/1.flac", 1);
    setup
        .copy("images/wide.jpg", "A/Folder.PNG.jpg")
        .copy("images/tall.png", "A/FOLDER.png")
        .copy("images/wide.jpg", "A/Cover.JPG");
    assert_eq!(
        setup.cover(album, ArtSettings::default()),
        "640×360",
        "cover beats folder"
    );
    fs::remove_file(setup.path("A/Cover.JPG")).unwrap();
    assert_eq!(setup.cover(album, ArtSettings::default()), "300×600");
}

#[test]
fn disc_folders_find_the_cover_above_them() {
    let mut setup = Setup::new();
    setup.track("audio/no-tags.flac", "A/CD1/1.flac", 1);
    let album = setup.track("audio/no-tags.flac", "A/CD2/1.flac", 2);
    setup.copy("images/tall.png", "A/cover.png");
    assert_eq!(setup.cover(album, ArtSettings::default()), "300×600");
}

#[test]
fn parents_outside_the_source_are_not_searched() {
    let mut setup = Setup::new();
    let album = setup.track("audio/no-tags.flac", "1.flac", 1);
    // The source's own parent: not the user's music.
    let above = setup.music.path().parent().unwrap().join("cover.png");
    let existed = above.exists();
    assert_eq!(setup.cover(album, ArtSettings::default()), "none");
    assert_eq!(above.exists(), existed);
}

#[test]
fn embedded_art_comes_after_files_unless_preferred() {
    let mut setup = Setup::new();
    let album = setup.track("audio/same-song.flac", "A/1.flac", 1);
    assert_eq!(
        setup.cover(album, ArtSettings::default()),
        "300×300",
        "the embedded cover.jpg"
    );
    setup.copy("images/wide.jpg", "A/cover.jpg");
    assert_eq!(setup.cover(album, ArtSettings::default()), "640×360");
    let prefer = ArtSettings {
        prefer_embedded: true,
        ..ArtSettings::default()
    };
    assert_eq!(setup.cover(album, prefer), "300×300");
}

#[test]
fn embedded_art_from_the_first_track_that_has_any() {
    let mut setup = Setup::new();
    setup.track("audio/no-tags.flac", "A/1.flac", 1);
    let album = setup.track("audio/same-song-320.mp3", "A/2.mp3", 2);
    assert_eq!(setup.cover(album, ArtSettings::default()), "300×300");
}

#[test]
fn an_image_that_doesnt_decode_falls_through() {
    let mut setup = Setup::new();
    let album = setup.track("audio/same-song.flac", "A/1.flac", 1);
    setup.copy("images/not-an-image.jpg", "A/cover.jpg");
    fs::write(setup.path("A/folder.jpg"), b"").unwrap();
    setup.copy("images/tall.png", "A/front.png");
    assert_eq!(setup.cover(album, ArtSettings::default()), "300×600");
    fs::remove_file(setup.path("A/front.png")).unwrap();
    assert_eq!(
        setup.cover(album, ArtSettings::default()),
        "300×300",
        "then embedded"
    );
}

#[test]
fn a_truncated_jpeg_still_shows_what_it_has() {
    // The decoder fills the missing part, as it would when sap-ui decodes the file itself.
    let mut setup = Setup::new();
    let album = setup.track("audio/no-tags.flac", "A/1.flac", 1);
    setup.copy("images/truncated.jpg", "A/cover.jpg");
    assert_eq!(setup.cover(album, ArtSettings::default()), "300×300");
}

#[test]
fn no_art_is_the_generic_image() {
    let mut setup = Setup::new();
    let album = setup.track("audio/no-tags.flac", "A/1.flac", 1);
    assert_eq!(setup.cover(album, ArtSettings::default()), "none");
    let resolver = setup.resolver(ArtSettings::default());
    assert_eq!(
        resolver.load(&ArtKey::Generic(GenericArt::Album)).unwrap(),
        None
    );
}

#[test]
fn preferred_copies_directories_come_first() {
    let mut setup = Setup::new();
    let nas = setup.library.source("NAS", "/nonexistent-nas");
    setup.copy("audio/no-tags.flac", "Lossy/1.mp3");
    setup.copy("images/wide.jpg", "Lossy/cover.jpg");
    setup.copy("audio/no-tags.flac", "Lossless/1.flac");
    setup.copy("images/tall.png", "Lossless/cover.png");
    let lossy = setup.path("Lossy/1.mp3").display().to_string();
    let lossless = setup.path("Lossless/1.flac").display().to_string();
    let copy = |path: &str, codec: sap_core::model::Codec| {
        track(path)
            .artist("X")
            .album("A")
            .title("T")
            .number(1)
            .audio(sap_core::model::AudioProperties::new(codec))
    };
    setup
        .library
        .add(setup.source, copy(&lossy, sap_core::model::Codec::Mp3));
    setup
        .library
        .add(nas, copy(&lossless, sap_core::model::Codec::Flac));
    let album = setup.library.reader_albums()[0];
    assert_eq!(
        setup.cover(album, ArtSettings::default()),
        "300×600",
        "the FLAC copy is preferred, so its directory is searched first"
    );
}

#[test]
fn files_outside_the_library_use_their_own_directory() {
    let setup = Setup::new();
    setup
        .copy("audio/same-song.flac", "Loose/song.flac")
        .copy("images/tall.png", "Loose/folder.png");
    let resolver = setup.resolver(ArtSettings::default());
    let key = ArtKey::File(Locator::File(setup.path("Loose/song.flac")));
    assert_eq!(size(resolver.load(&key).unwrap()), "300×600");
    fs::remove_file(setup.path("Loose/folder.png")).unwrap();
    assert_eq!(size(resolver.load(&key).unwrap()), "300×300", "embedded");
}

#[test]
fn large_images_are_shrunk() {
    let mut setup = Setup::new();
    let album = setup.track("audio/no-tags.flac", "A/1.flac", 1);
    setup.copy("images/huge.jpg", "A/cover.jpg");
    assert_eq!(setup.cover(album, ArtSettings::default()), "640×640");
}

#[test]
fn the_cache_is_used_until_the_source_changes() {
    let music = tempfile::tempdir().unwrap();
    let cache_dir = tempfile::tempdir().unwrap();
    let source = music.path().join("cover.jpg");
    fs::copy(sap_fixtures::path("images/cover.jpg"), &source).unwrap();
    let cache = ThumbCache::new(cache_dir.path().join("art"));
    let loads = AtomicUsize::new(0);
    let load = || {
        loads.fetch_add(1, Ordering::Relaxed);
        Ok(Some(fs::read(&source)?))
    };
    let first = cache.get(&source, load).unwrap();
    let second = cache.get(&source, load).unwrap();
    assert_eq!(first, second);
    assert_eq!(
        loads.load(Ordering::Relaxed),
        1,
        "the second came from the cache"
    );

    let later = SystemTime::now() + Duration::from_secs(60);
    fs::File::options()
        .write(true)
        .open(&source)
        .unwrap()
        .set_modified(later)
        .unwrap();
    cache.get(&source, load).unwrap();
    assert_eq!(
        loads.load(Ordering::Relaxed),
        2,
        "a new mtime makes a new thumbnail"
    );

    let names: Vec<String> = fs::read_dir(cache_dir.path().join("art"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names.len(), 2);
    assert!(
        names
            .iter()
            .all(|name| Path::new(name).extension().is_some_and(|ext| ext == "jpg")),
        "{names:?}"
    );
}

#[test]
fn a_missing_image_from_the_loader_is_not_cached() {
    let music = tempfile::tempdir().unwrap();
    let cache_dir = tempfile::tempdir().unwrap();
    let source = music.path().join("song.flac");
    fs::copy(sap_fixtures::path("audio/no-tags.flac"), &source).unwrap();
    let cache = ThumbCache::new(cache_dir.path());
    assert_eq!(cache.get(&source, || Ok(None)).unwrap(), None);
    assert!(cache.get(&source, || Ok(Some(b"junk".to_vec()))).is_err());
    assert_eq!(fs::read_dir(cache_dir.path()).unwrap().count(), 0);
}

#[test]
#[ignore = "needs the sample library (cargo xtask sample-library)"]
fn sample_art_trees_resolve_as_expected() {
    use sap_core::ports::{ArtistScope, Browse, CancelToken, LibraryRead as _};

    use crate::scanner::{ScanMode, Scanner};
    use crate::sources::FolderSource;
    use crate::{LibraryDb, ReadConn};

    for (tree, found) in [
        ("both", true),
        ("embedded-only", true),
        ("file-only", true),
        ("multi-disc", true),
        ("none", false),
    ] {
        let root = sap_fixtures::testdata_dir().join("art").join(tree);
        let data = tempfile::tempdir().unwrap();
        let db_path = data.path().join("library.db");
        let mut db = LibraryDb::open(&db_path).unwrap();
        let write = db.write().unwrap();
        let source = write
            .add_source(
                "folder",
                tree,
                &root.display().to_string(),
                SystemTime::UNIX_EPOCH,
            )
            .unwrap();
        write.commit().unwrap();
        Scanner::new()
            .scan(
                &mut db,
                source,
                &FolderSource::new(&root),
                ScanMode::Incremental,
                &CancelToken::new(),
                &mut |_| {},
            )
            .unwrap();
        let albums = ReadConn::open(&db_path, Vec::new())
            .unwrap()
            .albums(ArtistScope::All, &Browse::default())
            .unwrap();
        assert_eq!(albums.len(), 1, "{tree}");
        let resolver =
            ArtResolver::open(&db_path, &data.path().join("art"), ArtSettings::default()).unwrap();
        let cover = resolver.load(&ArtKey::Album(albums[0].id)).unwrap();
        assert_eq!(cover.is_some(), found, "{tree}");
    }
}
