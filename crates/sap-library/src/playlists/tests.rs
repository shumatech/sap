// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::time::Duration;

use sap_core::model::{AudioProperties, BitrateMode, Codec, SourceId, TrackId};
use sap_core::ports::LibraryRead as _;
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
                all_copies: false,
            },
        )
    }

    fn relative(&self) -> PlaylistStore {
        self.store(true, PathStyle::Relative)
    }

    /// A store whose filter playlists match every copy (`library.duplicates = "all"`).
    fn all_copies(&self) -> PlaylistStore {
        PlaylistStore::new(
            self.library.reader(),
            PlaylistSettings {
                dir: self.dir(),
                paths: PathStyle::Relative,
                upgrade: true,
                all_copies: true,
            },
        )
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

    /// Writes a playlist file into the playlist directory, without listing it.
    fn write(&self, file_name: &str, text: &str) -> PathBuf {
        fs::create_dir_all(self.dir()).unwrap();
        let path = self.dir().join(file_name);
        fs::write(&path, text).unwrap();
        path
    }

    /// Lists the playlist file at `path`, as `LibraryCommand::AddPlaylist` does.
    fn list(&mut self, path: &Path) -> PlaylistId {
        let write = self.library.write();
        let (id, _) = write.add_playlist_file(path, SystemTime::now()).unwrap();
        write.commit().unwrap();
        id
    }

    /// Writes a playlist into the playlist directory and lists it.
    fn playlist(&mut self, file_name: &str, text: &str) -> (PathBuf, PlaylistId) {
        let path = self.write(file_name, text);
        let id = self.list(&path);
        (path, id)
    }
}

fn names(list: &[PlaylistInfo]) -> Vec<&str> {
    list.iter().map(|info| info.name.as_str()).collect()
}

#[test]
fn the_library_lists_its_playlists_wherever_they_are_in_natural_order() {
    let mut setup = Setup::new();
    assert_eq!(setup.relative().list().unwrap(), [], "none yet");
    setup.write("unlisted.m3u8", "#EXTM3U\n");
    let elsewhere = setup.root.path().join("Downloads");
    fs::create_dir_all(&elsewhere).unwrap();
    let party = elsewhere.join("party-mix.m3u");
    fs::write(&party, "/nowhere/a.mp3\n/nowhere/b.mp3\n").unwrap();
    for name in ["b.m3u8", "a.M3U", "10 x.m3u8", "2 x.m3u8"] {
        setup.playlist(name, "#EXTM3U\n");
    }
    let party_id = setup.list(&party);
    let gone = setup.list(&elsewhere.join("gone.m3u"));
    assert_eq!(setup.list(&party), party_id, "listed once");

    let list = setup.relative().list().unwrap();
    assert_eq!(
        names(&list),
        ["2 x", "10 x", "a", "b", "gone", "party-mix"],
        "a file in the directory is listed only once it's added"
    );
    assert!(
        list[..4]
            .iter()
            .all(|info| !info.elsewhere && info.modified.is_some())
    );
    assert!(list[4].elsewhere && list[5].elsewhere);
    assert_eq!(list[4].problem.as_deref(), Some("not found"));
    assert_eq!(list[5].file.as_deref(), Some(party.as_path()));
    assert_eq!(
        (list[5].id, list[5].tracks, list[5].missing),
        (party_id, 2, 2)
    );

    let write = setup.library.write();
    write.remove_playlist(gone).unwrap();
    write.remove_playlist(party_id).unwrap();
    write.commit().unwrap();
    assert_eq!(setup.relative().list().unwrap().len(), 4);
    assert!(party.is_file(), "taken off the list, its file stays");
}

#[test]
fn a_kind_of_playlist_sap_does_not_know_is_listed_with_why() {
    let setup = Setup::new();
    setup
        .library
        .db()
        .conn()
        .execute(
            "INSERT INTO playlists (kind, name, added_at) VALUES ('smart', 'Rush', 0)",
            [],
        )
        .unwrap();
    let store = setup.relative();
    let list = store.list().unwrap();
    assert_eq!(names(&list), ["Rush"]);
    assert_eq!(
        list[0].problem.as_deref(),
        Some("a kind of playlist sap doesn't know (smart)")
    );
    assert!(store.entries(list[0].id).is_err());
    assert!(store.tracks(PlaylistId(99)).is_err(), "not listed");
}

#[test]
fn a_playlist_counts_its_tracks_what_is_missing_and_its_length() {
    let mut setup = Setup::new();
    let tom = setup.add("Rush/01 Tom Sawyer.flac", "Tom Sawyer", 276, false);
    setup.add("Rush/02 Red Barchetta.flac", "Red Barchetta", 368, true);
    let barchetta = setup.path("Rush/02 Red Barchetta.flac");
    let (_, id) = setup.playlist(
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
    let entries = store.entries(id).unwrap();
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
    let (_, id) = setup.playlist("Dogs.m3u8", &format!("{}\n", lossy.display()));

    let upgrading = setup.relative();
    assert_eq!(upgrading.entries(id).unwrap()[0].track, Some(best));
    let tracks = upgrading.tracks(id).unwrap().tracks;
    assert_eq!(tracks[0].as_ref().unwrap().locator, Locator::File(lossless));

    let as_written = setup.store(false, PathStyle::Relative);
    assert_eq!(as_written.entries(id).unwrap()[0].track, Some(hidden));
    assert_eq!(
        as_written.tracks(id).unwrap().tracks[0]
            .as_ref()
            .unwrap()
            .locator,
        Locator::File(lossy)
    );
}

#[test]
fn files_outside_the_library_are_read_and_gone_ones_are_kept() {
    let mut setup = Setup::new();
    let outside = setup.path("elsewhere/song.flac");
    fs::create_dir_all(outside.parent().unwrap()).unwrap();
    fs::copy(sap_fixtures::path("audio/same-song.flac"), &outside).unwrap();
    let (_, id) = setup.playlist(
        "Mixed.m3u",
        &format!(
            "{}\n#EXTINF:42,Gone - Song\n/nowhere/gone.flac\nhttp://example.com/stream\n",
            outside.display()
        ),
    );
    let store = setup.relative();
    let entries = store.entries(id).unwrap();
    assert_eq!(
        entries[0].title, "song.flac",
        "the preview doesn't read tags"
    );
    assert_eq!((entries[0].track, entries[0].missing), (None, false));

    let tracks = store.tracks(id).unwrap().tracks;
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
    assert_eq!(store.list().unwrap(), [], "listed only once it's added");
    let text = fs::read_to_string(&path).unwrap();
    assert_eq!(
        text,
        "#EXTM3U\n#EXTINF:276,Rush - Tom Sawyer\n../../Library/Rush/01 Tom Sawyer.flac\n\
         #EXTINF:259,Rush - Limelight\n../../Library/Rush/03 Limelight.flac\n"
    );
    let id = setup.list(&path);
    let ids: Vec<_> = store
        .tracks(id)
        .unwrap()
        .tracks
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
    setup.write("Running.m3u", "#EXTM3U\n");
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
    let (path, id) = setup.playlist("Old.m3u", "/nowhere/old.mp3\n");
    store.append(&path, &tracks(vec![tom])).unwrap();
    let entries = store.entries(id).unwrap();
    let titles: Vec<&str> = entries.iter().map(|entry| entry.title.as_str()).collect();
    assert_eq!(titles, ["old.mp3", "Tom Sawyer"]);

    store.replace(&path, &tracks(vec![limelight])).unwrap();
    let ids: Vec<_> = store
        .tracks(id)
        .unwrap()
        .tracks
        .iter()
        .flatten()
        .map(|t| t.id)
        .collect();
    assert_eq!(ids, [Some(limelight)]);
    assert_eq!(names(&store.list().unwrap()), ["Old"], "the same file");
}

#[test]
fn rename_keeps_the_extension_and_refuses_a_taken_name() {
    let setup = Setup::new();
    let path = setup.write("Running.m3u", "#EXTM3U\n");
    setup.write("Driving.m3u8", "#EXTM3U\n");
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
    assert!(renamed.is_file() && !path.exists());
}

#[test]
fn a_changed_playlist_is_read_again() {
    let mut setup = Setup::new();
    let (path, id) = setup.playlist("Changing.m3u8", "/nowhere/a.mp3\n");
    let store = setup.relative();
    assert_eq!(store.entries(id).unwrap().len(), 1);
    fs::write(&path, "/nowhere/a.mp3\n/nowhere/b.mp3\n").unwrap();
    assert_eq!(store.entries(id).unwrap().len(), 2);
}

#[test]
fn file_named_finds_what_a_new_playlist_would_be_saved_over() {
    let setup = Setup::new();
    let store = setup.relative();
    assert_eq!(
        store.file_named("Running", PlaylistKind::M3u),
        None,
        "no directory yet"
    );
    let old = setup.write("Old.m3u", "#EXTM3U\n");
    let new = setup.write("Running.m3u8", "#EXTM3U\n");
    assert_eq!(
        store.file_named(" Running ", PlaylistKind::M3u),
        Some(new),
        "listed or not"
    );
    assert_eq!(
        store.file_named("Old", PlaylistKind::M3u),
        Some(old),
        "either extension"
    );
    assert_eq!(
        store.file_named("a/b", PlaylistKind::M3u),
        None,
        "not a name"
    );
}

const SEVENTIES: &str = "# sap filter playlist: one Library filter a line\n\
                         genre=rock year=1970..1979\n\
                         \n\
                         artist==\"Pink Floyd\"\n";

#[test]
fn a_filter_playlist_is_listed_with_its_filters_beside_an_m3u_of_its_name() {
    let mut setup = Setup::new();
    let (path, filters) = setup.playlist("Seventies Rock.flt", SEVENTIES);
    let (_, m3u) = setup.playlist("Seventies Rock.m3u8", "/nowhere/a.mp3\n");
    let gone = setup.list(&setup.dir().join("Gone.FLT"));
    let store = setup.relative();
    let list = store.list().unwrap();
    assert_eq!(names(&list), ["Gone", "Seventies Rock", "Seventies Rock"]);
    let [gone_info, filter_info, m3u_info] = &list[..] else {
        panic!("{list:?}");
    };
    assert_eq!(
        (gone_info.id, gone_info.kind, gone_info.problem.as_deref()),
        (gone, PlaylistKind::Filter, Some("not found"))
    );
    assert_eq!(
        (filter_info.id, filter_info.kind),
        (filters, PlaylistKind::Filter)
    );
    assert_eq!(filter_info.file.as_deref(), Some(path.as_path()));
    assert_eq!(
        filter_info.filters, 2,
        "comments and blank lines aren't filters"
    );
    assert_eq!(filter_info.tracks, 0, "nothing in the library matches");
    assert!(filter_info.modified.is_some() && filter_info.problem.is_none());
    assert_eq!((m3u_info.id, m3u_info.kind), (m3u, PlaylistKind::M3u));
    assert_eq!((m3u_info.filters, m3u_info.tracks), (0, 1));

    assert_eq!(store.entries(filters).unwrap(), []);

    fs::write(&path, format!("{SEVENTIES}album=\"dark side\"\n")).unwrap();
    let list = store.list().unwrap();
    assert_eq!(list[1].filters, 3, "a changed file is read again");
}

#[test]
fn tracks_are_never_saved_to_a_filter_playlist() {
    let mut setup = Setup::new();
    let id = setup.add("Rush/01.flac", "Tom Sawyer", 276, false);
    let (path, _) = setup.playlist("Seventies Rock.flt", SEVENTIES);
    let store = setup.relative();
    let tracks = setup
        .library
        .reader()
        .tracks(&TrackSet::Tracks(vec![id]), &Browse::default())
        .unwrap();
    assert!(matches!(
        store.replace(&path, &tracks),
        Err(PlaylistError::NotM3u(name)) if name == "Seventies Rock"
    ));
    assert!(matches!(
        store.append(&path, &tracks),
        Err(PlaylistError::NotM3u(_))
    ));
    assert_eq!(fs::read_to_string(&path).unwrap(), SEVENTIES, "untouched");
}

#[test]
fn renaming_a_filter_playlist_keeps_flt_and_only_its_kind_takes_a_name() {
    let setup = Setup::new();
    let mix = setup.write("Mix.flt", SEVENTIES);
    let pop = setup.write("Pop.flt", SEVENTIES);
    setup.write("Rock.m3u8", "#EXTM3U\n");
    let store = setup.relative();
    let rock = store.rename(&mix, "Rock").unwrap();
    assert_eq!(rock, setup.dir().join("Rock.flt"), "beside Rock.m3u8");
    assert!(rock.is_file() && setup.dir().join("Rock.m3u8").is_file());
    assert!(matches!(
        store.rename(&pop, "Rock"),
        Err(PlaylistError::Exists(_))
    ));
}

#[test]
fn file_named_finds_only_files_of_the_kind_asked_for() {
    let setup = Setup::new();
    let rock = setup.write("Rock.flt", SEVENTIES);
    let store = setup.relative();
    assert_eq!(
        store.file_named("Rock", PlaylistKind::M3u),
        None,
        "a queue saved as Rock is Rock.m3u8"
    );
    assert_eq!(store.file_named("Rock", PlaylistKind::Filter), Some(rock));
}

/// A library of three rock albums and a pop one, added out of order:
/// *Moving Pictures* (Rush, 1981), *2112* (Rush, 1976), *Animals* (Pink Floyd, 1977, two discs),
/// and *Arrival* (ABBA, 1976).
fn rock_library(setup: &mut Setup) {
    let source = setup.source;
    let album = |setup: &Setup, artist: &str, album: &str, year: i32, genre: &str| {
        let (artist, album, genre) = (artist.to_owned(), album.to_owned(), genre.to_owned());
        let root = setup.path(&format!("{artist}/{album}"));
        move |disc: u32, number: u32, title: &str| {
            let path = root.join(format!("{disc}-{number:02} {title}.flac"));
            track(path.to_str().unwrap())
                .artist(&artist)
                .album(&album)
                .title(title)
                .genre(&genre)
                .year(year)
                .disc(disc)
                .number(number)
                .seconds(100)
                .into()
        }
    };
    let rush = album(setup, "Rush", "Moving Pictures", 1981, "Rock");
    setup.library.add_album(
        source,
        &[rush(1, 2, "Red Barchetta"), rush(1, 1, "Tom Sawyer")],
    );
    let rush = album(setup, "Rush", "2112", 1976, "Rock");
    setup.library.add_album(source, &[rush(1, 1, "2112")]);
    let floyd = album(setup, "Pink Floyd", "Animals", 1977, "Rock");
    setup.library.add_album(
        source,
        &[
            floyd(2, 1, "Sheep"),
            floyd(1, 1, "Pigs on the Wing"),
            floyd(1, 2, "Dogs"),
        ],
    );
    let abba = album(setup, "ABBA", "Arrival", 1976, "Pop");
    setup
        .library
        .add_album(source, &[abba(1, 1, "Dancing Queen")]);
}

fn titles(tracks: &PlaylistTracks) -> Vec<&str> {
    tracks
        .tracks
        .iter()
        .map(|track| track.as_ref().unwrap().title.as_deref().unwrap())
        .collect()
}

fn adds(entries: &[FilterEntry]) -> Vec<Result<usize, String>> {
    entries
        .iter()
        .map(|entry| entry.adds.clone().map_err(|error| error.to_string()))
        .collect()
}

#[test]
fn a_filter_line_queues_what_all_artists_shows_in_its_order() {
    let mut setup = Setup::new();
    rock_library(&mut setup);
    let (_, id) = setup.playlist("Rock.flt", "genre=rock\n");
    let tracks = setup.relative().tracks(id).unwrap();
    assert_eq!(
        titles(&tracks),
        [
            "2112",
            "Pigs on the Wing",
            "Dogs",
            "Sheep",
            "Tom Sawyer",
            "Red Barchetta",
        ],
        "album year, then album, disc and track"
    );
    assert_eq!(tracks.starts, [0]);
    assert_eq!(tracks.skipped, []);
}

#[test]
fn each_line_adds_the_tracks_the_lines_above_it_didnt() {
    let mut setup = Setup::new();
    rock_library(&mut setup);
    let (_, id) = setup.playlist(
        "Mix.flt",
        "# mine\nartist=Rush\ngenre=rock\n\ngenre=jazz\nartist=abba\n",
    );
    let store = setup.relative();
    let tracks = store.tracks(id).unwrap();
    assert_eq!(
        titles(&tracks),
        [
            "2112",
            "Tom Sawyer",
            "Red Barchetta",
            "Pigs on the Wing",
            "Dogs",
            "Sheep",
            "Dancing Queen",
        ],
        "the Rush tracks genre=rock also matches come once, where artist=Rush put them"
    );
    assert_eq!(
        tracks.starts,
        [0, 3, 6, 6],
        "a line that adds none starts at the next"
    );
    let filters = store.filters(id).unwrap();
    assert_eq!(adds(&filters), [Ok(3), Ok(3), Ok(0), Ok(1)]);
    let lines: Vec<(usize, &str)> = filters
        .iter()
        .map(|entry| (entry.line, entry.text.as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            (2, "artist=Rush"),
            (3, "genre=rock"),
            (5, "genre=jazz"),
            (6, "artist=abba")
        ]
    );
    let info = &store.list().unwrap()[0];
    assert_eq!(
        (info.filters, info.tracks, info.duration),
        (4, 7, Duration::from_secs(700))
    );
}

#[test]
fn a_line_that_doesnt_parse_is_skipped_and_reported_and_the_rest_kept() {
    let mut setup = Setup::new();
    rock_library(&mut setup);
    let (_, id) = setup.playlist(
        "Seventies.flt",
        "# mine\nartist=abba\nyeer>1970\nartist=2112\n",
    );
    let store = setup.relative();
    let tracks = store.tracks(id).unwrap();
    assert_eq!(titles(&tracks), ["Dancing Queen"]);
    assert_eq!(tracks.starts, [0, 1, 1]);
    let skipped: Vec<(usize, usize, String)> = tracks
        .skipped
        .iter()
        .map(|skipped| (skipped.number, skipped.line, skipped.error.to_string()))
        .collect();
    assert_eq!(
        skipped,
        [(
            2,
            3,
            "unknown field 'yeer' — did you mean 'year'?".to_owned()
        )],
        "the second filter, on the file's third line"
    );
    let filters = store.filters(id).unwrap();
    assert_eq!(filters[1].adds, Err(tracks.skipped[0].error.clone()));
    assert_eq!(adds(&filters)[2], Ok(0), "artist=2112 matches no artist");
    assert_eq!(store.list().unwrap()[0].tracks, 1);
}

#[test]
fn a_line_matches_preferred_copies_or_every_copy_as_the_library_shows_them() {
    let mut setup = Setup::new();
    let (lossless, lossy) = (setup.file("flac/Dogs.flac"), setup.file("mp3/Dogs.mp3"));
    let source = setup.source;
    let best = setup
        .library
        .add(source, copy(&lossless, flac()).genre("Rock"));
    let hidden = setup.library.add(source, copy(&lossy, mp3()).genre("Rock"));
    let (_, id) = setup.playlist("Rock.flt", "genre=rock\n");
    let ids = |store: &PlaylistStore| -> Vec<Option<TrackId>> {
        store
            .tracks(id)
            .unwrap()
            .tracks
            .iter()
            .map(|track| track.as_ref().unwrap().id)
            .collect()
    };
    assert_eq!(ids(&setup.relative()), [Some(best)]);
    assert_eq!(ids(&setup.all_copies()), [Some(best), Some(hidden)]);
}

#[test]
fn the_counts_follow_the_library_and_the_file() {
    let mut setup = Setup::new();
    rock_library(&mut setup);
    let (path, _) = setup.playlist("Rush.flt", "artist=Rush\n");
    let store = setup.relative();
    assert_eq!(store.list().unwrap()[0].tracks, 3);
    assert_eq!(store.list().unwrap()[0].tracks, 3, "nothing changed");

    let source = setup.source;
    let added = setup.path("Rush/Signals/1-01 Subdivisions.flac");
    setup.library.add(
        source,
        track(added.to_str().unwrap())
            .artist("Rush")
            .album("Signals")
            .title("Subdivisions"),
    );
    assert_eq!(store.list().unwrap()[0].tracks, 4, "the library changed");

    fs::write(&path, "artist=Rush\nartist=Pink Floyd\n").unwrap();
    let list = store.list().unwrap();
    assert_eq!(
        (list[0].filters, list[0].tracks),
        (2, 7),
        "the file changed"
    );
}

#[test]
fn a_filter_playlist_that_matches_nothing_queues_nothing() {
    let mut setup = Setup::new();
    rock_library(&mut setup);
    let (_, id) = setup.playlist("Jazz.flt", "genre=jazz\n");
    let (_, empty) = setup.playlist("Empty.flt", "# nothing yet\n");
    let store = setup.relative();
    let tracks = store.tracks(id).unwrap();
    assert_eq!((tracks.tracks.len(), tracks.starts), (0, vec![0]));
    assert_eq!(store.tracks(empty).unwrap(), PlaylistTracks::default());
    assert_eq!(store.filters(empty).unwrap(), []);
}

#[test]
fn an_m3us_entries_each_start_at_their_own_track() {
    let mut setup = Setup::new();
    let (_, id) = setup.playlist(
        "Mix.m3u8",
        "/nowhere/a.mp3\nhttp://radio/x\n/nowhere/b.mp3\n",
    );
    let store = setup.relative();
    let tracks = store.tracks(id).unwrap();
    assert_eq!(tracks.starts, [0, 1, 2]);
    assert!(tracks.tracks[1].is_none() && tracks.skipped.is_empty());
    assert_eq!(store.filters(id).unwrap(), []);
}

#[test]
fn a_filter_is_saved_as_a_new_filter_playlist_beside_an_m3u_of_its_name() {
    let setup = Setup::new();
    let store = setup.relative();
    let m3u = setup.write("Seventies.m3u8", "#EXTM3U\n");
    let path = store
        .save_filters_new(" Seventies ", " genre=rock year=1970..1979 ")
        .unwrap();
    assert_eq!(path, setup.dir().join("Seventies.flt"));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("{}\ngenre=rock year=1970..1979\n", playlist::FILTERS_HEADER)
    );
    assert!(m3u.is_file());
    assert!(matches!(
        store.save_filters_new("Seventies", "artist=Rush"),
        Err(PlaylistError::Exists(_))
    ));
    assert!(matches!(
        store.save_filters_new("a/b", "artist=Rush"),
        Err(PlaylistError::BadName(_))
    ));
}

#[test]
fn replacing_or_appending_a_filter_keeps_to_filter_playlists() {
    let setup = Setup::new();
    let store = setup.relative();
    let path = setup.write("Seventies Rock.flt", SEVENTIES);
    assert!(store.append_filter(&path, "album=\"dark side\"").unwrap());
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("{SEVENTIES}album=\"dark side\"\n"),
        "the file's text kept"
    );
    assert!(
        !store
            .append_filter(&path, "  artist==\"Pink Floyd\" ")
            .unwrap(),
        "already there"
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("{SEVENTIES}album=\"dark side\"\n"),
        "unchanged"
    );
    store.replace_filters(&path, "artist=Rush").unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("{}\nartist=Rush\n", playlist::FILTERS_HEADER)
    );

    let m3u = setup.write("Mix.m3u8", "#EXTM3U\n");
    assert!(matches!(
        store.append_filter(&m3u, "artist=Rush"),
        Err(PlaylistError::NotFilters(_))
    ));
    assert!(matches!(
        store.replace_filters(&m3u, "artist=Rush"),
        Err(PlaylistError::NotFilters(_))
    ));
    assert_eq!(fs::read_to_string(&m3u).unwrap(), "#EXTM3U\n");
}

#[test]
fn saving_over_a_line_keeps_the_rest_and_is_refused_when_it_changed() {
    let setup = Setup::new();
    let store = setup.relative();
    let path = setup.write("Seventies Rock.flt", SEVENTIES);
    store
        .replace_filter_line(
            &path,
            2,
            "genre=rock year=1970..1979",
            "genre=rock year=1970..1989",
        )
        .unwrap();
    let saved = SEVENTIES.replace("1970..1979", "1970..1989");
    assert_eq!(fs::read_to_string(&path).unwrap(), saved);
    assert!(matches!(
        store.replace_filter_line(&path, 2, "genre=rock year=1970..1979", "artist=Rush"),
        Err(PlaylistError::LineChanged(2))
    ));
    assert_eq!(fs::read_to_string(&path).unwrap(), saved, "untouched");
    let m3u = setup.write("Mix.m3u8", "genre=rock\n");
    assert!(matches!(
        store.replace_filter_line(&m3u, 1, "genre=rock", "artist=Rush"),
        Err(PlaylistError::NotFilters(_))
    ));
}

/// What the preview shows of `playlist`'s entry `index`, for deleting it.
fn shown(store: &PlaylistStore, playlist: PlaylistId, index: usize) -> PreviewLine {
    match store.filters(playlist).unwrap().get(index) {
        Some(filter) => PreviewLine::Filter {
            line: filter.line,
            text: filter.text.clone(),
        },
        None => PreviewLine::Track(store.entries(playlist).unwrap()[index].clone()),
    }
}

const ROAD_TRIP: &str = "#EXTM3U\n#EXTINF:60,Rush - Tom Sawyer\n/nowhere/a.mp3\n# note\n\
                         #EXTINF:60,Yes - Roundabout\n/nowhere/b.mp3\n/nowhere/c.mp3\n";

#[test]
fn deletes_are_held_and_read_until_they_are_written_once() {
    let mut setup = Setup::new();
    let (path, id) = setup.playlist("Road Trip.m3u8", ROAD_TRIP);
    let store = setup.relative();
    store.delete_entry(id, 0, &shown(&store, id, 0)).unwrap();
    store.delete_entry(id, 1, &shown(&store, id, 1)).unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        ROAD_TRIP,
        "nothing written yet"
    );
    let titles: Vec<String> = store
        .entries(id)
        .unwrap()
        .into_iter()
        .map(|entry| entry.title)
        .collect();
    assert_eq!(titles, ["Yes - Roundabout"], "reads see the held changes");
    let info = &store.list().unwrap()[0];
    assert!(info.unsaved);
    assert_eq!(info.tracks, 1);
    assert!(store.has_held());

    assert!(store.write_held(id).unwrap());
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "#EXTM3U\n# note\n#EXTINF:60,Yes - Roundabout\n/nowhere/b.mp3\n"
    );
    assert!(!store.has_held() && !store.list().unwrap()[0].unsaved);
    assert!(!store.write_held(id).unwrap(), "nothing more to write");
}

#[test]
fn a_delete_of_an_entry_that_isnt_what_was_shown_is_refused() {
    let mut setup = Setup::new();
    let (path, id) = setup.playlist("Road Trip.m3u8", ROAD_TRIP);
    let store = setup.relative();
    let first = shown(&store, id, 0);
    assert!(matches!(
        store.delete_entry(id, 1, &first),
        Err(PlaylistError::LineChanged(2))
    ));
    let (_, filters) = setup.playlist("Rock.flt", "genre=rock\n");
    assert!(
        matches!(
            store.delete_entry(filters, 0, &first),
            Err(PlaylistError::LineChanged(1))
        ),
        "a track isn't a filter"
    );
    assert!(!store.has_held());
    assert_eq!(fs::read_to_string(&path).unwrap(), ROAD_TRIP);
}

#[test]
fn a_filter_playlist_can_be_left_with_no_filters_and_keeps_its_file() {
    let mut setup = Setup::new();
    let (path, id) = setup.playlist("Rock.flt", "# mine\ngenre=rock\nartist=Rush\n");
    let store = setup.relative();
    store.delete_entry(id, 1, &shown(&store, id, 1)).unwrap();
    store.delete_entry(id, 0, &shown(&store, id, 0)).unwrap();
    assert_eq!(store.filters(id).unwrap(), []);
    assert_eq!(store.write_all_held().len(), 0);
    assert_eq!(fs::read_to_string(&path).unwrap(), "# mine\n");
}

#[test]
fn held_changes_over_a_file_changed_on_disk_are_dropped() {
    let mut setup = Setup::new();
    let (path, id) = setup.playlist("Road Trip.m3u8", ROAD_TRIP);
    let store = setup.relative();
    store.delete_entry(id, 0, &shown(&store, id, 0)).unwrap();
    store.delete_entry(id, 0, &shown(&store, id, 0)).unwrap();
    fs::write(&path, "/nowhere/z.mp3\n").unwrap();
    let error = store.write_held(id).unwrap_err();
    assert_eq!(
        error.to_string(),
        "Road Trip changed on disk; your 2 changes weren't saved"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "/nowhere/z.mp3\n");
    assert!(!store.has_held());
    assert_eq!(
        store.entries(id).unwrap().len(),
        1,
        "the file is read again"
    );
}

#[test]
fn held_changes_that_cant_be_written_are_kept() {
    use std::os::unix::fs::PermissionsExt as _;
    let mut setup = Setup::new();
    let (path, id) = setup.playlist("Road Trip.m3u8", ROAD_TRIP);
    let store = setup.relative();
    store.delete_entry(id, 0, &shown(&store, id, 0)).unwrap();
    let dir = setup.dir();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
    let failed = store.write_held(id);
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(failed, Err(PlaylistError::Io(_))), "{failed:?}");
    assert!(store.has_held(), "kept, to try again");
    assert!(store.write_held(id).unwrap());
    assert_eq!(store.entries(id).unwrap().len(), 2);
    assert_ne!(fs::read_to_string(&path).unwrap(), ROAD_TRIP);
}

#[test]
fn other_writes_to_the_file_take_its_held_changes_first() {
    let mut setup = Setup::new();
    let tom = setup.add("Rush/01.flac", "Tom Sawyer", 276, false);
    let (path, id) = setup.playlist("Road Trip.m3u8", ROAD_TRIP);
    let store = setup.relative();
    let tracks = setup
        .library
        .reader()
        .tracks(&TrackSet::Tracks(vec![tom]), &Browse::default())
        .unwrap();
    store.delete_entry(id, 0, &shown(&store, id, 0)).unwrap();
    store.append(&path, &tracks).unwrap();
    let titles: Vec<String> = store
        .entries(id)
        .unwrap()
        .into_iter()
        .map(|entry| entry.title)
        .collect();
    assert_eq!(
        titles,
        ["Yes - Roundabout", "c.mp3", "Tom Sawyer"],
        "the delete kept"
    );
    assert!(!store.has_held());

    store.delete_entry(id, 0, &shown(&store, id, 0)).unwrap();
    store.replace(&path, &tracks).unwrap();
    assert_eq!(store.entries(id).unwrap().len(), 1, "a replace drops them");
    assert!(!store.has_held());

    let (rock, filters) = setup.playlist("Rock.flt", "genre=rock\nartist=Rush\nartist=Yes\n");
    store
        .delete_entry(filters, 0, &shown(&store, filters, 0))
        .unwrap();
    store
        .replace_filter_line(&rock, 1, "artist=Rush", "artist=Rush year<1990")
        .unwrap();
    assert_eq!(
        fs::read_to_string(&rock).unwrap(),
        "artist=Rush year<1990\nartist=Yes\n",
        "the line numbered as the held changes have it"
    );
}

/// Undoes `playlist`'s last line change, returning the line's number and text.
fn undo(store: &PlaylistStore, playlist: PlaylistId) -> Option<(usize, String, bool)> {
    store.undo_line_change(playlist).unwrap().map(|undone| {
        let text = match undone.line {
            PreviewLine::Track(entry) => entry.title,
            PreviewLine::Filter { text, .. } => text,
        };
        (undone.index + 1, text, undone.more)
    })
}

#[test]
fn deletes_are_undone_in_order_byte_for_byte() {
    let mut setup = Setup::new();
    let crlf = ROAD_TRIP.replace('\n', "\r\n");
    let (path, id) = setup.playlist("Road Trip.m3u8", &crlf);
    let store = setup.relative();
    assert_eq!(undo(&store, id), None, "nothing to undo");
    assert!(!store.list().unwrap()[0].undoable);
    store.delete_entry(id, 0, &shown(&store, id, 0)).unwrap();
    store.delete_entry(id, 1, &shown(&store, id, 1)).unwrap();
    assert!(store.list().unwrap()[0].undoable);

    assert_eq!(undo(&store, id), Some((2, "c.mp3".to_owned(), true)));
    assert_eq!(store.entries(id).unwrap().len(), 2, "held");
    assert!(store.has_held());
    assert_eq!(
        undo(&store, id),
        Some((1, "Rush - Tom Sawyer".to_owned(), false))
    );
    assert!(!store.has_held(), "back as the file is: nothing to write");
    let info = &store.list().unwrap()[0];
    assert!(!info.unsaved && !info.undoable);
    assert_eq!(info.tracks, 3);
    assert!(!store.write_held(id).unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), crlf);
}

#[test]
fn an_undo_after_the_write_is_held_and_written_like_a_delete() {
    let mut setup = Setup::new();
    let (path, id) = setup.playlist("Road Trip.m3u8", ROAD_TRIP);
    let store = setup.relative();
    store.delete_entry(id, 0, &shown(&store, id, 0)).unwrap();
    assert!(store.write_held(id).unwrap());
    assert_ne!(fs::read_to_string(&path).unwrap(), ROAD_TRIP);
    assert!(
        store.list().unwrap()[0].undoable,
        "the history outlasts the write"
    );

    assert_eq!(
        undo(&store, id),
        Some((1, "Rush - Tom Sawyer".to_owned(), false))
    );
    let info = &store.list().unwrap()[0];
    assert!(info.unsaved && !info.undoable);
    assert_eq!(info.tracks, 3);
    assert_ne!(fs::read_to_string(&path).unwrap(), ROAD_TRIP, "held");
    assert!(store.write_held(id).unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), ROAD_TRIP);
}

#[test]
fn a_line_saved_over_is_undone() {
    let mut setup = Setup::new();
    let text = "# mine\ngenre=rock\nartist=Rush\n";
    let (path, id) = setup.playlist("Rock.flt", text);
    let store = setup.relative();
    store
        .replace_filter_line(&path, 3, "artist=Rush", "artist=Yes")
        .unwrap();
    assert_eq!(undo(&store, id), Some((2, "artist=Rush".to_owned(), false)));
    assert!(store.list().unwrap()[0].unsaved);
    assert!(store.write_held(id).unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
}

#[test]
fn the_history_keeps_the_last_50_changes() {
    let mut setup = Setup::new();
    let text = (1..=60)
        .map(|n| format!("year={n}\n"))
        .collect::<Vec<_>>()
        .concat();
    let (_, id) = setup.playlist("Years.flt", &text);
    let store = setup.relative();
    for _ in 0..=lines::HISTORY {
        store.delete_entry(id, 0, &shown(&store, id, 0)).unwrap();
    }
    for _ in 0..lines::HISTORY {
        assert!(undo(&store, id).is_some());
    }
    assert_eq!(undo(&store, id), None);
    let first = store.filters(id).unwrap()[0].text.clone();
    assert_eq!(first, "year=2", "the first delete fell off");
}

#[test]
fn the_history_follows_a_rename_and_ends_when_the_file_is_changed_otherwise() {
    let mut setup = Setup::new();
    let (path, id) = setup.playlist("Road Trip.m3u8", ROAD_TRIP);
    let store = setup.relative();
    store.delete_entry(id, 0, &shown(&store, id, 0)).unwrap();
    let renamed = store.rename(&path, "Driving").unwrap();
    let id = setup.list(&renamed);
    assert_eq!(
        undo(&store, id),
        Some((1, "Rush - Tom Sawyer".to_owned(), false)),
        "a rename keeps it"
    );
    assert!(store.write_held(id).unwrap());

    store.delete_entry(id, 0, &shown(&store, id, 0)).unwrap();
    assert!(store.write_held(id).unwrap());
    fs::write(&renamed, "/nowhere/z.mp3\n").unwrap();
    let error = store.undo_line_change(id).unwrap_err();
    assert_eq!(
        error.to_string(),
        "Driving changed on disk, so there's nothing to undo"
    );
    assert_eq!(undo(&store, id), None, "dropped");

    fs::write(&renamed, ROAD_TRIP).unwrap();
    store.delete_entry(id, 0, &shown(&store, id, 0)).unwrap();
    store.append(&renamed, &[]).unwrap();
    assert_eq!(undo(&store, id), None, "an append ends it");
    store.delete_entry(id, 0, &shown(&store, id, 0)).unwrap();
    store.replace(&renamed, &[]).unwrap();
    assert_eq!(undo(&store, id), None, "a replace ends it");

    fs::write(&renamed, ROAD_TRIP).unwrap();
    store.delete_entry(id, 0, &shown(&store, id, 0)).unwrap();
    store.end_line_history(id).unwrap();
    assert_eq!(undo(&store, id), None, "leaving the list ends it");
    assert!(!store.has_held());
}

#[test]
fn a_delete_after_the_file_changed_on_disk_starts_a_new_history() {
    let mut setup = Setup::new();
    let (path, id) = setup.playlist("Rock.flt", "genre=rock\nartist=Rush\n");
    let store = setup.relative();
    store.delete_entry(id, 0, &shown(&store, id, 0)).unwrap();
    assert!(store.write_held(id).unwrap());
    fs::write(&path, "artist=Yes\nartist=Rush\n").unwrap();
    store.delete_entry(id, 0, &shown(&store, id, 0)).unwrap();
    assert_eq!(undo(&store, id), Some((1, "artist=Yes".to_owned(), false)));
    assert_eq!(undo(&store, id), None, "the old history went with the file");
}

#[test]
fn a_playlist_file_plays_by_its_path_listed_or_not() {
    let mut setup = Setup::new();
    rock_library(&mut setup);
    let tom = setup.path("Rush/Moving Pictures/1-01 Tom Sawyer.flac");
    let elsewhere = setup.root.path().join("Elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    let m3u = elsewhere.join("Road Trip.M3U8");
    fs::write(
        &m3u,
        format!(
            "{}\n#EXTINF:42,Gone - Song\ngone.flac\nhttp://example.com/stream\n",
            tom.display()
        ),
    )
    .unwrap();
    let flt = elsewhere.join("Seventies.flt");
    fs::write(&flt, "artist=abba\nyeer>1970\n").unwrap();

    let store = setup.relative();
    let read = store.file_tracks(&m3u).unwrap();
    assert_eq!(read.tracks.len(), 3);
    assert_eq!(
        read.tracks[0].as_ref().unwrap().title.as_deref(),
        Some("Tom Sawyer"),
        "the library's track"
    );
    assert_eq!(
        read.tracks[1].as_ref().unwrap().locator,
        Locator::File(elsewhere.join("gone.flac")),
        "relative to the playlist's folder, and kept though it's gone"
    );
    assert!(read.tracks[2].is_none(), "the stream");
    assert_eq!(read.starts, [0, 1, 2]);

    let read = store.file_tracks(&flt).unwrap();
    assert_eq!(titles(&read), ["Dancing Queen"]);
    assert_eq!(read.skipped.len(), 1);
    assert_eq!((read.skipped[0].number, read.skipped[0].line), (2, 2));

    assert_eq!(store.list().unwrap(), [], "nothing was listed");
    assert!(store.file_tracks(&elsewhere.join("Nowhere.m3u")).is_err());

    let id = setup.list(&flt);
    let store = setup.relative();
    assert_eq!(store.tracks(id).unwrap(), store.file_tracks(&flt).unwrap());
}

#[test]
fn the_listed_files_are_the_rows_files_without_reading_them() {
    let mut setup = Setup::new();
    let (rock, _) = setup.playlist("Rock.flt", "genre=rock\n");
    let (trip, _) = setup.playlist("Road Trip.m3u8", "");
    setup
        .library
        .db()
        .conn()
        .execute(
            "INSERT INTO playlists (kind, path, added_at) VALUES ('smart', '/x/Smart', 0)",
            [],
        )
        .unwrap();
    fs::remove_file(&trip).unwrap();
    let store = setup.relative();
    assert_eq!(
        store.listed_files().unwrap(),
        [rock, trip],
        "a gone file is still listed; a kind sap doesn't know isn't"
    );
}

#[test]
fn options_set_later_change_what_plays_and_how_paths_are_written() {
    let mut setup = Setup::new();
    let (lossless, lossy) = (setup.file("flac/Dogs.flac"), setup.file("mp3/Dogs.mp3"));
    let source = setup.source;
    let best = setup.library.add(source, copy(&lossless, flac()));
    let hidden = setup.library.add(source, copy(&lossy, mp3()));
    let (_, id) = setup.playlist("Dogs.m3u8", &format!("{}\n", lossy.display()));
    let (_, filters) = setup.playlist("Floyd.flt", "artist=floyd\n");
    let mut store = setup.relative();
    let played = |store: &PlaylistStore| {
        store.tracks(id).unwrap().tracks[0]
            .as_ref()
            .unwrap()
            .locator
            .clone()
    };
    let matched = |store: &PlaylistStore| {
        store
            .tracks(filters)
            .unwrap()
            .tracks
            .iter()
            .map(|track| track.as_ref().unwrap().id)
            .collect::<Vec<_>>()
    };
    assert_eq!(played(&store), Locator::File(lossless.clone()));
    assert_eq!(matched(&store), [Some(best)]);

    store.set_options(PathStyle::Absolute, false, true);
    assert_eq!(played(&store), Locator::File(lossy.clone()), "as written");
    assert_eq!(
        matched(&store),
        [Some(best), Some(hidden)],
        "matched again with every copy"
    );
    let saved = store
        .save_new(
            "Absolute",
            &store
                .tracks(id)
                .unwrap()
                .tracks
                .into_iter()
                .flatten()
                .collect::<Vec<_>>(),
        )
        .unwrap();
    let text = fs::read_to_string(saved).unwrap();
    assert!(
        text.lines().any(|line| line == lossy.to_str().unwrap()),
        "{text}"
    );
}

#[test]
fn a_filter_line_can_name_an_edition() {
    let mut setup = Setup::new();
    let source = setup.source;
    for (directory, edition) in [("orig", None), ("2015", Some("2015 Remaster"))] {
        let path = setup.path(&format!("Iron Maiden/{directory}/1.flac"));
        let mut builder = track(path.to_str().unwrap())
            .artist("Iron Maiden")
            .album("Fear of the Dark")
            .title(directory)
            .year(1992);
        if let Some(edition) = edition {
            builder = builder.edition(edition);
        }
        setup.library.add(source, builder);
    }
    let (_, id) = setup.playlist("Remasters.flt", "edition=remaster\n");
    assert_eq!(titles(&setup.relative().tracks(id).unwrap()), ["2015"]);
}
