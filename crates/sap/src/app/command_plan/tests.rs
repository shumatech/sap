// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use sap_core::model::{ArtistId, AudioProperties, Codec};
use sap_core::ports::ArtistView;
use sap_library::ReadConn;
use sap_library::fixture::{LibraryFixture, VARIOUS_ARTISTS, track};

use super::*;

const TRACK: &str = "tag \"$path\"";
const ALBUM: &str = "rsgain custom -a -s i \"$@\"";

/// A library of:
/// - *The Wall* (1979) in `CD1/` and `CD2/` on Music, each track copied to one MP3 folder on
///   the NAS;
/// - *Animals*, *Dogs* with no year or album artist tag;
/// - *Now 1*, a compilation with a Pink Floyd track, under a made-up *Various Artists*.
struct Library {
    /// Holds the database's directory.
    _fixture: LibraryFixture,
    reader: ReadConn,
    flesh: TrackId,
    dogs: TrackId,
}

fn floyd(path: &str, album: &str, disc: u32, number: u32, title: &str) -> Track {
    track(path)
        .artist("Pink Floyd")
        .album_artist("Pink Floyd")
        .album(album)
        .year(1979)
        .disc(disc)
        .number(number)
        .title(title)
        .seconds(200 + u64::from(number))
        .into()
}

fn mp3(track: Track, path: &str) -> Track {
    Track {
        locator: sap_core::model::Locator::File(path.into()),
        audio: AudioProperties::new(Codec::Mp3),
        ..track
    }
}

impl Library {
    fn new() -> Self {
        let mut fixture = LibraryFixture::new();
        let music = fixture.source("Music", "/music");
        let nas = fixture.source("NAS", "/nas");
        let wall = "/music/Pink Floyd/The Wall";
        let tracks = [
            floyd(
                &format!("{wall}/CD2/01 Hey You.flac"),
                "The Wall",
                2,
                1,
                "Hey You",
            ),
            floyd(
                &format!("{wall}/CD1/02 The Thin Ice.flac"),
                "The Wall",
                1,
                2,
                "The Thin Ice",
            ),
            floyd(
                &format!("{wall}/CD1/01 In the Flesh.flac"),
                "The Wall",
                1,
                1,
                "In the Flesh",
            ),
        ];
        let tracks = tracks.map(|mut track| {
            track.edition = Some("2011 Remaster".to_owned());
            track
        });
        let ids = fixture.add_album(music, &tracks);
        let copies: Vec<Track> = tracks
            .iter()
            .map(|track| {
                let name = track.title.clone().unwrap();
                mp3(
                    track.clone(),
                    &format!("/nas/Pink Floyd/The Wall/{name}.mp3"),
                )
            })
            .collect();
        fixture.add_album(nas, &copies);
        let animals = [
            floyd(
                "/music/Pink Floyd/Animals/02 Dogs.flac",
                "Animals",
                1,
                2,
                "Dogs",
            ),
            floyd(
                "/music/Pink Floyd/Animals/01 Pigs on the Wing.flac",
                "Animals",
                1,
                1,
                "Pigs on the Wing",
            ),
        ];
        let mut animals = animals.to_vec();
        animals[0].year = None;
        animals[0].album_artist = None;
        let animal_ids = fixture.add_album(music, &animals);
        let now = |path: &str, artist: &str, number: u32, title: &str| -> Track {
            track(path)
                .artist(artist)
                .album("Now 1")
                .year(1983)
                .number(number)
                .title(title)
                .seconds(180)
                .compilation()
                .into()
        };
        fixture.add_album(
            music,
            &[
                now("/music/Now 1/01 Karma.flac", "Culture Club", 1, "Karma"),
                now("/music/Now 1/02 Money.flac", "Pink Floyd", 2, "Money"),
            ],
        );
        let reader = fixture.reader();
        Self {
            _fixture: fixture,
            reader,
            flesh: ids[2],
            dogs: animal_ids[0],
        }
    }

    fn artist(&self, view: ArtistView, name: &str) -> ArtistId {
        self.reader
            .artists(view, &Browse::default())
            .unwrap()
            .into_iter()
            .find(|row| row.name == name)
            .unwrap()
            .id
    }

    fn album(&self, title: &str) -> AlbumId {
        self.reader
            .albums(ArtistScope::All, &Browse::default())
            .unwrap()
            .into_iter()
            .find(|row| row.title == title)
            .unwrap()
            .id
    }

    fn plan(&self, target: CommandTarget, track: &str, album: &str) -> Option<CommandPlan> {
        let commands = Commands { track, album };
        CommandPlan::new(target, commands, &self.reader, Path::new("/music")).unwrap()
    }
}

/// Each run's label.
fn labels(plan: &CommandPlan) -> Vec<&str> {
    plan.runs.iter().map(|run| run.label.as_str()).collect()
}

/// A run's variables as text, `-` for unset.
fn env(run: &Run) -> Vec<(&'static str, String)> {
    run.env
        .iter()
        .map(|(name, value)| {
            let value = value.as_ref().map_or_else(
                || "-".to_owned(),
                |value| value.to_string_lossy().into_owned(),
            );
            (*name, value)
        })
        .collect()
}

#[test]
fn a_track_runs_the_track_command_on_it_and_its_copies() {
    let library = Library::new();
    assert_eq!(
        library.reader.edit_reach(&[library.flesh]).unwrap().files,
        2,
        "the MP3 is a copy"
    );
    let target = CommandTarget::Track(library.flesh);
    let plan = library.plan(target, TRACK, ALBUM).unwrap();
    assert_eq!(plan.command, TRACK);
    assert_eq!(
        labels(&plan),
        [
            "~/Pink Floyd/The Wall/CD1/01 In the Flesh.flac",
            "/nas/Pink Floyd/The Wall/In the Flesh.mp3",
        ]
    );
    assert_eq!((plan.tracks, plan.files, plan.directories), (1, 2, 2));
    let run = &plan.runs[0];
    let path = "/music/Pink Floyd/The Wall/CD1/01 In the Flesh.flac";
    assert_eq!(run.files, [PathBuf::from(path)]);
    assert_eq!(
        run.directory,
        PathBuf::from("/music/Pink Floyd/The Wall/CD1")
    );
    assert_eq!(
        env(run),
        [
            ("path", path.to_owned()),
            ("filename", "01 In the Flesh.flac".to_owned()),
            ("dirname", "/music/Pink Floyd/The Wall/CD1".to_owned()),
            ("title", "In the Flesh".to_owned()),
            ("artist", "Pink Floyd".to_owned()),
            ("album", "The Wall".to_owned()),
            ("edition", "2011 Remaster".to_owned()),
            ("albumartist", "Pink Floyd".to_owned()),
            ("year", "1979".to_owned()),
        ]
    );

    assert_eq!(
        library.plan(target, "", ALBUM),
        None,
        "not the album command"
    );
    assert_eq!(library.plan(target, "  ", ""), None, "no command");
    let name = |track, album| Commands { track, album }.name(target);
    assert_eq!(name("", ALBUM), None, "the key is hidden");
    assert_eq!(name(TRACK, ""), Some("tag"));
    assert_eq!(
        name("/usr/bin/rsgain custom -s i \"$path\"", ""),
        Some("rsgain")
    );
}

#[test]
fn a_missing_tag_is_set_and_empty() {
    let library = Library::new();
    let plan = library
        .plan(CommandTarget::Track(library.dogs), TRACK, "")
        .unwrap();
    let env = env(&plan.runs[0]);
    assert!(env.contains(&("albumartist", String::new())), "{env:?}");
    assert!(env.contains(&("edition", String::new())), "{env:?}");
    assert!(env.contains(&("year", String::new())), "{env:?}");
}

#[test]
fn an_album_runs_the_album_command_once_per_directory_in_disc_and_track_order() {
    let library = Library::new();
    let target = CommandTarget::Album(library.album("The Wall"));
    let plan = library.plan(target, TRACK, ALBUM).unwrap();
    assert_eq!(plan.command, ALBUM, "the album command when both are set");
    assert_eq!(
        labels(&plan),
        [
            "~/Pink Floyd/The Wall/CD1 · 2 files",
            "~/Pink Floyd/The Wall/CD2 · 1 file",
            "/nas/Pink Floyd/The Wall · 3 files",
        ]
    );
    assert_eq!((plan.tracks, plan.files, plan.directories), (3, 6, 3));
    assert_eq!(
        plan.question(),
        "Run rsgain on 3 tracks (6 files, 3 folders)?"
    );
    let files: Vec<&str> = plan.runs[2]
        .files
        .iter()
        .map(|file| file.to_str().unwrap())
        .collect();
    assert_eq!(
        files,
        [
            "/nas/Pink Floyd/The Wall/In the Flesh.mp3",
            "/nas/Pink Floyd/The Wall/The Thin Ice.mp3",
            "/nas/Pink Floyd/The Wall/Hey You.mp3",
        ],
        "disc and track order"
    );
    assert_eq!(
        env(&plan.runs[0]),
        [
            ("path", "-".to_owned()),
            ("filename", "-".to_owned()),
            ("dirname", "/music/Pink Floyd/The Wall/CD1".to_owned()),
            ("title", "-".to_owned()),
            ("artist", "-".to_owned()),
            ("album", "The Wall".to_owned()),
            ("edition", "2011 Remaster".to_owned()),
            ("albumartist", "Pink Floyd".to_owned()),
            ("year", "1979".to_owned()),
        ]
    );
}

#[test]
fn an_album_with_only_a_track_command_runs_it_on_each_file() {
    let library = Library::new();
    let target = CommandTarget::Album(library.album("The Wall"));
    let plan = library.plan(target, TRACK, "").unwrap();
    assert_eq!(plan.command, TRACK);
    assert_eq!(
        labels(&plan),
        [
            "~/Pink Floyd/The Wall/CD1/01 In the Flesh.flac",
            "~/Pink Floyd/The Wall/CD1/02 The Thin Ice.flac",
            "~/Pink Floyd/The Wall/CD2/01 Hey You.flac",
            "/nas/Pink Floyd/The Wall/In the Flesh.mp3",
            "/nas/Pink Floyd/The Wall/The Thin Ice.mp3",
            "/nas/Pink Floyd/The Wall/Hey You.mp3",
        ]
    );
    assert_eq!((plan.tracks, plan.files, plan.directories), (3, 6, 3));
    assert_eq!(library.plan(target, "", ""), None);
}

#[test]
fn an_artist_runs_the_album_command_per_album_and_directory() {
    let library = Library::new();
    let floyd = library.artist(ArtistView::Album, "Pink Floyd");
    let target = CommandTarget::Artist(ArtistScope::AlbumArtist(floyd));
    let plan = library.plan(target, TRACK, ALBUM).unwrap();
    assert_eq!(
        labels(&plan),
        [
            "~/Pink Floyd/Animals · 2 files",
            "~/Pink Floyd/The Wall/CD1 · 2 files",
            "~/Pink Floyd/The Wall/CD2 · 1 file",
            "/nas/Pink Floyd/The Wall · 3 files",
        ],
        "the albums in the Albums pane's order"
    );
    assert_eq!((plan.tracks, plan.files, plan.directories), (5, 8, 4));
    let animals = env(&plan.runs[0]);
    assert!(animals.contains(&("album", "Animals".to_owned())));

    // A made-up Various Artists: the compilation, though no tag names it.
    let various = library.artist(ArtistView::Album, VARIOUS_ARTISTS);
    let target = CommandTarget::Artist(ArtistScope::AlbumArtist(various));
    let plan = library.plan(target, TRACK, ALBUM).unwrap();
    assert_eq!(labels(&plan), ["~/Now 1 · 2 files"]);
    assert!(env(&plan.runs[0]).contains(&("albumartist", VARIOUS_ARTISTS.to_owned())));

    // As a track artist: only the tracks crediting it, each with the track command.
    let floyd = library.artist(ArtistView::Track, "Pink Floyd");
    let target = CommandTarget::Artist(ArtistScope::TrackArtist(floyd));
    let plan = library.plan(target, TRACK, "").unwrap();
    assert_eq!(plan.tracks, 6);
    assert!(labels(&plan).contains(&"~/Now 1/02 Money.flac"));
    assert!(!labels(&plan).contains(&"~/Now 1/01 Karma.flac"));
}
