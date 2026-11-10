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
use crate::album::VARIOUS_ARTISTS;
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

    /// Tags `relative`, made by [`Setup::tagged`], with a recording year.
    fn dated(&self, relative: &str, year: i32) -> &Self {
        let path = self.path(relative);
        let mut file = lofty::read_from_path(&path).unwrap();
        let tag = file.primary_tag_mut().unwrap();
        tag.insert_text(ItemKey::RecordingDate, year.to_string());
        file.save_to_path(&path, WriteOptions::default()).unwrap();
        self
    }

    /// Copies of the untagged FLAC fixture in `folder`, one a year, tagged as `album` by
    /// `artist`.
    fn album_of(&self, folder: &str, artist: &str, album: &str, years: &[i32]) -> &Self {
        for (n, &year) in years.iter().enumerate() {
            let relative = format!("{folder}/{n}.flac");
            self.tagged(&relative, artist, album, None, false)
                .dated(&relative, year);
        }
        self
    }

    fn scan_with(
        &mut self,
        scanner: &Scanner,
        cancel: &CancelToken,
    ) -> Result<ScanReport, ScanError> {
        let provider = FolderSource::new(self.music.path());
        scanner.scan(
            &mut self.db,
            self.source,
            &provider,
            ScanMode::Incremental,
            cancel,
            &mut |_| {},
        )
    }

    fn try_scan(&mut self) -> Result<ScanReport, ScanError> {
        self.scan_with(&Scanner::new(), &CancelToken::new())
    }

    fn scan(&mut self) -> ScanReport {
        self.try_scan().unwrap()
    }

    /// Scans, returning the report and the files read, sorted and relative to the folder.
    fn scan_recording(&mut self, mode: ScanMode) -> (ScanReport, Vec<String>) {
        let provider = Recording {
            inner: FolderSource::new(self.music.path()),
            reads: std::sync::Mutex::new(Vec::new()),
        };
        let report = Scanner::new()
            .scan(
                &mut self.db,
                self.source,
                &provider,
                mode,
                &CancelToken::new(),
                &mut |_| {},
            )
            .unwrap();
        let root = self.music.path().display().to_string();
        let mut reads: Vec<String> = provider
            .reads
            .into_inner()
            .unwrap()
            .into_iter()
            .map(|path| {
                path.trim_start_matches(&root)
                    .trim_start_matches('/')
                    .to_owned()
            })
            .collect();
        reads.sort();
        (report, reads)
    }

    fn status(&self) -> SourceStatus {
        self.reader().sources().unwrap()[0].status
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

    /// `album (year) tracks` for every album.
    fn dated_albums(&self) -> Vec<String> {
        let mut albums: Vec<String> = self
            .reader()
            .albums(ArtistScope::All, &Browse::default())
            .unwrap()
            .into_iter()
            .map(|album| {
                let year = album
                    .year
                    .map_or_else(|| "-".to_owned(), |year| year.to_string());
                format!("{} ({year}) {}", album.title, album.track_count)
            })
            .collect();
        albums.sort();
        albums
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

/// A folder source that records the files it reads.
struct Recording {
    inner: FolderSource,
    reads: std::sync::Mutex<Vec<String>>,
}

impl SourceProvider for Recording {
    fn info(&self) -> sap_core::ports::SourceInfo {
        self.inner.info()
    }

    fn list(&self, cancel: &CancelToken) -> Result<sap_core::ports::Listing, SourceError> {
        self.inner.list(cancel)
    }

    fn read(&self, item: &Locator) -> Result<Track, SourceError> {
        self.reads.lock().unwrap().push(item.to_string());
        self.inner.read(item)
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
    assert_eq!(report.added, 6);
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
    assert_eq!(report.added, 1);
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
    assert_eq!(report.added, 1);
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
fn an_album_is_dated_by_its_latest_track() {
    let mut setup = Setup::new();
    setup.album_of(
        "WMW",
        "AC/DC",
        "Who Made Who",
        &[1986, 1980, 1976, 1985, 1981],
    );
    setup.scan();
    assert_eq!(setup.dated_albums(), ["Who Made Who (1986) 5"]);
    let years: Vec<Option<i32>> = setup
        .reader()
        .tracks(&TrackSet::AllAlbums(ArtistScope::All), &Browse::default())
        .unwrap()
        .into_iter()
        .map(|track| track.year)
        .collect();
    assert_eq!(
        years,
        [1986, 1980, 1976, 1985, 1981].map(Some),
        "each track keeps its own year"
    );
}

#[test]
fn copies_in_two_folders_are_one_album_and_dated_albums_stay_apart() {
    let mut setup = Setup::new();
    setup
        .album_of("flac/WMW", "AC/DC", "Who Made Who", &[1986, 1980, 1976])
        .album_of("mp3/WMW", "AC/DC", "Who Made Who", &[1976, 1980, 1986])
        .album_of("PG1", "Peter Gabriel", "Peter Gabriel", &[1977, 1976])
        .album_of("PG2", "Peter Gabriel", "Peter Gabriel", &[1978]);
    setup.scan();
    assert_eq!(
        setup.dated_albums(),
        [
            "Peter Gabriel (1977) 2",
            "Peter Gabriel (1978) 1",
            "Who Made Who (1986) 6"
        ]
    );
}

#[test]
fn a_later_track_redates_its_album() {
    let mut setup = Setup::new();
    setup.album_of("X", "A", "X", &[1975, 1975]);
    setup.scan();
    assert_eq!(setup.dated_albums(), ["X (1975) 2"]);

    setup
        .tagged("X/bonus.flac", "A", "X", None, false)
        .dated("X/bonus.flac", 2011);
    let (_, reads) = setup.scan_recording(ScanMode::Incremental);
    assert_eq!(reads, ["X/bonus.flac"], "the siblings come from their rows");
    assert_eq!(setup.dated_albums(), ["X (2011) 3"]);
    assert_eq!(setup.count("albums"), 1, "the old album is gone");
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
        ScanMode::Incremental,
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
            ScanMode::Incremental,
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
        ScanMode::Incremental,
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
    let plan = ScanPlan {
        read: vec![
            item("/m/a/1.flac"),
            item("/m/a/sub/1.flac"),
            item("/m/a/z.flac"),
            item("/m/b/1.flac"),
        ],
        removed: vec![(TrackId(7), "/m/c/gone.flac".to_owned())],
        ..ScanPlan::default()
    };
    let batches: Vec<Vec<(String, usize, usize)>> = batches(directories(&plan), 2)
        .into_iter()
        .map(|batch| {
            batch
                .into_iter()
                .map(|(dir, work)| {
                    (
                        dir.display().to_string(),
                        work.read.len(),
                        work.removed.len(),
                    )
                })
                .collect()
        })
        .collect();
    assert_eq!(
        batches,
        [
            vec![("/m/a".to_owned(), 2, 0)],
            vec![("/m/a/sub".to_owned(), 1, 0), ("/m/b".to_owned(), 1, 0)],
            vec![("/m/c".to_owned(), 0, 1)],
        ]
    );
}

#[test]
fn rescans_read_only_what_changed() {
    let mut setup = Setup::new();
    setup
        .copy("audio/same-song.flac", "A/1.flac")
        .copy("audio/same-song.flac", "A/2.flac")
        .copy("audio/same-song.flac", "A/3.flac")
        .copy("audio/mono.mp3", "B/1.mp3");
    let (report, reads) = setup.scan_recording(ScanMode::Incremental);
    assert_eq!((report.added, report.unchanged), (4, 0));
    assert_eq!(reads.len(), 4);

    let (report, reads) = setup.scan_recording(ScanMode::Incremental);
    assert_eq!((report.added, report.updated, report.removed), (0, 0, 0));
    assert_eq!(report.unchanged, 4);
    assert_eq!(
        reads,
        Vec::<String>::new(),
        "nothing changed, so nothing is read"
    );

    // Touch one, replace one, delete one, add one.
    let later = SystemTime::now() + Duration::from_secs(60);
    fs::File::options()
        .write(true)
        .open(setup.path("A/1.flac"))
        .unwrap()
        .set_modified(later)
        .unwrap();
    setup.copy("audio/chirp.flac", "A/2.flac");
    fs::remove_file(setup.path("A/3.flac")).unwrap();
    setup.copy("audio/unicode.flac", "C/1.flac");
    let (report, reads) = setup.scan_recording(ScanMode::Incremental);
    assert_eq!(reads, ["A/1.flac", "A/2.flac", "C/1.flac"]);
    assert_eq!(
        (
            report.added,
            report.updated,
            report.removed,
            report.unchanged
        ),
        (1, 2, 1, 1)
    );
    let mut titles: Vec<String> = setup
        .reader()
        .track_rows(&TrackSet::AllAlbums(ArtistScope::All), &Browse::default())
        .unwrap()
        .into_iter()
        .map(|row| row.title)
        .collect();
    titles.sort();
    assert_eq!(
        titles,
        ["Chirp", "Mono", "Same Song", "Ünïcödé Sóng ★ 東京 🎵"]
    );
}

#[test]
fn a_full_rescan_reads_everything() {
    let mut setup = Setup::new();
    setup
        .copy("audio/same-song.flac", "A/1.flac")
        .copy("audio/mono.mp3", "B/1.mp3");
    setup.scan();
    let (report, reads) = setup.scan_recording(ScanMode::Full);
    assert_eq!(reads, ["A/1.flac", "B/1.mp3"]);
    assert_eq!((report.updated, report.unchanged), (2, 0));
}

#[test]
fn album_artists_follow_a_changed_sibling() {
    let mut setup = Setup::new();
    setup
        .tagged("X/1.flac", "A", "X", None, false)
        .tagged("X/2.flac", "A", "X", None, false);
    setup.scan();
    assert_eq!(setup.albums(), ["A / X"]);

    setup.tagged("X/3.flac", "B", "X", None, false);
    let (_, reads) = setup.scan_recording(ScanMode::Incremental);
    assert_eq!(reads, ["X/3.flac"], "the siblings come from their rows");
    assert_eq!(setup.albums(), [format!("{VARIOUS_ARTISTS} / X")]);
    assert_eq!(setup.count("albums"), 1, "the old album is gone");

    fs::remove_file(setup.path("X/3.flac")).unwrap();
    setup.scan();
    assert_eq!(setup.albums(), ["A / X"]);
    let artists: Vec<String> = setup
        .reader()
        .artists(ArtistView::Track, &Browse::default())
        .unwrap()
        .into_iter()
        .map(|artist| artist.name)
        .collect();
    assert_eq!(artists, ["A"]);
    assert_eq!(setup.count("artists"), 1, "B and Various Artists are gone");
}

#[test]
fn an_unmounted_source_keeps_its_tracks() {
    let mut setup = Setup::new();
    setup.copy("audio/same-song.flac", "A/1.flac");
    setup.scan();
    assert_eq!(setup.status(), SourceStatus::Ok);

    let parked = setup.music.path().with_extension("away");
    fs::rename(setup.music.path(), &parked).unwrap();
    let result = setup.try_scan();
    fs::rename(&parked, setup.music.path()).unwrap();
    assert!(
        matches!(
            result,
            Err(ScanError::Source(SourceError::Unavailable { .. }))
        ),
        "{result:?}"
    );
    assert_eq!(setup.count("tracks"), 1);
    assert_eq!(setup.status(), SourceStatus::Missing);

    let report = setup.scan();
    assert_eq!((report.unchanged, report.removed), (1, 0));
    assert_eq!(setup.status(), SourceStatus::Ok);
}

#[test]
fn an_emptied_mount_point_keeps_its_tracks() {
    let mut setup = Setup::new();
    setup.copy("audio/same-song.flac", "A/1.flac");
    setup.scan();
    fs::remove_dir_all(setup.path("A")).unwrap();
    let result = setup.try_scan();
    assert!(
        matches!(result, Err(ScanError::Emptied { tracks: 1, .. })),
        "{result:?}"
    );
    assert!(result.unwrap_err().to_string().contains("is it mounted?"));
    assert_eq!(setup.count("tracks"), 1);
    assert_eq!(setup.status(), SourceStatus::Missing);
}

#[test]
fn a_cancelled_scan_restores_the_status() {
    let mut setup = Setup::new();
    setup.copy("audio/same-song.flac", "A/1.flac");
    setup.scan();
    fs::remove_dir_all(setup.path("A")).unwrap();
    assert!(setup.try_scan().is_err());
    assert_eq!(setup.status(), SourceStatus::Missing);

    setup.copy("audio/same-song.flac", "A/1.flac");
    let cancel = CancelToken::new();
    cancel.cancel();
    assert!(matches!(
        setup.scan_with(&Scanner::new(), &cancel),
        Err(ScanError::Cancelled)
    ));
    assert_eq!(setup.status(), SourceStatus::Missing);
}

#[test]
fn the_source_is_scanning_meanwhile() {
    let mut setup = Setup::new();
    setup.copy("audio/same-song.flac", "A/1.flac");
    let reader = setup.reader();
    let provider = FolderSource::new(setup.music.path());
    let mut seen = Vec::new();
    Scanner::new()
        .scan(
            &mut setup.db,
            setup.source,
            &provider,
            ScanMode::Incremental,
            &CancelToken::new(),
            &mut |_| seen.push(reader.sources().unwrap()[0].status),
        )
        .unwrap();
    assert!(seen.len() >= 2, "at the start and the end: {seen:?}");
    assert!(
        seen.iter().all(|status| *status == SourceStatus::Scanning),
        "{seen:?}"
    );
    assert_eq!(setup.status(), SourceStatus::Ok);
}

#[cfg(unix)]
#[test]
fn rows_under_an_unreadable_directory_are_kept() {
    use std::os::unix::fs::PermissionsExt as _;

    let mut setup = Setup::new();
    setup
        .copy("audio/same-song.flac", "Open/1.flac")
        .copy("audio/same-song.flac", "Locked/1.flac");
    setup.scan();
    let locked = setup.path("Locked");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let readable_anyway = fs::read_dir(&locked).is_ok();
    let report = setup.try_scan();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    if !readable_anyway {
        let report = report.unwrap();
        assert_eq!((report.removed, report.unchanged), (0, 1));
        assert_eq!(report.skipped.len(), 1);
        assert_eq!(setup.count("tracks"), 2);
    }
}

#[test]
fn a_changed_file_that_no_longer_reads_keeps_its_row() {
    let mut setup = Setup::new();
    setup.copy("audio/same-song.flac", "A/1.flac");
    setup.scan();
    fs::write(setup.path("A/1.flac"), b"truncated by a failed copy").unwrap();
    let report = setup.scan();
    assert_eq!(report.failed.len(), 1);
    assert_eq!((report.updated, report.removed), (0, 0));
    assert_eq!(setup.count("tracks"), 1);
    // Its old token is kept, so the next scan tries again.
    assert_eq!(setup.scan().failed.len(), 1);
}

#[test]
fn merging_into_a_parent_reads_only_files_outside_the_children() {
    let mut setup = Setup::new();
    setup
        .copy("audio/same-song.flac", "A/1.flac")
        .copy("audio/mono.mp3", "B/1.mp3")
        .copy("audio/chirp.flac", "C/1.flac");
    // A and B were sources of their own before the parent was added.
    let children: Vec<SourceId> = ["A", "B"]
        .iter()
        .map(|name| {
            let location = setup.path(name).display().to_string();
            let write = setup.db.write().unwrap();
            let id = write
                .add_source("folder", name, &location, SystemTime::UNIX_EPOCH)
                .unwrap();
            write.commit().unwrap();
            let provider = FolderSource::new(setup.path(name));
            Scanner::new()
                .scan(
                    &mut setup.db,
                    id,
                    &provider,
                    ScanMode::Incremental,
                    &CancelToken::new(),
                    &mut |_| {},
                )
                .unwrap();
            id
        })
        .collect();
    let before: Vec<i64> = {
        let mut statement = setup
            .db
            .conn()
            .prepare("SELECT id FROM tracks ORDER BY id")
            .unwrap();
        statement
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };

    let write = setup.db.write().unwrap();
    write.merge_sources(setup.source, &children).unwrap();
    write.commit().unwrap();
    let (report, reads) = setup.scan_recording(ScanMode::Incremental);
    assert_eq!(reads, ["C/1.flac"]);
    assert_eq!((report.added, report.unchanged), (1, 2));
    assert_eq!(setup.count("sources"), 1);
    let kept: i64 = setup
        .db
        .conn()
        .query_row(
            "SELECT count(*) FROM tracks WHERE id IN (SELECT value FROM json_each(?1))",
            [json_list(&before)],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(kept, 2, "the children's rows were moved, not re-added");
}

/// A JSON array of ids.
fn json_list(ids: &[i64]) -> String {
    let ids: Vec<String> = ids.iter().map(ToString::to_string).collect();
    format!("[{}]", ids.join(","))
}

#[test]
#[ignore = "needs the sample library (cargo xtask sample-library)"]
fn sample_overlap_copies_replace_the_lossy_tracks() {
    let testdata = sap_fixtures::testdata_dir();
    let data = tempfile::tempdir().unwrap();
    let mut db = LibraryDb::open(&data.path().join("library.db")).unwrap();
    let add_and_scan = |db: &mut LibraryDb, tree: &str| {
        let location = testdata.join(tree);
        let write = db.write().unwrap();
        let id = write
            .add_source(
                "folder",
                tree,
                &location.display().to_string(),
                SystemTime::UNIX_EPOCH,
            )
            .unwrap();
        write.commit().unwrap();
        Scanner::new()
            .scan(
                db,
                id,
                &FolderSource::new(&location),
                ScanMode::Incremental,
                &CancelToken::new(),
                &mut |_| {},
            )
            .unwrap()
    };
    let shown = |db: &LibraryDb| {
        let reader = ReadConn::open(db.path().unwrap(), Vec::new()).unwrap();
        let albums = reader
            .albums(ArtistScope::All, &Browse::default())
            .unwrap()
            .len();
        let tracks = reader
            .tracks(&TrackSet::AllAlbums(ArtistScope::All), &Browse::default())
            .unwrap();
        (albums, tracks, reader.sources().unwrap())
    };

    let music = add_and_scan(&mut db, "music");
    assert_eq!(music.failed, []);
    let (albums, tracks, _) = shown(&db);

    let overlap = add_and_scan(&mut db, "overlap");
    assert_eq!(overlap.added, 4);
    let (albums_after, tracks_after, sources) = shown(&db);
    assert_eq!(albums_after, albums, "the FLAC copies joined their albums");
    assert_eq!(
        tracks_after.len(),
        tracks.len(),
        "and replaced tracks instead of adding"
    );
    let flac: Vec<&Track> = tracks_after
        .iter()
        .filter(|track| track.audio.codec == Codec::Flac)
        .collect();
    assert_eq!(flac.len(), 4, "the lossless copies are the ones shown");
    let hidden: Vec<u64> = sources.iter().map(|source| source.hidden_count).collect();
    assert_eq!(hidden, [4, 0]);
}
