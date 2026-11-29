// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::time::SystemTime;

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

    /// The album's cover as `width×height`, or `none`, searched for afresh.
    fn cover(&self, album: AlbumId, settings: ArtSettings) -> String {
        self.forget();
        size(self.resolver(settings).load(&ArtKey::Album(album)).unwrap())
    }

    /// The artist's image as `width×height`, or `none`, searched for afresh.
    fn artist_image(&self, name: &str) -> String {
        self.forget();
        let key = ArtKey::Artist(self.artist(name));
        size(self.resolver(ArtSettings::default()).load(&key).unwrap())
    }

    /// Forgets every remembered result.
    fn forget(&self) {
        self.sql(
            "UPDATE albums SET art_path = NULL, art_source = NULL; \
             UPDATE artists SET image_path = NULL;",
        );
    }

    fn sql(&self, sql: &str) {
        self.library.db().conn().execute_batch(sql).unwrap();
    }

    fn artist(&self, name: &str) -> ArtistId {
        ArtistId(
            self.library
                .db()
                .conn()
                .query_row("SELECT id FROM artists WHERE name = ?1", [name], |row| {
                    row.get(0)
                })
                .unwrap(),
        )
    }

    /// What the library remembers about an album's cover: `source path`, with the path relative
    /// to the music folder, or `-` when not searched for.
    fn remembered(&self, album: AlbumId) -> String {
        let (path, source): (Option<String>, Option<String>) = self
            .library
            .db()
            .conn()
            .query_row(
                "SELECT art_path, art_source FROM albums WHERE id = ?1",
                [album.0],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        let path = path.map(|path| {
            Path::new(&path)
                .strip_prefix(self.music.path())
                .unwrap()
                .display()
                .to_string()
        });
        match (source, path) {
            (None, _) => "-".to_owned(),
            (Some(source), None) => source,
            (Some(source), Some(path)) => format!("{source} {path}"),
        }
    }

    /// What the library remembers about an artist's image, as stored.
    fn remembered_image(&self, name: &str) -> Option<String> {
        self.library
            .db()
            .conn()
            .query_row(
                "SELECT image_path FROM artists WHERE name = ?1",
                [name],
                |row| row.get(0),
            )
            .unwrap()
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
fn a_files_embedded_picture_is_all_it_shows() {
    let setup = Setup::new();
    setup
        .copy("audio/same-song.flac", "Loose/song.flac")
        .copy("audio/no-tags.flac", "Loose/bare.flac")
        .copy("images/tall.png", "Loose/cover.png");
    let resolver = setup.resolver(ArtSettings::default());
    let file = |name: &str| Locator::File(setup.path(name));
    assert_eq!(
        size(
            resolver
                .load(&ArtKey::Embedded(file("Loose/song.flac")))
                .unwrap()
        ),
        "300×300",
        "the picture, though the folder's cover would win for the file"
    );
    assert_eq!(
        size(
            resolver
                .load(&ArtKey::File(file("Loose/song.flac")))
                .unwrap()
        ),
        "300×600"
    );
    assert_eq!(
        resolver
            .load(&ArtKey::Embedded(file("Loose/bare.flac")))
            .unwrap(),
        None,
        "no picture is nothing, not the folder's cover"
    );
    let prefer = setup.resolver(ArtSettings {
        prefer_embedded: true,
        ..ArtSettings::default()
    });
    assert_eq!(
        prefer
            .load(&ArtKey::Embedded(file("Loose/bare.flac")))
            .unwrap(),
        None,
        "whatever the preference"
    );
}

#[test]
fn a_files_embedded_picture_is_a_thumbnail_file_too() {
    let setup = Setup::new();
    setup
        .copy("audio/same-song.flac", "Loose/song.flac")
        .copy("audio/no-tags.flac", "Loose/bare.flac")
        .copy("images/tall.png", "Loose/cover.png");
    let resolver = setup.resolver(ArtSettings::default());
    let key = ArtKey::Embedded(Locator::File(setup.path("Loose/song.flac")));
    let (shown, path) = file_of(&resolver, &key).unwrap();
    assert_eq!(shown, "300×300");
    assert!(path.starts_with(setup.cache.path()), "{}", path.display());
    let bare = ArtKey::Embedded(Locator::File(setup.path("Loose/bare.flac")));
    assert_eq!(file_of(&resolver, &bare), None);
}

#[test]
fn large_images_are_shrunk() {
    let mut setup = Setup::new();
    let album = setup.track("audio/no-tags.flac", "A/1.flac", 1);
    setup.copy("images/huge.jpg", "A/cover.jpg");
    assert_eq!(setup.cover(album, ArtSettings::default()), "640×640");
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

#[test]
fn artist_images_are_found_up_the_tree() {
    let mut setup = Setup::new();
    setup.track("audio/no-tags.flac", "X/A/CD1/1.flac", 1);
    assert_eq!(setup.artist_image("X"), "none");
    setup.copy("images/tall.png", "X/Artist.PNG");
    assert_eq!(
        setup.artist_image("X"),
        "300×600",
        "two levels up, any case"
    );
    setup.copy("images/wide.jpg", "X/A/artist.jpg");
    assert_eq!(setup.artist_image("X"), "640×360", "the nearest first");
    fs::remove_file(setup.path("X/A/artist.jpg")).unwrap();
    fs::remove_file(setup.path("X/Artist.PNG")).unwrap();
    setup.copy("images/tall.png", "artist.png");
    assert_eq!(
        setup.artist_image("X"),
        "300×600",
        "the top of the source is searched"
    );
}

#[test]
fn artist_images_are_not_searched_above_the_source() {
    let mut setup = Setup::new();
    let inner = setup
        .library
        .source("Inner", &setup.path("Inner").display().to_string());
    setup.copy("audio/no-tags.flac", "Inner/Y/1.flac");
    setup.copy("images/tall.png", "artist.png");
    let path = setup.path("Inner/Y/1.flac").display().to_string();
    setup
        .library
        .add(inner, track(&path).artist("Y").album("B").title("T"));
    assert_eq!(setup.artist_image("Y"), "none");
}

#[test]
fn credited_artists_have_images_too() {
    let mut setup = Setup::new();
    setup.copy("audio/no-tags.flac", "Guest/Duets/1.flac");
    setup.copy("images/tall.png", "Guest/artist.jpg");
    let path = setup.path("Guest/Duets/1.flac").display().to_string();
    let source = setup.source;
    setup.library.add(
        source,
        track(&path)
            .artists(&["Guest"])
            .album_artist("Someone Else")
            .album("Duets")
            .title("T"),
    );
    assert_eq!(setup.artist_image("Guest"), "300×600");
}

#[test]
fn an_artists_own_albums_are_searched_before_those_they_are_credited_on() {
    let mut setup = Setup::new();
    // `X and the Band/` sorts before `X/`: a space is before a slash.
    setup.copy("audio/no-tags.flac", "X and the Band/Hits/1.flac");
    setup.copy("audio/no-tags.flac", "X/Solo/1.flac");
    setup.copy("images/wide.jpg", "X and the Band/artist.jpg");
    setup.copy("images/tall.png", "X/artist.png");
    let source = setup.source;
    for (relative, album_artist, album) in [
        ("X and the Band/Hits/1.flac", "X and the Band", "Hits"),
        ("X/Solo/1.flac", "X", "Solo"),
    ] {
        let path = setup.path(relative).display().to_string();
        setup.library.add(
            source,
            track(&path)
                .artist("X")
                .album_artist(album_artist)
                .album(album)
                .title("T"),
        );
    }
    assert_eq!(setup.artist_image("X"), "300×600", "X's own folder");
    assert_eq!(setup.artist_image("X and the Band"), "640×360");
}

#[test]
fn results_are_remembered() {
    let mut setup = Setup::new();
    let album = setup.track("audio/same-song.flac", "X/A/1.flac", 1);
    assert_eq!(setup.remembered(album), "-");
    let resolver = setup.resolver(ArtSettings::default());
    let key = ArtKey::Album(album);
    assert_eq!(size(resolver.load(&key).unwrap()), "300×300");
    assert_eq!(setup.remembered(album), "embedded X/A/1.flac");

    // A cover file that would now win isn't searched for: the remembered track is used.
    setup.copy("images/wide.jpg", "X/A/cover.jpg");
    assert_eq!(size(resolver.load(&key).unwrap()), "300×300");
    assert_eq!(
        size(setup.resolver(ArtSettings::default()).load(&key).unwrap()),
        "300×300",
        "remembered across resolvers"
    );

    setup.forget();
    assert_eq!(size(resolver.load(&key).unwrap()), "640×360");
    assert_eq!(setup.remembered(album), "file X/A/cover.jpg");

    setup.copy("images/tall.png", "X/artist.png");
    let artist = ArtKey::Artist(setup.artist("X"));
    assert_eq!(size(resolver.load(&artist).unwrap()), "300×600");
    let image = setup.path("X/artist.png").display().to_string();
    assert_eq!(setup.remembered_image("X"), Some(image));
}

#[test]
fn nothing_found_is_remembered_too() {
    let mut setup = Setup::new();
    let album = setup.track("audio/no-tags.flac", "X/A/1.flac", 1);
    let resolver = setup.resolver(ArtSettings::default());
    let key = ArtKey::Album(album);
    assert_eq!(resolver.load(&key).unwrap(), None);
    assert_eq!(setup.remembered(album), "none");
    let artist = ArtKey::Artist(setup.artist("X"));
    assert_eq!(resolver.load(&artist).unwrap(), None);
    assert_eq!(setup.remembered_image("X"), Some(String::new()));

    setup.copy("images/wide.jpg", "X/A/cover.jpg");
    setup.copy("images/wide.jpg", "X/artist.jpg");
    assert_eq!(resolver.load(&key).unwrap(), None, "until forgotten");
    assert_eq!(resolver.load(&artist).unwrap(), None);
}

#[test]
fn a_remembered_file_thats_gone_is_searched_for_again() {
    let mut setup = Setup::new();
    let album = setup.track("audio/same-song.flac", "X/A/1.flac", 1);
    setup.copy("images/wide.jpg", "X/A/cover.jpg");
    setup.copy("images/wide.jpg", "X/artist.jpg");
    let resolver = setup.resolver(ArtSettings::default());
    let key = ArtKey::Album(album);
    let artist = ArtKey::Artist(setup.artist("X"));
    assert_eq!(size(resolver.load(&key).unwrap()), "640×360");
    assert_eq!(size(resolver.load(&artist).unwrap()), "640×360");

    fs::remove_file(setup.path("X/A/cover.jpg")).unwrap();
    fs::remove_file(setup.path("X/artist.jpg")).unwrap();
    assert_eq!(size(resolver.load(&key).unwrap()), "300×300", "embedded");
    assert_eq!(setup.remembered(album), "embedded X/A/1.flac");
    assert_eq!(resolver.load(&artist).unwrap(), None);
    assert_eq!(setup.remembered_image("X"), Some(String::new()));
}

#[test]
fn new_settings_forget_what_was_found() {
    let mut setup = Setup::new();
    let album = setup.track("audio/same-song.flac", "X/A/1.flac", 1);
    setup.copy("images/wide.jpg", "X/A/cover.jpg");
    let key = ArtKey::Album(album);
    let load = |settings| size(setup.resolver(settings).load(&key).unwrap());
    assert_eq!(load(ArtSettings::default()), "640×360");
    let prefer = ArtSettings {
        prefer_embedded: true,
        ..ArtSettings::default()
    };
    assert_eq!(load(prefer.clone()), "300×300");
    assert_eq!(load(prefer), "300×300");
    let bigger = ArtSettings {
        cache_limit: DEFAULT_CACHE_LIMIT * 2,
        ..ArtSettings::default()
    };
    assert_eq!(load(bigger), "640×360");
    setup.copy("images/tall.png", "X/A/front.png");
    let renamed = ArtSettings {
        cover_names: vec!["front".to_owned()],
        ..ArtSettings::default()
    };
    assert_eq!(load(renamed), "300×600");
}

#[test]
fn removing_a_source_forgets_the_art_it_held() {
    let mut setup = Setup::new();
    let album = setup.track("audio/same-song.flac", "X/A/1.flac", 1);
    let nas = setup.library.source("NAS", "/nonexistent-nas");
    setup.library.add(
        nas,
        track("/nonexistent-nas/X/A/1.flac")
            .artist("X")
            .album("A")
            .title("T2")
            .number(2),
    );
    let resolver = setup.resolver(ArtSettings::default());
    resolver.load(&ArtKey::Album(album)).unwrap();
    resolver.load(&ArtKey::Artist(setup.artist("X"))).unwrap();
    assert_ne!(setup.remembered(album), "-");
    let write = setup.library.write();
    write.remove_source(nas).unwrap();
    write.commit().unwrap();
    assert_eq!(setup.remembered(album), "-");
    assert_eq!(setup.remembered_image("X"), None);
}

#[test]
fn every_scan_forgets_the_art_of_its_source_so_new_images_are_found() {
    use sap_core::ports::CancelToken;

    use crate::LibraryDb;
    use crate::scanner::{ScanMode, Scanner};
    use crate::sources::FolderSource;

    let music = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    for (fixture, relative) in [
        ("audio/same-song.flac", "X/A/1.flac"),
        ("audio/no-tags.flac", "X/B/1.flac"),
    ] {
        let to = music.path().join(relative);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(sap_fixtures::path(fixture), to).unwrap();
    }
    let db_path = data.path().join("library.db");
    let mut db = LibraryDb::open(&db_path).unwrap();
    let write = db.write().unwrap();
    let root = music.path().display().to_string();
    let source = write
        .add_source("folder", "Music", &root, SystemTime::UNIX_EPOCH)
        .unwrap();
    write.commit().unwrap();
    let scan = |db: &mut LibraryDb| {
        Scanner::new()
            .scan(
                db,
                source,
                &FolderSource::new(music.path()),
                ScanMode::Incremental,
                &CancelToken::new(),
                &mut |_| {},
            )
            .unwrap()
    };
    scan(&mut db);
    let album = |relative: &str| {
        let locator = music.path().join(relative).display().to_string();
        AlbumId(
            db.conn()
                .query_row(
                    "SELECT album_id FROM tracks WHERE locator = ?1",
                    [locator],
                    |row| row.get(0),
                )
                .unwrap(),
        )
    };
    let (a, b) = (album("X/A/1.flac"), album("X/B/1.flac"));
    assert_ne!(a, b);
    let resolver =
        ArtResolver::open(&db_path, &data.path().join("art"), ArtSettings::default()).unwrap();
    let cover = |album| size(resolver.load(&ArtKey::Album(album)).unwrap());
    assert_eq!((cover(a), cover(b)), ("300×300".into(), "none".into()));
    let artist = ArtistId(
        db.conn()
            .query_row("SELECT artist_id FROM albums WHERE id = ?1", [a.0], |row| {
                row.get(0)
            })
            .unwrap(),
    );
    let image = |artist| size(resolver.load(&ArtKey::Artist(artist)).unwrap());
    assert_eq!(image(artist), "none");

    fs::copy(
        sap_fixtures::path("images/wide.jpg"),
        music.path().join("X/A/cover.jpg"),
    )
    .unwrap();
    fs::copy(
        sap_fixtures::path("images/tall.png"),
        music.path().join("X/B/cover.png"),
    )
    .unwrap();
    fs::copy(
        sap_fixtures::path("images/tall.png"),
        music.path().join("X/artist.png"),
    )
    .unwrap();
    assert_eq!(scan(&mut db).updated, 0, "no audio changed");
    assert_eq!(
        (cover(a), cover(b)),
        ("640×360".into(), "300×600".into()),
        "a found cover and one that was none, both searched for again"
    );
    assert_eq!(
        image(artist),
        "300×600",
        "the artist's image, in a directory with no tracks of its own"
    );
}

/// What a file the resolver gives for `key` holds: `width×height` and where it is, or `none`.
fn file_of(resolver: &ArtResolver, key: &ArtKey) -> Option<(String, PathBuf)> {
    let path = resolver.file(key).unwrap()?;
    Some((size(Some(fs::read(&path).unwrap())), path))
}

#[test]
fn the_cover_is_a_thumbnail_file_in_the_cache() {
    let mut setup = Setup::new();
    let album = setup.track("audio/same-song.flac", "A/1.flac", 1);
    let resolver = setup.resolver(ArtSettings::default());
    // Embedded art.
    let (shown, path) = file_of(&resolver, &ArtKey::Album(album)).unwrap();
    assert_eq!(shown, "300×300");
    assert!(path.starts_with(setup.cache.path()), "{}", path.display());
    assert_eq!(path.extension().and_then(|e| e.to_str()), Some("jpg"));
    // A cover file, shrunk, and the same file asked for by the track's path.
    setup.copy("images/huge.jpg", "A/cover.jpg");
    setup.forget();
    let (shown, path) = file_of(&resolver, &ArtKey::Album(album)).unwrap();
    assert_eq!(shown, "640×640");
    let key = ArtKey::File(Locator::File(setup.path("A/1.flac")));
    assert_eq!(
        file_of(&resolver, &key).map(|(_, by_file)| by_file),
        Some(path)
    );
}

#[test]
fn no_cover_is_no_file() {
    let mut setup = Setup::new();
    let album = setup.track("audio/no-tags.flac", "A/1.flac", 1);
    let resolver = setup.resolver(ArtSettings::default());
    assert_eq!(file_of(&resolver, &ArtKey::Album(album)), None);
    let loose = ArtKey::File(Locator::File(setup.path("A/1.flac")));
    assert_eq!(file_of(&resolver, &loose), None);
    assert_eq!(
        file_of(&resolver, &ArtKey::Generic(GenericArt::Album)),
        None
    );
    // A cache that keeps nothing has no file to give.
    setup.copy("images/tall.png", "A/folder.png");
    setup.forget();
    let keeps_nothing = setup.resolver(ArtSettings {
        cache_limit: 0,
        ..ArtSettings::default()
    });
    assert_eq!(file_of(&keeps_nothing, &ArtKey::Album(album)), None);
}
