// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::fs;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use sap_core::model::{Locator, SourceStatus, Track};
use sap_core::ports::{Listing, SourceInfo};
use tempfile::TempDir;

use super::*;
use crate::sources::FolderSource;

mod tags;

/// How long any one event may take.
const TIMEOUT: Duration = Duration::from_secs(20);

/// A music folder, a library, and a running service whose events are collected.
struct Harness {
    music: TempDir,
    _data: TempDir,
    db: PathBuf,
    service: Option<LibraryService>,
    /// A handle that outlives the service.
    stale: LibraryHandle,
    events: Receiver<LibraryEvent>,
}

impl Harness {
    fn new() -> Self {
        Self::with(ServiceOptions::default())
    }

    /// A service whose sources under a `slow` folder list nothing until cancelled.
    fn with_slow_sources() -> Self {
        Self::with(ServiceOptions {
            providers: Arc::new(|kind, location| {
                if location.ends_with("slow") {
                    Some(Box::new(Slow(location.to_owned())))
                } else {
                    sources::provider(kind, location)
                }
            }),
            ..ServiceOptions::default()
        })
    }

    fn with(options: ServiceOptions) -> Self {
        let music = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let db = data.path().join("library.db");
        let (sender, events) = mpsc::channel();
        let sender = Mutex::new(sender);
        let sink: EventSink = Arc::new(move |event| {
            let _ = sender
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .send(event);
        });
        let service = LibraryService::spawn_with(&db, options, sink).unwrap();
        Self {
            music,
            _data: data,
            db,
            stale: service.handle(),
            service: Some(service),
            events,
        }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.music.path().join(relative)
    }

    /// Copies a fixture to `relative`.
    fn copy(&self, fixture: &str, relative: &str) {
        let to = self.path(relative);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(sap_fixtures::path(fixture), to).unwrap();
    }

    fn handle(&self) -> LibraryHandle {
        self.service.as_ref().unwrap().handle()
    }

    fn send(&self, command: LibraryCommand) {
        self.handle().send(command).unwrap();
    }

    fn add(&self, relative: &str, merge: bool) {
        self.send(LibraryCommand::AddSource {
            spec: SourceSpec::Folder(self.path(relative)),
            merge,
        });
    }

    /// The events up to and including the first that `done` accepts, described, without
    /// progress.
    fn until(&self, done: impl Fn(&str) -> bool) -> Vec<String> {
        let deadline = Instant::now() + TIMEOUT;
        let mut seen = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.events.recv_timeout(left) {
                Ok(event) => {
                    let text = describe(&event);
                    if text == "progress" {
                        continue;
                    }
                    let last = done(&text);
                    seen.push(text);
                    if last {
                        return seen;
                    }
                }
                Err(RecvTimeoutError::Timeout) => panic!("timed out after {seen:?}"),
                Err(RecvTimeoutError::Disconnected) => panic!("stopped after {seen:?}"),
            }
        }
    }

    /// The events up to the next `changed` that follows a finished scan.
    fn until_scanned(&self) -> Vec<String> {
        let finished = std::cell::Cell::new(false);
        self.until(|event| {
            let done = finished.get() && event == "changed";
            finished.set(finished.get() || event.starts_with("finished"));
            done
        })
    }

    /// Stops the service and returns the events it hadn't delivered yet.
    fn stop(&mut self) -> Vec<String> {
        drop(self.service.take());
        self.events
            .try_iter()
            .map(|event| describe(&event))
            .filter(|event| event != "progress")
            .collect()
    }

    /// The sources as `name priority tracks status`, in priority order, with paths relative
    /// to the music folder.
    fn sources(&self) -> Vec<String> {
        let root = format!("{}/", self.music.path().display());
        ReadConn::open(&self.db, Vec::new())
            .unwrap()
            .sources()
            .unwrap()
            .into_iter()
            .enumerate()
            .map(|(index, row)| {
                format!(
                    "{} {} {} {:?}",
                    row.name.replace(&root, ""),
                    index + 1,
                    row.track_count,
                    row.status
                )
            })
            .collect()
    }

    fn source_ids(&self) -> Vec<SourceId> {
        ReadConn::open(&self.db, Vec::new())
            .unwrap()
            .sources()
            .unwrap()
            .into_iter()
            .map(|row| row.id)
            .collect()
    }
}

/// An event in a few words.
fn describe(event: &LibraryEvent) -> String {
    match event {
        LibraryEvent::SourceAdded { source, merged } if merged.is_empty() => {
            format!("added {}", source.0)
        }
        LibraryEvent::SourceAdded { source, merged } => {
            let merged: Vec<i64> = merged.iter().map(|id| id.0).collect();
            format!("added {} merging {merged:?}", source.0)
        }
        LibraryEvent::AddRefused { reason, .. } => format!("refused: {reason}"),
        LibraryEvent::SourceRemoved(source) => format!("removed {}", source.0),
        LibraryEvent::ScanStarted { source, mode } => format!("started {} {mode:?}", source.0),
        LibraryEvent::ScanProgress { .. } | LibraryEvent::TagsProgress(_) => "progress".to_owned(),
        LibraryEvent::ScanFinished {
            source,
            result: Ok(report),
        } => format!(
            "finished {} +{} ~{} -{} ={}",
            source.0, report.added, report.updated, report.removed, report.unchanged
        ),
        LibraryEvent::ScanFinished {
            source,
            result: Err(error),
        } => format!("finished {}: {error}", source.0),
        LibraryEvent::Changed => "changed".to_owned(),
        LibraryEvent::PlaylistsAdded { playlists, new, .. } => {
            let ids: Vec<i64> = playlists.iter().map(|id| id.0).collect();
            format!("playlists {ids:?} ({new} new)")
        }
        LibraryEvent::Failed { error } => format!("failed: {error}"),
        LibraryEvent::TagsWritten(report) => {
            let failed: Vec<String> = report
                .failed
                .iter()
                .map(|failed| {
                    let name = failed.location.rsplit('/').next().unwrap_or_default();
                    format!("{name}: {}", failed.error)
                })
                .collect();
            format!("wrote {} failed {failed:?}", report.written)
        }
        LibraryEvent::Reread(report) => {
            let failed: Vec<String> = report
                .failed
                .iter()
                .map(|failed| {
                    let name = failed.location.rsplit('/').next().unwrap_or_default();
                    format!("{name}: {}", failed.error)
                })
                .collect();
            format!("reread {} failed {failed:?}", report.read)
        }
    }
}

/// A source whose listing waits until it's cancelled.
struct Slow(String);

impl SourceProvider for Slow {
    fn info(&self) -> SourceInfo {
        FolderSource::new(&self.0).info()
    }

    fn list(&self, cancel: &CancelToken) -> Result<Listing, SourceError> {
        let deadline = Instant::now() + TIMEOUT;
        while Instant::now() < deadline {
            cancel.check()?;
            thread::sleep(Duration::from_millis(5));
        }
        panic!("never cancelled");
    }

    fn read(&self, item: &Locator) -> Result<Track, SourceError> {
        FolderSource::new(&self.0).read(item)
    }
}

#[test]
fn adding_a_folder_scans_it() {
    let harness = Harness::new();
    harness.copy("audio/no-tags.flac", "Music/A/1.flac");
    harness.copy("audio/same-song.flac", "Music/B/1.flac");
    harness.add("Music", false);
    assert_eq!(
        harness.until_scanned(),
        [
            "added 1",
            "started 1 Incremental",
            "finished 1 +2 ~0 -0 =0",
            "changed"
        ]
    );
    assert_eq!(harness.sources(), ["Music 1 2 Ok"]);
}

#[test]
fn relative_paths_are_made_absolute() {
    let harness = Harness::new();
    fs::create_dir_all(harness.path("Music")).unwrap();
    let relative = pathdiff(&harness.path("Music"));
    harness.send(LibraryCommand::AddSource {
        spec: SourceSpec::Folder(relative),
        merge: false,
    });
    harness.until_scanned();
    assert_eq!(harness.sources(), ["Music 1 0 Ok"]);
}

/// `path` relative to the current directory.
fn pathdiff(path: &Path) -> PathBuf {
    let current = std::env::current_dir().unwrap();
    let ups = current.components().count() - 1;
    let mut relative: PathBuf = std::iter::repeat_n("..", ups).collect();
    relative.push(path.strip_prefix("/").unwrap());
    relative
}

#[test]
fn folders_that_overlap_a_source_are_refused() {
    let harness = Harness::new();
    harness.copy("audio/no-tags.flac", "Music/Jazz/1.flac");
    harness.add("Music/Jazz", false);
    harness.until_scanned();

    fs::write(harness.path("file.txt"), "").unwrap();
    for (path, refusal) in [
        ("missing", "it isn't a folder"),
        ("file.txt", "it isn't a folder"),
        ("Music/Jazz", "it's already a source"),
        ("Music/Jazz/../Jazz", "it's already a source"),
    ] {
        harness.add(path, false);
        assert_eq!(harness.until(|_| true), [format!("refused: {refusal}")]);
    }
    fs::create_dir_all(harness.path("Music/Jazz/Live")).unwrap();
    harness.add("Music/Jazz/Live", false);
    let covered = format!(
        "refused: it's already covered by {}",
        harness.path("Music/Jazz").display()
    );
    assert_eq!(harness.until(|_| true), [covered]);
    harness.add("Music", false);
    assert_eq!(
        harness.until(|_| true),
        ["refused: it contains 1 existing source, which would be merged into it"]
    );
    assert_eq!(harness.sources(), ["Music/Jazz 1 1 Ok"]);
}

#[test]
fn a_parent_folder_merges_the_sources_inside_it() {
    let harness = Harness::new();
    harness.copy("audio/no-tags.flac", "Music/A/1.flac");
    harness.copy("audio/same-song.flac", "Music/B/1.flac");
    harness.copy("audio/same-song-320.mp3", "Music/C/1.mp3");
    harness.add("Music/A", false);
    harness.until_scanned();
    harness.add("Music/B", false);
    harness.until_scanned();
    harness.add("Music", true);
    assert_eq!(
        harness.until_scanned(),
        [
            "added 3 merging [1, 2]",
            "changed",
            "started 3 Incremental",
            "finished 3 +1 ~0 -0 =2",
            "changed"
        ],
        "only the file outside them is read"
    );
    assert_eq!(harness.sources(), ["Music 1 3 Ok"]);
}

#[test]
fn sources_are_renamed_reordered_and_removed() {
    let harness = Harness::new();
    harness.copy("audio/no-tags.flac", "A/1.flac");
    harness.copy("audio/same-song.flac", "B/1.flac");
    harness.add("A", false);
    harness.until_scanned();
    harness.add("B", false);
    harness.until_scanned();
    let [a, b] = harness.source_ids()[..] else {
        panic!()
    };

    harness.send(LibraryCommand::RenameSource(a, "Mine".to_owned()));
    harness.send(LibraryCommand::ReorderSources(vec![b]));
    assert_eq!(harness.until(|_| true), ["changed"]);
    assert_eq!(harness.until(|_| true), ["changed"]);
    assert_eq!(harness.sources(), ["B 1 1 Ok", "Mine 2 1 Ok"]);

    harness.send(LibraryCommand::RemoveSource(b));
    assert_eq!(
        harness.until(|event| event == "changed"),
        ["removed 2", "changed"]
    );
    assert_eq!(harness.sources(), ["Mine 1 1 Ok"]);
    assert!(harness.path("B/1.flac").exists(), "files are never touched");
}

#[test]
fn rescanning_all_goes_in_priority_order() {
    let harness = Harness::new();
    harness.copy("audio/no-tags.flac", "A/1.flac");
    harness.copy("audio/same-song.flac", "B/1.flac");
    harness.add("A", false);
    harness.until_scanned();
    harness.add("B", false);
    harness.until_scanned();
    harness.send(LibraryCommand::ReorderSources(vec![SourceId(2)]));
    harness.until(|_| true);

    harness.send(LibraryCommand::Rescan {
        source: None,
        mode: ScanMode::Full,
    });
    let mut events = harness.until_scanned();
    events.extend(harness.until_scanned());
    assert_eq!(
        events,
        [
            "started 2 Full",
            "finished 2 +0 ~1 -0 =0",
            "changed",
            "started 1 Full",
            "finished 1 +0 ~1 -0 =0",
            "changed"
        ]
    );
    harness.send(LibraryCommand::Rescan {
        source: Some(SourceId(1)),
        mode: ScanMode::Incremental,
    });
    assert_eq!(
        harness.until_scanned(),
        ["started 1 Incremental", "finished 1 +0 ~0 -0 =1", "changed"]
    );
}

#[test]
fn commands_dont_wait_for_a_scan_and_cancel_stops_the_queue() {
    let mut harness = Harness::with_slow_sources();
    fs::create_dir_all(harness.path("slow")).unwrap();
    harness.copy("audio/no-tags.flac", "Fast/1.flac");
    harness.add("slow", false);
    assert_eq!(
        harness.until(|event| event.starts_with("started")),
        ["added 1", "started 1 Incremental"]
    );
    harness.add("Fast", false);
    harness.send(LibraryCommand::RenameSource(SourceId(1), "Slow".to_owned()));
    assert_eq!(
        harness.until(|event| event == "changed"),
        ["added 2", "changed"],
        "added and renamed while the scan runs"
    );

    harness.handle().cancel().unwrap();
    assert_eq!(
        harness.until(|event| event == "changed"),
        ["finished 1: the scan was cancelled", "changed"]
    );
    let rest = harness.stop();
    assert!(
        !rest.iter().any(|event| event.starts_with("started")),
        "the queued scan was cancelled too: {rest:?}"
    );
    assert_eq!(
        harness.sources(),
        ["Slow 1 0 Ok", "Fast 2 0 Ok"],
        "a cancelled scan restores the status"
    );
}

#[test]
fn removing_a_source_cancels_its_scan() {
    let mut harness = Harness::with_slow_sources();
    fs::create_dir_all(harness.path("slow")).unwrap();
    harness.add("slow", false);
    harness.until(|event| event.starts_with("started"));
    harness.send(LibraryCommand::RemoveSource(SourceId(1)));
    let mut events = harness.until(|event| event.starts_with("removed"));
    events.extend(harness.stop());
    events.sort();
    assert_eq!(
        events,
        [
            "changed",
            "changed",
            "finished 1: the scan was cancelled",
            "removed 1",
        ],
        "the scan's and the removal's"
    );
    assert_eq!(harness.sources(), Vec::<String>::new());
}

#[test]
fn stopping_the_service_cancels_the_running_scan() {
    let mut harness = Harness::with_slow_sources();
    fs::create_dir_all(harness.path("slow")).unwrap();
    harness.add("slow", false);
    harness.until(|event| event.starts_with("started"));
    let started = Instant::now();
    assert_eq!(
        harness.stop(),
        ["finished 1: the scan was cancelled", "changed"]
    );
    assert!(started.elapsed() < TIMEOUT / 2);
    assert_eq!(
        harness.handle_after_stop(),
        Err(Stopped),
        "a handle outliving the service"
    );
}

impl Harness {
    fn handle_after_stop(&self) -> Result<(), Stopped> {
        self.stale.send(LibraryCommand::Cancel)
    }
}

#[test]
fn an_unreachable_source_is_missing_and_keeps_its_tracks() {
    let harness = Harness::new();
    harness.copy("audio/no-tags.flac", "Music/1.flac");
    harness.add("Music", false);
    harness.until_scanned();
    fs::rename(harness.path("Music"), harness.path("Unmounted")).unwrap();
    harness.send(LibraryCommand::Rescan {
        source: None,
        mode: ScanMode::Incremental,
    });
    let events = harness.until_scanned();
    assert!(events[1].contains("isn't available"), "{events:?}");
    assert_eq!(harness.sources(), ["Music 1 1 Missing"]);
}

#[test]
fn a_source_kind_this_sap_doesnt_know_is_reported() {
    let harness = Harness::new();
    let mut db = LibraryDb::open(&harness.db).unwrap();
    let write = db.write().unwrap();
    write
        .add_source("dlna", "Living room", "upnp://server", SystemTime::now())
        .unwrap();
    write.commit().unwrap();
    harness.send(LibraryCommand::Rescan {
        source: None,
        mode: ScanMode::Incremental,
    });
    let events = harness.until_scanned();
    assert_eq!(events[1], "finished 1: upnp://server isn't available");
    let row = ReadConn::open(&harness.db, Vec::new())
        .unwrap()
        .sources()
        .unwrap();
    assert_eq!(row[0].status, SourceStatus::Ok, "never scanned");
}

#[test]
#[ignore = "needs the sample library (cargo xtask sample-library)"]
fn the_sample_library_scans_through_the_service() {
    let harness = Harness::new();
    let music = sap_fixtures::testdata_dir().join("music");
    let audio = walk_count(&music, "m4a");
    harness.send(LibraryCommand::AddSource {
        spec: SourceSpec::Folder(music),
        merge: false,
    });
    let events = harness.until_scanned();
    assert_eq!(
        events[2],
        format!("finished 1 +{audio} ~0 -0 =0"),
        "{events:?}"
    );
    harness.send(LibraryCommand::Rescan {
        source: None,
        mode: ScanMode::Incremental,
    });
    assert_eq!(
        harness.until_scanned()[1],
        format!("finished 1 +0 ~0 -0 ={audio}")
    );
}

/// The files under `dir` with `extension`.
fn walk_count(dir: &Path, extension: &str) -> usize {
    fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .map(|path| {
            if path.is_dir() {
                walk_count(&path, extension)
            } else {
                usize::from(path.extension().is_some_and(|ext| ext == extension))
            }
        })
        .sum()
}

#[test]
fn a_scan_interrupted_by_a_killed_sap_is_reset() {
    let data = tempfile::tempdir().unwrap();
    let db = data.path().join("library.db");
    let mut conn = LibraryDb::open(&db).unwrap();
    let write = conn.write().unwrap();
    let source = write
        .add_source("folder", "Music", "/music", SystemTime::now())
        .unwrap();
    write.set_status(source, SourceStatus::Scanning).unwrap();
    write.commit().unwrap();
    let _service = LibraryService::spawn(&db, Arc::new(|_| {})).unwrap();
    let rows = ReadConn::open(&db, Vec::new()).unwrap().sources().unwrap();
    assert_eq!(rows[0].status, SourceStatus::Ok);
}

#[test]
fn remembering_a_filter_writes_its_history_without_a_change() {
    let harness = Harness::new();
    harness.send(LibraryCommand::RememberFilter("rush".to_owned()));
    harness.send(LibraryCommand::RememberFilter("year>1970".to_owned()));
    // Something that does say it changed the library, to know the filters were written.
    harness.send(LibraryCommand::RenameSource(SourceId(1), "x".to_owned()));
    assert_eq!(harness.until(|_| true), ["changed"], "nothing before it");
    let reader = ReadConn::open(&harness.db, Vec::new()).unwrap();
    assert_eq!(reader.filter_history().unwrap(), ["year>1970", "rush"]);
}

#[test]
fn playlists_are_added_from_a_file_or_a_folder_once_and_followed_and_removed() {
    let harness = Harness::new();
    let dir = harness.music.path().join("Playlists");
    fs::create_dir_all(dir.join("Old/.hidden")).unwrap();
    for name in [
        "b.m3u8",
        "Old/a.M3U",
        "Old/.hidden/x.m3u",
        ".dot.m3u",
        "notes.txt",
    ] {
        fs::write(dir.join(name), "#EXTM3U\n").unwrap();
    }
    let reader = ReadConn::open(&harness.db, Vec::new()).unwrap();
    let paths = || -> Vec<Option<PathBuf>> {
        reader
            .playlists()
            .unwrap()
            .into_iter()
            .map(|row| row.path)
            .collect()
    };
    let is_added = |text: &str| text.starts_with("playlists");

    harness.send(LibraryCommand::AddPlaylists(dir.join("b.m3u8")));
    assert_eq!(
        harness.until(is_added),
        ["changed", "playlists [1] (1 new)"]
    );
    harness.send(LibraryCommand::AddPlaylists(dir.clone()));
    assert_eq!(
        harness.until(is_added),
        ["changed", "playlists [1, 2] (1 new)"],
        "in natural order by path, the one listed skipped"
    );
    assert_eq!(
        paths(),
        [Some(dir.join("b.m3u8")), Some(dir.join("Old/a.M3U"))],
        "hidden files and folders, and other files, are left out"
    );
    harness.send(LibraryCommand::AddPlaylists(dir.clone()));
    assert_eq!(
        harness.until(is_added),
        ["playlists [1, 2] (0 new)"],
        "nothing changed"
    );

    let renamed = dir.join("c.m3u8");
    harness.send(LibraryCommand::MovePlaylist {
        playlist: PlaylistId(1),
        path: renamed.clone(),
    });
    assert_eq!(harness.until(|_| true), ["changed"]);
    assert_eq!(paths(), [Some(renamed), Some(dir.join("Old/a.M3U"))]);

    harness.send(LibraryCommand::RemovePlaylist(PlaylistId(1)));
    harness.send(LibraryCommand::RemovePlaylist(PlaylistId(2)));
    assert_eq!(harness.until(|_| true), ["changed"]);
    assert_eq!(harness.until(|_| true), ["changed"]);
    assert_eq!(paths(), []);
    assert!(dir.join("b.m3u8").is_file(), "files stay");
}

#[test]
fn a_folder_adds_both_kinds_of_playlist_each_as_its_kind() {
    let harness = Harness::new();
    let dir = harness.music.path().join("Playlists");
    fs::create_dir_all(&dir).unwrap();
    for name in ["Mix.m3u8", "Rock.FLT", "Rock.flt.bak"] {
        fs::write(dir.join(name), "").unwrap();
    }
    harness.send(LibraryCommand::AddPlaylists(dir.clone()));
    assert_eq!(
        harness.until(|text| text.starts_with("playlists")),
        ["changed", "playlists [1, 2] (2 new)"]
    );
    let rows: Vec<(String, Option<PathBuf>)> = ReadConn::open(&harness.db, Vec::new())
        .unwrap()
        .playlists()
        .unwrap()
        .into_iter()
        .map(|row| (row.kind, row.path))
        .collect();
    assert_eq!(
        rows,
        [
            ("m3u".to_owned(), Some(dir.join("Mix.m3u8"))),
            ("filter".to_owned(), Some(dir.join("Rock.FLT"))),
        ]
    );
}
