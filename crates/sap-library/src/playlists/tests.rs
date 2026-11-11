// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::time::Duration;

use sap_core::model::{AudioProperties, BitrateMode, Codec, SourceId, TrackId};
use tempfile::TempDir;

use super::*;
use crate::fixture::{LibraryFixture, TrackBuilder, track};

/// A library of `Library/` on disk, and a playlist directory, `Music/Playlists/`, that doesn't
/// exist yet: `../../Library/` from it.
struct Setup {
    root: TempDir,
    library: LibraryFixture,
    source: SourceId,
}

impl Setup {
    fn new() -> Self {
        let root = TempDir::new().unwrap();
        let mut library = LibraryFixture::new();
        let music = root.path().join("Library");
        let source = library.source("Music", &music.display().to_string());
        Self {
            root,
            library,
            source,
        }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.path().join("Library").join(relative)
    }

    /// The playlist directory.
    fn dir(&self) -> PathBuf {
        self.root.path().join("Music").join("Playlists")
    }

    fn store(&self, upgrade: bool, paths: PathStyle) -> PlaylistStore {
        PlaylistStore::new(
            self.library.reader(),
            PlaylistSettings {
                dir: self.dir(),
                paths,
                upgrade,
            },
        )
    }

    fn relative(&self) -> PlaylistStore {
        self.store(true, PathStyle::Relative)
    }

    /// An empty file at `relative`: enough for a library track that's there.
    fn file(&self, relative: &str) -> PathBuf {
        let path = self.path(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"").unwrap();
        path
    }

    /// Adds a library track at `relative`, whose file is there unless `gone`.
    fn add(&mut self, relative: &str, title: &str, seconds: u64, gone: bool) -> TrackId {
        let path = if gone {
            self.path(relative)
        } else {
            self.file(relative)
        };
        let source = self.source;
        self.library.add(
            source,
            track(path.to_str().unwrap())
                .artist("Rush")
                .album("Moving Pictures")
                .title(title)
                .seconds(seconds),
        )
    }

    /// Writes a playlist into the playlist directory.
    fn playlist(&self, file_name: &str, text: &str) -> PathBuf {
        fs::create_dir_all(self.dir()).unwrap();
        let path = self.dir().join(file_name);
        fs::write(&path, text).unwrap();
        path
    }
}

fn names(list: &[PlaylistInfo]) -> Vec<&str> {
    list.iter().map(|info| info.name.as_str()).collect()
}

#[test]
fn the_directory_lists_its_playlists_in_natural_order() {
    let setup = Setup::new();
    assert_eq!(setup.relative().list().unwrap(), [], "no directory yet");
    for name in [
        "b.m3u8",
        "a.M3U",
        "10 x.m3u8",
        "2 x.m3u8",
        ".hidden.m3u8",
        "notes.txt",
    ] {
        setup.playlist(name, "#EXTM3U\n");
    }
    fs::create_dir_all(setup.dir().join("old.m3u")).unwrap();
    let list = setup.relative().list().unwrap();
    assert_eq!(names(&list), ["2 x", "10 x", "a", "b"]);
    assert!(
        list.iter()
            .all(|info| !info.external && info.modified.is_some())
    );
}

#[test]
fn a_playlist_counts_its_tracks_what_is_missing_and_its_length() {
    let mut setup = Setup::new();
    let tom = setup.add("Rush/01 Tom Sawyer.flac", "Tom Sawyer", 276, false);
    setup.add("Rush/02 Red Barchetta.flac", "Red Barchetta", 368, true);
    let barchetta = setup.path("Rush/02 Red Barchetta.flac");
    let path = setup.playlist(
        "Rush.m3u8",
        &format!(
            "#EXTM3U\n\
             ../../Library/Rush/01 Tom Sawyer.flac\n\
             {}\n\
             #EXTINF:20,Someone - Elsewhere\n\
             /nowhere/elsewhere.flac\n\
             #EXTINF:-1,Radio\n\
             http://example.com/stream\n",
            barchetta.display()
        ),
    );
    let store = setup.relative();
    let entries = store.entries(&path).unwrap();
    let shown: Vec<(&str, Option<&str>, bool)> = entries
        .iter()
        .map(|entry| (entry.title.as_str(), entry.artist.as_deref(), entry.missing))
        .collect();
    assert_eq!(
        shown,
        [
            ("Tom Sawyer", Some("Rush"), false),
            ("Red Barchetta", Some("Rush"), true),
            ("Someone - Elsewhere", None, true),
            ("Radio", None, true),
        ]
    );
    assert_eq!(entries[0].track, Some(tom));
    let info = &store.list().unwrap()[0];
    assert_eq!((info.tracks, info.missing), (4, 3));
    assert_eq!(info.duration, Duration::from_secs(276 + 368 + 20));
    assert_eq!(info.problem, None);
}

fn flac() -> AudioProperties {
    AudioProperties {
        bit_depth: Some(16),
        sample_rate: Some(44_100),
        bitrate_kbps: Some(900),
        ..AudioProperties::new(Codec::Flac)
    }
}

fn mp3() -> AudioProperties {
    AudioProperties {
        bitrate_kbps: Some(128),
        bitrate_mode: BitrateMode::Constant,
        sample_rate: Some(44_100),
        ..AudioProperties::new(Codec::Mp3)
    }
}

fn copy(path: &Path, audio: AudioProperties) -> TrackBuilder {
    track(path.to_str().unwrap())
        .artist("Pink Floyd")
        .album("Animals")
        .title("Dogs")
        .number(2)
        .seconds(60)
        .audio(audio)
}

#[test]
fn an_alternate_plays_the_preferred_copy_when_upgrading() {
    let mut setup = Setup::new();
    let (lossless, lossy) = (setup.file("flac/Dogs.flac"), setup.file("mp3/Dogs.mp3"));
    let source = setup.source;
    let best = setup.library.add(source, copy(&lossless, flac()));
    let hidden = setup.library.add(source, copy(&lossy, mp3()));
    let path = setup.playlist("Dogs.m3u8", &format!("{}\n", lossy.display()));

    let upgrading = setup.relative();
    assert_eq!(upgrading.entries(&path).unwrap()[0].track, Some(best));
    let tracks = upgrading.tracks(&path).unwrap();
    assert_eq!(tracks[0].as_ref().unwrap().locator, Locator::File(lossless));

    let as_written = setup.store(false, PathStyle::Relative);
    assert_eq!(as_written.entries(&path).unwrap()[0].track, Some(hidden));
    assert_eq!(
        as_written.tracks(&path).unwrap()[0]
            .as_ref()
            .unwrap()
            .locator,
        Locator::File(lossy)
    );
}

#[test]
fn files_outside_the_library_are_read_and_gone_ones_are_kept() {
    let setup = Setup::new();
    let outside = setup.path("elsewhere/song.flac");
    fs::create_dir_all(outside.parent().unwrap()).unwrap();
    fs::copy(sap_fixtures::path("audio/same-song.flac"), &outside).unwrap();
    let path = setup.playlist(
        "Mixed.m3u",
        &format!(
            "{}\n#EXTINF:42,Gone - Song\n/nowhere/gone.flac\nhttp://example.com/stream\n",
            outside.display()
        ),
    );
    let store = setup.relative();
    let entries = store.entries(&path).unwrap();
    assert_eq!(
        entries[0].title, "song.flac",
        "the preview doesn't read tags"
    );
    assert_eq!((entries[0].track, entries[0].missing), (None, false));

    let tracks = store.tracks(&path).unwrap();
    assert!(tracks[2].is_none(), "the stream can't be queued");
    let tracks: Vec<Track> = tracks.into_iter().flatten().collect();
    let read = TagReader::new().read(&outside).unwrap();
    assert_eq!((tracks[0].id, &tracks[0].title), (None, &read.title));
    assert!(tracks[0].title.is_some(), "its tags were read");
    assert_eq!(
        tracks[1].locator,
        Locator::File("/nowhere/gone.flac".into())
    );
    assert_eq!(tracks[1].title.as_deref(), Some("Gone - Song"));
    assert_eq!(tracks[1].duration, Some(Duration::from_secs(42)));
}

#[test]
fn saving_writes_extended_m3u_and_reads_back() {
    let mut setup = Setup::new();
    let tom = setup.add("Rush/01 Tom Sawyer.flac", "Tom Sawyer", 276, false);
    let limelight = setup.add("Rush/03 Limelight.flac", "Limelight", 259, false);
    let store = setup.relative();
    let tracks = store
        .library
        .tracks(&TrackSet::Tracks(vec![tom, limelight]), &Browse::default())
        .unwrap();

    let path = store.save_new(" Road Trip ", &tracks).unwrap();
    assert_eq!(
        path,
        setup.dir().join("Road Trip.m3u8"),
        "the directory is made"
    );
    let text = fs::read_to_string(&path).unwrap();
    assert_eq!(
        text,
        "#EXTM3U\n#EXTINF:276,Rush - Tom Sawyer\n../../Library/Rush/01 Tom Sawyer.flac\n\
         #EXTINF:259,Rush - Limelight\n../../Library/Rush/03 Limelight.flac\n"
    );
    let ids: Vec<_> = store
        .tracks(&path)
        .unwrap()
        .iter()
        .flatten()
        .map(|t| t.id)
        .collect();
    assert_eq!(ids, [Some(tom), Some(limelight)]);
    assert!(
        fs::read_dir(setup.dir()).unwrap().all(|entry| !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(".tmp")),
        "no temporary file is left"
    );

    let absolute = setup.store(true, PathStyle::Absolute);
    let path = absolute.save_new("Absolute", &tracks[..1]).unwrap();
    let text = fs::read_to_string(path).unwrap();
    let tom = setup.path("Rush/01 Tom Sawyer.flac");
    assert!(text.ends_with(&format!("\n{}\n", tom.display())), "{text}");
}

#[test]
fn a_new_playlist_needs_a_free_name_that_can_be_a_file() {
    let setup = Setup::new();
    setup.playlist("Running.m3u", "#EXTM3U\n");
    let store = setup.relative();
    assert!(matches!(
        store.save_new("Running", &[]),
        Err(PlaylistError::Exists(name)) if name == "Running"
    ));
    for bad in ["", "  ", ".hidden", "a/b"] {
        assert!(
            matches!(store.save_new(bad, &[]), Err(PlaylistError::BadName(_))),
            "{bad:?}"
        );
    }
    assert!(store.save_new("Running 2", &[]).is_ok());
}

#[test]
fn replace_and_append_keep_the_file_and_its_old_entries_as_asked() {
    let mut setup = Setup::new();
    let tom = setup.add("Rush/01 Tom Sawyer.flac", "Tom Sawyer", 276, false);
    let limelight = setup.add("Rush/03 Limelight.flac", "Limelight", 259, false);
    let store = setup.relative();
    let tracks = |ids: Vec<TrackId>| {
        store
            .library
            .tracks(&TrackSet::Tracks(ids), &Browse::default())
            .unwrap()
    };
    // A legacy playlist with an entry sap doesn't know.
    let path = setup.playlist("Old.m3u", "/nowhere/old.mp3\n");
    store.append(&path, &tracks(vec![tom])).unwrap();
    let entries = store.entries(&path).unwrap();
    let titles: Vec<&str> = entries.iter().map(|entry| entry.title.as_str()).collect();
    assert_eq!(titles, ["old.mp3", "Tom Sawyer"]);

    store.replace(&path, &tracks(vec![limelight])).unwrap();
    let ids: Vec<_> = store
        .tracks(&path)
        .unwrap()
        .iter()
        .flatten()
        .map(|t| t.id)
        .collect();
    assert_eq!(ids, [Some(limelight)]);
    assert_eq!(names(&store.list().unwrap()), ["Old"], "the same file");
}

#[test]
fn rename_and_delete() {
    let setup = Setup::new();
    let path = setup.playlist("Running.m3u", "#EXTM3U\n");
    setup.playlist("Driving.m3u8", "#EXTM3U\n");
    let store = setup.relative();
    assert!(matches!(
        store.rename(&path, "Driving"),
        Err(PlaylistError::Exists(_))
    ));
    assert!(matches!(
        store.rename(&path, "a/b"),
        Err(PlaylistError::BadName(_))
    ));
    assert_eq!(
        store.rename(&path, "Running").unwrap(),
        path,
        "its own name"
    );
    let renamed = store.rename(&path, "Jogging").unwrap();
    assert_eq!(
        renamed,
        setup.dir().join("Jogging.m3u"),
        "the extension is kept"
    );
    assert_eq!(names(&store.list().unwrap()), ["Driving", "Jogging"]);
    store.delete(&renamed).unwrap();
    assert_eq!(names(&store.list().unwrap()), ["Driving"]);
}

#[test]
fn external_playlists_follow_the_directory_and_say_when_they_are_gone() {
    let mut setup = Setup::new();
    let own = setup.playlist("Mine.m3u8", "#EXTM3U\n");
    let elsewhere = setup.root.path().join("Downloads");
    fs::create_dir_all(&elsewhere).unwrap();
    let party = elsewhere.join("party-mix.m3u");
    fs::write(&party, "/nowhere/a.mp3\n/nowhere/b.mp3\n").unwrap();
    let gone = elsewhere.join("gone.m3u");
    let write = setup.library.write();
    for path in [&party, &gone, &own] {
        write.register_playlist(path, SystemTime::now()).unwrap();
    }
    write.commit().unwrap();

    let list = setup.relative().list().unwrap();
    assert_eq!(
        names(&list),
        ["Mine", "gone", "party-mix"],
        "Mine isn't listed twice"
    );
    assert!(!list[0].external && list[1].external && list[2].external);
    assert_eq!(list[1].problem.as_deref(), Some("not found"));
    assert_eq!((list[2].tracks, list[2].missing), (2, 2));

    let write = setup.library.write();
    write.forget_playlist(&gone).unwrap();
    write.commit().unwrap();
    assert_eq!(
        names(&setup.relative().list().unwrap()),
        ["Mine", "party-mix"]
    );
}

#[test]
fn a_changed_playlist_is_read_again() {
    let setup = Setup::new();
    let path = setup.playlist("Changing.m3u8", "/nowhere/a.mp3\n");
    let store = setup.relative();
    assert_eq!(store.entries(&path).unwrap().len(), 1);
    fs::write(&path, "/nowhere/a.mp3\n/nowhere/b.mp3\n").unwrap();
    assert_eq!(store.entries(&path).unwrap().len(), 2);
}
