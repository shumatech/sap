// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::fs;
use std::path::PathBuf;

use lofty::config::WriteOptions;
use lofty::file::{AudioFile as _, TaggedFileExt as _};
use lofty::tag::{Accessor as _, ItemKey, Tag};
use sap_core::model::Codec;
use sap_core::ports::{
    ArtistScope, ArtistView, Browse, ChangeToken, LibraryRead as _, SkipReason, TrackSet,
};
use tempfile::TempDir;

use super::*;
use crate::album_artist::VARIOUS_ARTISTS;
use crate::read::ReadConn;
use crate::sources::FolderSource;

/// A temporary music folder and library.
struct Setup {
    music: TempDir,
    db: LibraryDb,
    source: SourceId,
    _data: TempDir,
}

impl Setup {
    fn new() -> Self {
        let music = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let mut db = LibraryDb::open(&data.path().join("library.db")).unwrap();
        let write = db.write().unwrap();
        let source = write
            .add_source(
                "folder",
                "Music",
                &music.path().display().to_string(),
                SystemTime::UNIX_EPOCH,
            )
            .unwrap();
        write.commit().unwrap();
        Self {
            music,
            db,
            source,
            _data: data,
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

    /// Copies the untagged FLAC fixture to `relative` and tags it.
    fn tagged(
        &self,
        relative: &str,
        artist: &str,
        album: &str,
        album_artist: Option<&str>,
        compilation: bool,
    ) -> &Self {
        self.copy("audio/no-tags.flac", relative);
        let path = self.path(relative);
        let mut file = lofty::read_from_path(&path).unwrap();
        let mut tag = Tag::new(file.primary_tag_type());
        tag.set_title(relative.to_owned());
        tag.set_artist(artist.to_owned());
        tag.set_album(album.to_owned());
        if let Some(album_artist) = album_artist {
            tag.insert_text(ItemKey::AlbumArtist, album_artist.to_owned());
        }
        if compilation {
            tag.insert_text(ItemKey::FlagCompilation, "1".to_owned());
        }
        file.insert_tag(tag);
        file.save_to_path(&path, WriteOptions::default()).unwrap();
        self
    }

    fn scan_with(
        &mut self,
        scanner: &Scanner,
        cancel: &CancelToken,
    ) -> Result<ScanReport, ScanError> {
        let provider = FolderSource::new(self.music.path());
        scanner.scan(&mut self.db, self.source, &provider, cancel, &mut |_| {})
    }

    fn scan(&mut self) -> ScanReport {
        self.scan_with(&Scanner::new(), &CancelToken::new())
            .unwrap()
    }

    fn reader(&self) -> ReadConn {
        ReadConn::open(self.db.path().unwrap(), vec!["The".to_owned()]).unwrap()
    }

    /// `album artist / album` for every album.
    fn albums(&self) -> Vec<String> {
        self.reader()
            .albums(ArtistScope::All, &Browse::default())
            .unwrap()
            .into_iter()
            .map(|album| format!("{} / {}", album.artist, album.title))
            .collect()
    }

    fn count(&self, table: &str) -> i64 {
        self.db
            .conn()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap()
    }
}

#[test]
fn a_folder_of_fixtures_becomes_a_library() {
    let mut setup = Setup::new();
    setup
        .copy(
            "audio/same-song.flac",
            "Fixture Artist/Fixture Album/01.flac",
        )
        .copy("audio/chirp.flac", "Fixture Artist/Fixture Album/02.flac")
        .copy("audio/mono.mp3", "Fixture Artist/Fixture Album/03.mp3")
        .copy("audio/multi-value.flac", "Collabs/01.flac")
        .copy("audio/sort-tags.flac", "Sorted/01.flac")
        .copy("audio/unicode.flac", "Unicode/01.flac")
        .copy("images/cover.jpg", "Fixture Artist/Fixture Album/cover.jpg");
    let report = setup.scan();
    assert_eq!(report.tracks, 6);
    assert!(report.failed.is_empty() && report.skipped.is_empty());

    let reader = setup.reader();
    let artists: Vec<String> = reader
        .artists(ArtistView::Album, &Browse::default())
        .unwrap()
        .into_iter()
        .map(|artist| format!("{} {}", artist.name, artist.track_count))
        .collect();
    assert_eq!(
        artists,
        [
            "Artist One 1",
            "Björk & Sigur Rós 1",
            "Fixture Artist 3",
            "The Fixture Band 1"
        ]
    );
    let credited: Vec<String> = reader
        .artists(ArtistView::Track, &Browse::default())
        .unwrap()
        .into_iter()
        .map(|artist| artist.name)
        .collect();
    assert!(credited.contains(&"Artist Two".to_owned()), "{credited:?}");
    let album = reader
        .albums(ArtistScope::All, &Browse::default())
        .unwrap()
        .into_iter()
        .find(|album| album.title == "Fixture Album")
        .unwrap();
    let titles: Vec<String> = reader
        .track_rows(
            &TrackSet::Album {
                album: album.id,
                artist: ArtistScope::All,
            },
            &Browse::default(),
        )
        .unwrap()
        .into_iter()
        .map(|row| row.title)
        .collect();
    assert_eq!(titles, ["Same Song", "Chirp", "Mono"]);
    let scanned: Option<i64> = setup
        .db
        .conn()
        .query_row("SELECT last_scan_at FROM sources", [], |row| row.get(0))
        .unwrap();
    assert!(scanned.is_some());
}

#[test]
fn rows_carry_the_files_size_and_mtime() {
    let mut setup = Setup::new();
    setup.copy("audio/same-song.flac", "a.flac");
    setup.scan();
    let metadata = fs::metadata(setup.path("a.flac")).unwrap();
    let (size, mtime): (i64, i64) = setup
        .db
        .conn()
        .query_row("SELECT size, mtime FROM tracks", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    assert_eq!(size.unsigned_abs(), metadata.len());
    assert_eq!(
        mtime,
        crate::db::columns::time_ns(metadata.modified().unwrap())
    );
}

#[test]
fn a_misnamed_file_is_read_by_its_contents() {
    let mut setup = Setup::new();
    setup.copy("audio/misnamed.mp3", "x/misnamed.mp3");
    setup.scan();
    let tracks = setup
        .reader()
        .tracks(&TrackSet::AllAlbums(ArtistScope::All), &Browse::default())
        .unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].audio.codec, Codec::Flac);
}

#[test]
fn unreadable_files_are_reported_and_skipped() {
    let mut setup = Setup::new();
    setup.copy("audio/same-song.flac", "ok.flac");
    fs::write(setup.path("broken.flac"), b"not audio at all").unwrap();
    let report = setup.scan();
    assert_eq!(report.tracks, 1);
    assert_eq!(report.failed.len(), 1);
    let failed = &report.failed[0];
    assert!(failed.location.ends_with("broken.flac"), "{failed:?}");
    assert!(failed.error.starts_with("couldn't read "), "{failed:?}");
    assert!(
        failed.error.contains(": "),
        "the cause is included: {failed:?}"
    );
}

#[cfg(unix)]
#[test]
fn link_loops_are_reported_and_skipped() {
    let mut setup = Setup::new();
    setup.copy("audio/same-song.flac", "Album/a.flac");
    std::os::unix::fs::symlink(setup.music.path(), setup.path("Album/Loop")).unwrap();
    let report = setup.scan();
    assert_eq!(report.tracks, 1);
    assert_eq!(report.skipped.len(), 1);
    assert!(matches!(
        report.skipped[0].reason,
        SkipReason::AlreadyListed
    ));
}

#[test]
fn compilations_and_mixed_artists_go_under_various_artists() {
    let mut setup = Setup::new();
    setup
        .tagged("Hits/1.flac", "A", "Hits", None, false)
        .tagged("Hits/2.flac", "B", "Hits", None, false)
        .tagged("Best/1.flac", "C", "Best", None, false)
        .tagged("Best/2.flac", "c", "Best", None, false)
        .tagged("Now/1.flac", "D", "Now", None, true)
        .tagged("Now/2.flac", "D", "Now", None, false)
        .tagged(
            "Ram/1.flac",
            "Daft Punk feat. Pharrell",
            "RAM",
            Some("Daft Punk"),
            false,
        )
        .tagged("Ram/2.flac", "Daft Punk", "RAM", None, false)
        .copy("audio/compilation.m4a", "Comp/04.m4a");
    setup.scan();
    let mut albums = setup.albums();
    albums.sort();
    assert_eq!(
        albums,
        [
            "C / Best",
            "Daft Punk / RAM",
            format!("{VARIOUS_ARTISTS} / Fixture Compilation").as_str(),
            format!("{VARIOUS_ARTISTS} / Hits").as_str(),
            format!("{VARIOUS_ARTISTS} / Now").as_str(),
        ]
    );
}

#[test]
fn rescanning_replaces_rows_instead_of_adding() {
    let mut setup = Setup::new();
    setup
        .copy("audio/same-song.flac", "A/1.flac")
        .copy("audio/multi-value.flac", "B/1.flac");
    setup.scan();
    let counts = |setup: &Setup| {
        ["tracks", "albums", "artists", "track_artists"].map(|table| setup.count(table))
    };
    let before = counts(&setup);
    setup.scan();
    assert_eq!(counts(&setup), before);
}

#[test]
fn a_cancelled_scan_stops_and_keeps_written_batches() {
    let mut setup = Setup::new();
    for n in 0..5 {
        setup.copy("audio/same-song.flac", &format!("Dir {n}/a.flac"));
    }
    let cancelled = CancelToken::new();
    cancelled.cancel();
    assert!(matches!(
        setup.scan_with(&Scanner::new(), &cancelled),
        Err(ScanError::Cancelled)
    ));
    assert_eq!(setup.count("tracks"), 0);

    // One file per batch and one thread: cancel once the second has been read.
    let cancel = CancelToken::new();
    let scanner = Scanner::new()
        .threads(1)
        .batch(1)
        .progress_interval(Duration::ZERO);
    let provider = FolderSource::new(setup.music.path());
    let result = scanner.scan(
        &mut setup.db,
        setup.source,
        &provider,
        &cancel,
        &mut |progress| {
            if progress.read == 2 {
                cancel.cancel();
            }
        },
    );
    assert!(matches!(result, Err(ScanError::Cancelled)), "{result:?}");
    assert_eq!(setup.count("tracks"), 1, "the first batch was written");
}

#[test]
fn progress_is_throttled_and_ends_complete() {
    let mut setup = Setup::new();
    for n in 0..20 {
        setup.copy("audio/same-song.flac", &format!("Dir {}/{n}.flac", n % 4));
    }
    let provider = FolderSource::new(setup.music.path());
    let mut reports = Vec::new();
    let start = Instant::now();
    Scanner::new()
        .batch(3)
        .scan(
            &mut setup.db,
            setup.source,
            &provider,
            &CancelToken::new(),
            &mut |progress| reports.push(*progress),
        )
        .unwrap();
    let elapsed = start.elapsed();
    let allowed = 2 + usize::try_from(elapsed.as_millis() / 100).unwrap();
    assert!(
        reports.len() <= allowed,
        "{} reports in {elapsed:?}",
        reports.len()
    );
    assert_eq!(reports.first().map(|p| (p.total, p.read)), Some((20, 0)));
    assert_eq!(
        reports.last(),
        Some(&ScanProgress {
            total: 20,
            read: 20,
            failed: 0
        })
    );
}

#[test]
fn an_unavailable_source_is_an_error() {
    let mut setup = Setup::new();
    let provider = FolderSource::new(setup.path("gone"));
    let result = Scanner::new().scan(
        &mut setup.db,
        setup.source,
        &provider,
        &CancelToken::new(),
        &mut |_| {},
    );
    assert!(
        matches!(
            result,
            Err(ScanError::Source(SourceError::Unavailable { .. }))
        ),
        "{result:?}"
    );
}

#[test]
fn batches_keep_directories_whole_in_path_order() {
    let item = |path: &str| SourceItem {
        locator: Locator::File(PathBuf::from(path)),
        token: ChangeToken {
            size: 0,
            modified: SystemTime::UNIX_EPOCH,
        },
    };
    // Sorted as paths, a subdirectory's files fall between its parent's.
    let items = [
        item("/m/a/1.flac"),
        item("/m/a/sub/1.flac"),
        item("/m/a/z.flac"),
        item("/m/b/1.flac"),
        item("/m/c/1.flac"),
    ];
    let paths: Vec<Vec<Vec<String>>> = batches(&items, 2)
        .into_iter()
        .map(|batch| {
            batch
                .into_iter()
                .map(|dir| dir.iter().map(|item| item.locator.to_string()).collect())
                .collect()
        })
        .collect();
    assert_eq!(
        paths,
        [
            vec![vec!["/m/a/1.flac".to_owned(), "/m/a/z.flac".to_owned()]],
            vec![
                vec!["/m/a/sub/1.flac".to_owned()],
                vec!["/m/b/1.flac".to_owned()]
            ],
            vec![vec!["/m/c/1.flac".to_owned()]],
        ]
    );
}
