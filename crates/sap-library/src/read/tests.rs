// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use sap_core::model::{BitrateMode, Codec, SourceStatus};

use super::*;
use crate::fixture::{LibraryFixture, VARIOUS_ARTISTS, track};

/// No filter, as a constant.
const NO_FILTER: sap_core::filter::Query = sap_core::filter::Query {
    terms: Vec::new(),
    spans: Vec::new(),
};

/// A small library over two sources, with sort tags, an ignored article, a compilation, a guest
/// artist, untagged files and a hidden copy.
struct Library {
    fixture: LibraryFixture,
    reader: ReadConn,
    shine_on: TrackId,
    wish: TrackId,
    wish_mp3: TrackId,
    dogs: TrackId,
    overture: TrackId,
}

impl Library {
    fn new() -> Self {
        let mut fixture = LibraryFixture::new();
        let music = fixture.source("Music", "/music");
        let nas = fixture.source("NAS", "/nas");
        let floyd = |path: &str, album: &str, year: i32, number: u32, title: &str, s: u64| {
            track(path)
                .artist("Pink Floyd")
                .album(album)
                .year(year)
                .number(number)
                .title(title)
                .seconds(s)
        };
        let shine_on = fixture.add(
            music,
            floyd(
                "/music/pf/wywh/1.flac",
                "Wish You Were Here",
                1975,
                1,
                "Shine On",
                810,
            ),
        );
        let wish = fixture.add(
            music,
            floyd(
                "/music/pf/wywh/4.flac",
                "Wish You Were Here",
                1975,
                4,
                "Wish You Were Here",
                334,
            ),
        );
        let wish_mp3 = fixture.add(
            nas,
            floyd(
                "/nas/pf/wywh/4.mp3",
                "Wish You Were Here",
                1975,
                4,
                "Wish You Were Here",
                334,
            )
            .audio(AudioProperties {
                bitrate_kbps: Some(320),
                bitrate_mode: BitrateMode::Constant,
                ..AudioProperties::new(Codec::Mp3)
            }),
        );
        fixture.set_preferred(wish_mp3, false);
        let dogs = fixture.add(
            music,
            floyd("/music/pf/animals/2.flac", "Animals", 1977, 2, "Dogs", 1024),
        );
        fixture.add(
            music,
            floyd(
                "/music/pf/animals/1.flac",
                "Animals",
                1977,
                1,
                "Pigs on the Wing 1",
                85,
            ),
        );
        let overture = add_others(&mut fixture, music);
        let reader = fixture.reader();
        Self {
            fixture,
            reader,
            shine_on,
            wish,
            wish_mp3,
            dogs,
            overture,
        }
    }

    fn artist(&self, name: &str) -> ArtistId {
        self.reader
            .artists(ArtistView::Track, &Browse::default())
            .unwrap()
            .into_iter()
            .chain(
                self.reader
                    .artists(ArtistView::Album, &Browse::default())
                    .unwrap(),
            )
            .find(|artist| artist.name == name)
            .unwrap()
            .id
    }

    fn album(&self, title: &str) -> AlbumId {
        self.reader
            .albums(ArtistScope::All, &Browse::default())
            .unwrap()
            .into_iter()
            .find(|album| album.title == title)
            .unwrap()
            .id
    }

    fn titles(&self, set: &TrackSet) -> Vec<String> {
        self.reader
            .track_rows(set, &Browse::default())
            .unwrap()
            .into_iter()
            .map(|row| row.title)
            .collect()
    }
}

/// Everything but Pink Floyd, all from `music`. Returns The Who's Overture.
fn add_others(fixture: &mut LibraryFixture, music: SourceId) -> TrackId {
    let overture = fixture.add(
        music,
        track("/music/who/tommy/1.flac")
            .artist("The Who")
            .album("Tommy")
            .year(1969)
            .number(1)
            .title("Overture"),
    );
    fixture.add(
        music,
        track("/music/bowie/low/1.flac")
            .artist("David Bowie")
            .sort_names("Bowie, David", "Bowie, David")
            .album("Low")
            .year(1977)
            .number(1)
            .title("Speed of Life"),
    );
    fixture.add(
        music,
        track("/music/dp/ram/8.flac")
            .artists(&["Daft Punk", "Pharrell Williams"])
            .with(|t| t.artist = Some("Daft Punk feat. Pharrell Williams".to_owned()))
            .album_artist("Daft Punk")
            .album("Random Access Memories")
            .year(2013)
            .genres(&["Disco", "Funk"])
            .number(8)
            .title("Get Lucky"),
    );
    fixture.add(
        music,
        track("/music/dp/ram/3.flac")
            .artist("Daft Punk")
            .album_artist("Daft Punk")
            .album("Random Access Memories")
            .year(2013)
            .number(3)
            .title("Giorgio by Moroder"),
    );
    for name in ["Track 10", "Track 2"] {
        fixture.add(
            music,
            track(&format!("/music/beck/demos/{name}.flac"))
                .artist("Beck")
                .album("Demos"),
        );
    }
    fixture.add(
        music,
        track("/music/now/1.flac")
            .artist("Pharrell Williams")
            .album("Now 100")
            .year(2018)
            .number(1)
            .title("Happy")
            .compilation(),
    );
    overture
}

const ALL: Browse = Browse {
    all_copies: false,
    filter: NO_FILTER,
};
const EVERY_COPY: Browse = Browse {
    all_copies: true,
    filter: NO_FILTER,
};

fn names(rows: &[ArtistRow]) -> Vec<&str> {
    rows.iter().map(|row| row.name.as_str()).collect()
}

#[test]
fn album_artists_sort_by_sort_tag_or_without_the_article() {
    let library = Library::new();
    let artists = library.reader.artists(ArtistView::Album, &ALL).unwrap();
    assert_eq!(
        names(&artists),
        [
            "Beck",
            "David Bowie",
            "Daft Punk",
            "Pink Floyd",
            "Various Artists",
            "The Who"
        ]
    );
    let floyd = &artists[3];
    assert_eq!((floyd.album_count, floyd.track_count), (2, 4));

    let every = library
        .reader
        .artists(ArtistView::Album, &EVERY_COPY)
        .unwrap();
    assert_eq!(every[3].track_count, 5, "the hidden copy counts");
}

#[test]
fn articles_follow_the_reader() {
    let library = Library::new();
    let reader = ReadConn::open(library.fixture.path(), Vec::new()).unwrap();
    let artists = reader.artists(ArtistView::Album, &ALL).unwrap();
    assert_eq!(
        names(&artists),
        [
            "Beck",
            "David Bowie",
            "Daft Punk",
            "Pink Floyd",
            "The Who",
            "Various Artists"
        ]
    );
}

#[test]
fn track_artists_include_guests() {
    let library = Library::new();
    let artists = library.reader.artists(ArtistView::Track, &ALL).unwrap();
    assert_eq!(
        names(&artists),
        [
            "Beck",
            "David Bowie",
            "Daft Punk",
            "Pharrell Williams",
            "Pink Floyd",
            "The Who"
        ]
    );
    let pharrell = &artists[3];
    assert_eq!((pharrell.album_count, pharrell.track_count), (2, 2));
}

#[test]
fn albums_by_artist_then_year() {
    let library = Library::new();
    let albums = library.reader.albums(ArtistScope::All, &ALL).unwrap();
    let titles: Vec<_> = albums.iter().map(|album| album.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Demos",
            "Low",
            "Random Access Memories",
            "Wish You Were Here",
            "Animals",
            "Now 100",
            "Tommy"
        ]
    );
    assert_eq!(albums[5].artist, "Various Artists");
    assert_eq!(albums[0].year, None);

    let floyd = library.artist("Pink Floyd");
    let albums = library
        .reader
        .albums(ArtistScope::AlbumArtist(floyd), &ALL)
        .unwrap();
    assert_eq!(albums.len(), 2);
    assert_eq!(albums[0].title, "Wish You Were Here");
    assert_eq!(albums[0].year, Some(1975));
    assert_eq!(albums[0].track_count, 2);
    assert_eq!(albums[0].duration, Duration::from_secs(810 + 334));
}

#[test]
fn a_track_artist_sees_only_their_tracks() {
    let library = Library::new();
    let pharrell = ArtistScope::TrackArtist(library.artist("Pharrell Williams"));
    let albums = library.reader.albums(pharrell, &ALL).unwrap();
    let summary: Vec<_> = albums
        .iter()
        .map(|album| (album.title.as_str(), album.track_count))
        .collect();
    assert_eq!(summary, [("Random Access Memories", 1), ("Now 100", 1)]);

    let ram = library.album("Random Access Memories");
    let set = TrackSet::Album {
        album: ram,
        artist: pharrell,
    };
    assert_eq!(library.titles(&set), ["Get Lucky"]);
    assert_eq!(
        library.titles(&TrackSet::AllAlbums(pharrell)),
        ["Get Lucky", "Happy"]
    );
}

#[test]
fn album_tracks_in_order_with_their_details() {
    let library = Library::new();
    let ram = library.album("Random Access Memories");
    let rows = library
        .reader
        .track_rows(
            &TrackSet::Album {
                album: ram,
                artist: ArtistScope::All,
            },
            &ALL,
        )
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].title, "Giorgio by Moroder");
    assert_eq!(rows[0].artist, None, "same as the album artist");
    assert_eq!(rows[1].title, "Get Lucky");
    assert_eq!(
        rows[1].artist.as_deref(),
        Some("Daft Punk feat. Pharrell Williams")
    );
    assert_eq!(rows[1].album, "Random Access Memories");
    assert_eq!(rows[1].album_year, Some(2013));
    assert_eq!(rows[1].year, Some(2013));
    assert_eq!(rows[1].genres, ["Disco", "Funk"], "each genre, in order");
    let full = library
        .reader
        .tracks(&TrackSet::Tracks(vec![rows[1].id]), &ALL)
        .unwrap();
    assert_eq!(full[0].genres, ["Disco", "Funk"]);
    assert_eq!(rows[0].genres, Vec::<String>::new());
    assert_eq!(rows[1].track_no, Some(8));

    let wywh = library.album("Wish You Were Here");
    let set = TrackSet::Album {
        album: wywh,
        artist: ArtistScope::All,
    };
    let rows = library.reader.track_rows(&set, &ALL).unwrap();
    let ids: Vec<_> = rows.iter().map(|row| row.id).collect();
    assert_eq!(ids, [library.shine_on, library.wish]);
    assert_eq!(rows[1].alternates, 1, "the hidden MP3");
    assert_eq!(rows[1].duration, Some(Duration::from_secs(334)));
    assert_eq!(rows[1].audio.codec, Codec::Flac);
    assert_eq!(
        library.reader.track_rows(&set, &EVERY_COPY).unwrap().len(),
        3
    );
}

#[test]
fn untagged_tracks_sort_naturally_by_file_name() {
    let library = Library::new();
    let demos = library.album("Demos");
    let set = TrackSet::Album {
        album: demos,
        artist: ArtistScope::All,
    };
    assert_eq!(library.titles(&set), ["Track 2", "Track 10"]);
}

#[test]
fn all_albums_by_year_album_disc_and_track() {
    let library = Library::new();
    let floyd = ArtistScope::AlbumArtist(library.artist("Pink Floyd"));
    assert_eq!(
        library.titles(&TrackSet::AllAlbums(floyd)),
        [
            "Shine On",
            "Wish You Were Here",
            "Pigs on the Wing 1",
            "Dogs"
        ]
    );
    assert_eq!(
        library.titles(&TrackSet::AllAlbums(ArtistScope::All)),
        [
            "Overture",
            "Shine On",
            "Wish You Were Here",
            "Pigs on the Wing 1",
            "Dogs",
            "Speed of Life",
            "Giorgio by Moroder",
            "Get Lucky",
            "Happy",
            "Track 2",
            "Track 10"
        ]
    );
}

#[test]
fn explicit_tracks_keep_their_order_and_every_field() {
    let library = Library::new();
    let set = TrackSet::Tracks(vec![library.dogs, library.wish_mp3, library.overture]);
    let tracks = library.reader.tracks(&set, &ALL).unwrap();
    let ids: Vec<_> = tracks.iter().map(|t| t.id).collect();
    assert_eq!(
        ids,
        [
            Some(library.dogs),
            Some(library.wish_mp3),
            Some(library.overture)
        ],
        "the hidden copy too"
    );
    let mut expected: Track = track("/nas/pf/wywh/4.mp3")
        .artist("Pink Floyd")
        .album("Wish You Were Here")
        .year(1975)
        .number(4)
        .title("Wish You Were Here")
        .seconds(334)
        .audio(AudioProperties {
            bitrate_kbps: Some(320),
            bitrate_mode: BitrateMode::Constant,
            ..AudioProperties::new(Codec::Mp3)
        })
        .into();
    expected.id = Some(library.wish_mp3);
    assert_eq!(tracks[1], expected);
    assert_eq!(
        library
            .reader
            .tracks(&TrackSet::Tracks(Vec::new()), &ALL)
            .unwrap(),
        []
    );
}

#[test]
fn every_track_field_survives_the_database() {
    let mut fixture = LibraryFixture::new();
    let music = fixture.source("Music", "/music");
    let mut original: Track = track("/music/x/01 – Ünïcödé.m4a")
        .artists(&["A", "B"])
        .album_artist("AA")
        .album("Al")
        .edition("Ed")
        .title("T")
        .genre("G")
        .year(2001)
        .number(1)
        .disc(2)
        .seconds(61)
        .compilation()
        .sort_names("A sort", "AA sort")
        .with(|t| {
            t.track_total = Some(12);
            t.disc_total = Some(2);
            t.sort_album = Some("Al sort".to_owned());
            t.sort_title = Some("T sort".to_owned());
            t.replay_gain = ReplayGain {
                track: Some(-6.5),
                album: Some(-7.25),
                track_peak: Some(0.988_525),
                album_peak: Some(1.05),
            };
            t.musicbrainz = MusicBrainzIds {
                recording: Some("rec".to_owned()),
                release: Some("rel".to_owned()),
                release_group: Some("grp".to_owned()),
            };
            t.audio = AudioProperties {
                codec: Codec::Aac(sap_core::model::AacProfile::He),
                bitrate_kbps: Some(64),
                bitrate_mode: BitrateMode::Variable,
                sample_rate: Some(44_100),
                bit_depth: None,
                channels: Some(sap_core::model::Channels::Stereo),
            };
        })
        .into();
    let id = fixture.add(music, original.clone());
    original.id = Some(id);
    // Disc 2: the library works out that the album has more than one.
    original.multi_disc = true;
    let read = fixture
        .reader()
        .tracks(&TrackSet::Tracks(vec![id]), &ALL)
        .unwrap();
    assert_eq!(read, [original]);
}

#[test]
fn an_album_has_several_discs_when_a_track_is_past_disc_1_or_says_so() {
    let mut fixture = LibraryFixture::new();
    let music = fixture.source("Music", "/music");
    let on = |path: &str, album: &str| track(path).artist("Jack White").album(album);
    let elephant = [
        fixture.add(music, on("/music/e/1.m4a", "Elephant").disc(1)),
        fixture.add(music, on("/music/e/2.m4a", "Elephant")),
        fixture.add(music, on("/music/e/3.m4a", "Elephant").disc(2)),
    ];
    let single = [
        fixture.add(music, on("/music/s/1.m4a", "Icky Thump").disc(1)),
        fixture.add(music, on("/music/s/2.m4a", "Icky Thump")),
    ];
    let said = fixture.add(
        music,
        on("/music/b/1.m4a", "Box")
            .disc(1)
            .with(|t| t.disc_total = Some(3)),
    );
    let only_two = fixture.add(music, on("/music/h/1.m4a", "Hot Rocks").disc(2));
    let reader = fixture.reader();
    let multi = |ids: &[TrackId]| -> Vec<bool> {
        reader
            .tracks(&TrackSet::Tracks(ids.to_vec()), &ALL)
            .unwrap()
            .iter()
            .map(|track| track.multi_disc)
            .collect()
    };
    assert_eq!(
        multi(&elephant),
        [true; 3],
        "every track of it, numbered or not"
    );
    assert_eq!(multi(&single), [false; 2], "a missing number is disc 1");
    assert_eq!(multi(&[said]), [true], "its tags say so");
    assert_eq!(multi(&[only_two]), [true], "only disc 2 is here");
    // Worked out from the whole album, not from the tracks a filter lets through.
    let filtered = Browse {
        all_copies: true,
        filter: sap_core::filter::parse("path=/music/e/1").unwrap(),
    };
    let rows = reader
        .track_rows(&TrackSet::AllAlbums(ArtistScope::All), &filtered)
        .unwrap();
    assert_eq!(
        rows.iter().map(|row| row.multi_disc).collect::<Vec<_>>(),
        [true],
        "disc 2 is filtered out"
    );
}

#[test]
fn a_track_without_a_disc_number_sorts_on_disc_1() {
    let mut fixture = LibraryFixture::new();
    let music = fixture.source("Music", "/music");
    let on = |path: &str, title: &str| {
        track(path)
            .artist("The Cars")
            .album("Shake It Up")
            .title(title)
    };
    fixture.add(
        music,
        on("/music/c/a.m4a", "Victim of Love").disc(2).number(1),
    );
    fixture.add(music, on("/music/c/b.m4a", "I'm Not the One"));
    fixture.add(music, on("/music/c/c.m4a", "Shake It Up").disc(1).number(2));
    fixture.add(music, on("/music/c/d.m4a", "Since You're Gone").number(1));
    let reader = fixture.reader();
    let titles: Vec<String> = reader
        .tracks(&TrackSet::AllAlbums(ArtistScope::All), &ALL)
        .unwrap()
        .into_iter()
        .map(|track| track.display_title().into_owned())
        .collect();
    assert_eq!(
        titles,
        [
            "Since You're Gone",
            "Shake It Up",
            "I'm Not the One",
            "Victim of Love"
        ],
        "after disc 1's numbered tracks, before disc 2"
    );
}

#[test]
fn a_greatest_hits_track_keeps_its_own_year() {
    let mut fixture = LibraryFixture::new();
    let music = fixture.source("Music", "/music");
    let hit = |path: &str, number: u32, title: &str| {
        track(path)
            .artist("Blondie")
            .album("Greatest Hits")
            .number(number)
            .title(title)
    };
    fixture.add_album(
        music,
        &[
            hit("/music/gh/1.flac", 1, "Heart of Glass")
                .year(1978)
                .into(),
            hit("/music/gh/2.flac", 2, "Good Boys").year(2003).into(),
            hit("/music/gh/3.flac", 3, "Untagged").into(),
        ],
    );
    let rows = fixture
        .reader()
        .track_rows(&TrackSet::AllAlbums(ArtistScope::All), &ALL)
        .unwrap();
    let years: Vec<_> = rows
        .iter()
        .map(|row| (row.title.as_str(), row.album_year, row.year))
        .collect();
    assert_eq!(
        years,
        [
            ("Heart of Glass", Some(2003), Some(1978)),
            ("Good Boys", Some(2003), Some(2003)),
            // No year in its tags: none shown, rather than the album's.
            ("Untagged", Some(2003), None),
        ]
    );
}

#[test]
fn sources_with_their_counts() {
    let library = Library::new();
    let sources = library.reader.sources().unwrap();
    assert_eq!(sources.len(), 2);
    let music = &sources[0];
    assert_eq!(
        (
            music.name.as_str(),
            music.location.as_str(),
            music.kind.as_str()
        ),
        ("Music", "/music", "folder")
    );
    assert_eq!(
        (
            music.artist_count,
            music.album_count,
            music.track_count,
            music.hidden_count
        ),
        (6, 7, 11, 0)
    );
    assert_eq!(music.status, SourceStatus::Ok);
    assert_eq!(music.last_scan, None);
    let nas = &sources[1];
    assert_eq!(
        (
            nas.artist_count,
            nas.album_count,
            nas.track_count,
            nas.hidden_count
        ),
        (1, 1, 1, 1)
    );
}

#[test]
fn totals_for_each_scope() {
    let library = Library::new();
    let totals = |view, scope| library.reader.totals(view, scope, &ALL).unwrap();
    let everything = totals(ArtistView::Album, ArtistScope::All);
    assert_eq!(
        (everything.artists, everything.albums, everything.tracks),
        (6, 7, 11)
    );
    assert_eq!(
        everything.duration,
        Duration::from_secs(810 + 334 + 1024 + 85)
    );
    assert_eq!(totals(ArtistView::Track, ArtistScope::All).artists, 6);

    let floyd = ArtistScope::AlbumArtist(library.artist("Pink Floyd"));
    assert_eq!(
        totals(ArtistView::Album, floyd),
        Totals {
            artists: 1,
            albums: 2,
            tracks: 4,
            duration: Duration::from_secs(2253),
        }
    );
    let pharrell = ArtistScope::TrackArtist(library.artist("Pharrell Williams"));
    let theirs = totals(ArtistView::Track, pharrell);
    assert_eq!(
        (theirs.artists, theirs.albums, theirs.tracks),
        (2, 2, 2),
        "Daft Punk shares Get Lucky"
    );
    let every = library
        .reader
        .totals(ArtistView::Album, ArtistScope::All, &EVERY_COPY)
        .unwrap();
    assert_eq!(every.tracks, 12);
}

#[test]
fn the_connection_is_read_only() {
    let library = Library::new();
    let error = library
        .reader
        .conn
        .execute("DELETE FROM tracks", [])
        .unwrap_err();
    assert!(error.to_string().contains("readonly"), "{error}");
}

#[test]
fn errors_cross_the_port() {
    let library = Library::new();
    library
        .fixture
        .db()
        .conn()
        .execute("UPDATE tracks SET codec = 'wavpack'", [])
        .unwrap();
    let reader: &dyn LibraryRead = &library.reader;
    let error = reader
        .track_rows(&TrackSet::AllAlbums(ArtistScope::All), &ALL)
        .unwrap_err();
    assert!(error.to_string().contains("wavpack"), "{error}");
}

#[test]
fn accents_and_case_are_folded_when_sorting() {
    let mut fixture = LibraryFixture::new();
    let music = fixture.source("Music", "/music");
    for (artist, album) in [
        ("Zappa", "Hot Rats"),
        ("Émilie Simon", "Végétal"),
        ("elbow", "Seldom Seen Kid"),
        ("Ásgeir", "In the Silence"),
        ("Björk", "Vespertine"),
        ("Bjarne", "Ballads"),
    ] {
        fixture.add(
            music,
            track(&format!("/music/{artist}/{album}/1.flac"))
                .artist(artist)
                .album(album),
        );
    }
    let artists = fixture.reader().artists(ArtistView::Album, &ALL).unwrap();
    assert_eq!(
        names(&artists),
        [
            "Ásgeir",
            "Bjarne",
            "Björk",
            "elbow",
            "Émilie Simon",
            "Zappa"
        ]
    );
}

#[test]
fn locate_finds_a_tracks_album_and_artists() {
    let library = Library::new();
    let id = |title: &str| {
        library
            .reader
            .tracks(&TrackSet::AllAlbums(ArtistScope::All), &ALL)
            .unwrap()
            .into_iter()
            .find(|track| track.title.as_deref() == Some(title))
            .and_then(|track| track.id)
            .unwrap()
    };
    let locate = |track: TrackId| library.reader.locate(track).unwrap().unwrap();

    let who = library.artist("The Who");
    assert_eq!(
        locate(library.overture),
        Located {
            album_artist: who,
            album: library.album("Tommy"),
            artists: vec![who],
        },
        "no album artist tag: the track artist"
    );
    let lucky = locate(id("Get Lucky"));
    assert_eq!(lucky.album_artist, library.artist("Daft Punk"));
    assert_eq!(lucky.album, library.album("Random Access Memories"));
    assert_eq!(
        lucky.artists,
        [
            library.artist("Daft Punk"),
            library.artist("Pharrell Williams")
        ]
    );
    let happy = locate(id("Happy"));
    assert_eq!(happy.album_artist, library.artist(VARIOUS_ARTISTS));
    assert_eq!(happy.artists, [library.artist("Pharrell Williams")]);

    assert_eq!(library.reader.locate(TrackId(9999)).unwrap(), None);
}

#[test]
fn filter_history_newest_first() {
    let mut library = Library::new();
    assert_eq!(
        library.reader.filter_history().unwrap(),
        Vec::<String>::new()
    );
    let write = library.fixture.write();
    let at = |seconds| std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
    write.remember_filter("rush", at(1)).unwrap();
    write.remember_filter("floyd", at(2)).unwrap();
    write.commit().unwrap();
    assert_eq!(library.reader.filter_history().unwrap(), ["floyd", "rush"]);
}

#[test]
fn edit_reach_counts_copies_and_asks_the_sources() {
    let library = Library::new();
    let conn = library.fixture.db().conn();
    conn.execute(
        "UPDATE tracks SET copy_group = 7 WHERE id IN (?1, ?2)",
        [library.wish.0, library.wish_mp3.0],
    )
    .unwrap();
    let reach = |tracks: &[TrackId]| library.reader.edit_reach(tracks).unwrap();
    let both = EditReach {
        files: 2,
        writable: true,
    };
    assert_eq!(
        reach(&[library.dogs]),
        EditReach {
            files: 1,
            writable: true
        }
    );
    assert_eq!(reach(&[library.wish]), both, "with its copy");
    assert_eq!(reach(&[library.wish, library.wish_mp3]), both, "each once");
    assert_eq!(
        reach(&[library.dogs, library.shine_on, library.wish]).files,
        4
    );
    assert_eq!(reach(&[TrackId(9999)]), EditReach::default(), "not there");

    // A kind this sap doesn't know (a newer one's) can't be written.
    conn.execute(
        "UPDATE sources SET kind = 'cloud' WHERE location = '/nas'",
        [],
    )
    .unwrap();
    assert!(reach(&[library.wish]).writable, "its own source writes");
    assert!(!reach(&[library.wish_mp3]).writable);
    assert!(!reach(&[library.dogs, library.wish_mp3]).writable);
}

#[test]
fn with_copies_adds_each_tracks_other_copies_once() {
    let library = Library::new();
    library
        .fixture
        .db()
        .conn()
        .execute(
            "UPDATE tracks SET copy_group = 7 WHERE id IN (?1, ?2)",
            [library.wish.0, library.wish_mp3.0],
        )
        .unwrap();
    let paths = |tracks: &[TrackId]| {
        let mut paths: Vec<String> = library
            .reader
            .with_copies(tracks)
            .unwrap()
            .iter()
            .map(|track| track.locator.to_string())
            .collect();
        paths.sort();
        paths
    };
    assert_eq!(paths(&[library.dogs]).len(), 1, "no copies");
    let both = ["/music/pf/wywh/4.flac", "/nas/pf/wywh/4.mp3"];
    assert_eq!(paths(&[library.wish]), both, "with its copy");
    assert_eq!(paths(&[library.wish_mp3]), both, "from the copy");
    assert_eq!(paths(&[library.wish, library.wish_mp3]), both, "each once");
    assert_eq!(
        paths(&[library.shine_on, library.wish]),
        ["/music/pf/wywh/1.flac", both[0], both[1]]
    );
    assert!(paths(&[TrackId(9999)]).is_empty(), "not there");
    let tracks = library.reader.with_copies(&[library.wish]).unwrap();
    assert!(
        tracks
            .iter()
            .all(|track| track.title.as_deref() == Some("Wish You Were Here")),
        "the full tracks"
    );
}

#[test]
fn artist_usage_counts_whole_values_and_artist_named_folds_names() {
    let mut fixture = LibraryFixture::new();
    let music = fixture.source("Music", "/music");
    let one = |path: &str, artist: &str, album: &str| {
        track(path).artist(artist).album(album).title(album)
    };
    // As album artist, as artist (another spelling), and as one of two credits.
    fixture.add(
        music,
        one("/music/1.flac", "Kelly Rowland", "Destiny").album_artist("Beyoncé"),
    );
    fixture.add(music, one("/music/2.flac", "BEYONCÉ", "Lemonade"));
    fixture.add(
        music,
        one(
            "/music/3.flac",
            "Beyoncé feat. Jay-Z",
            "Dangerously in Love",
        )
        .with(|track| track.artists = vec!["Beyoncé".to_owned(), "Jay-Z".to_owned()]),
    );
    // Inside a longer credit only: not hers.
    fixture.add(music, one("/music/4.flac", "Beyoncé & Shakira", "B'Day"));
    // A compilation, its *Various Artists* made up.
    fixture.add_album(
        music,
        &[
            one("/music/now/1.flac", "Blur", "Now").into(),
            one("/music/now/2.flac", "Oasis", "Now").into(),
        ],
    );
    let reader = fixture.reader();

    let beyonce = reader.artist_named("  beyoncé ").unwrap().unwrap();
    assert_eq!(beyonce.albums, 2, "Destiny and Lemonade");
    assert_eq!(
        reader.artist_usage(beyonce.id).unwrap(),
        ArtistUsage {
            tracks: 3,
            files: 3,
            writable: true
        }
    );
    // Two of them copies of one track: three files, two tracks.
    fixture
        .db()
        .conn()
        .execute(
            "UPDATE tracks SET copy_group = 7 WHERE locator IN ('/music/1.flac', '/music/2.flac')",
            [],
        )
        .unwrap();
    let usage = reader.artist_usage(beyonce.id).unwrap();
    assert_eq!((usage.tracks, usage.files), (2, 3));

    let various = reader.artist_named("Various Artists").unwrap().unwrap();
    assert_eq!(
        reader.artist_usage(various.id).unwrap(),
        ArtistUsage::default()
    );
    // Once a tag says *Various Artists*, that track can be renamed.
    fixture.add(
        music,
        one("/music/5.flac", "Moby", "Hits").album_artist("Various Artists"),
    );
    assert_eq!(reader.artist_usage(various.id).unwrap().tracks, 1);

    assert_eq!(reader.artist_named("Shakira").unwrap(), None);
    assert_eq!(
        reader.artist_usage(ArtistId(9999)).unwrap(),
        ArtistUsage::default()
    );
}

#[test]
fn file_state_is_what_the_last_scan_recorded() {
    use std::time::SystemTime;

    let mut fixture = LibraryFixture::new();
    let music = fixture.source("Music", "/music");
    let song = track("/music/a.flac").title("A");
    let token = ChangeToken {
        size: 12_345,
        modified: SystemTime::UNIX_EPOCH + Duration::from_millis(1_795_446_566_123),
    };
    let song: Track = song.into();
    let album = crate::album::resolve(std::slice::from_ref(&song)).remove(0);
    let write = fixture.write();
    write.put_track(music, &song, token, &album).unwrap();
    write.commit().unwrap();

    let reader = fixture.reader();
    assert_eq!(
        reader
            .file_state(&Locator::File("/music/a.flac".into()))
            .unwrap(),
        Some(token)
    );
    assert_eq!(
        reader
            .file_state(&Locator::File("/music/b.flac".into()))
            .unwrap(),
        None,
        "a file the library doesn't have"
    );
}

#[test]
fn album_and_track_rows_carry_the_albums_edition() {
    let mut fixture = LibraryFixture::new();
    let music = fixture.source("Music", "/music");
    let fotd = |path: &str| {
        track(path)
            .artist("Iron Maiden")
            .album("Fear of the Dark")
            .title(path)
            .year(1992)
    };
    fixture.add(music, fotd("/music/orig/1.flac"));
    fixture.add(music, fotd("/music/2015/1.flac").edition("2015 Remaster"));
    let reader = fixture.reader();
    let albums: Vec<_> = reader
        .albums(ArtistScope::All, &ALL)
        .unwrap()
        .into_iter()
        .map(|album| album.edition)
        .collect();
    assert_eq!(albums, [None, Some("2015 Remaster".to_owned())]);
    let tracks: Vec<_> = reader
        .track_rows(&TrackSet::AllAlbums(ArtistScope::All), &ALL)
        .unwrap()
        .into_iter()
        .map(|row| (row.title, row.edition))
        .collect();
    assert_eq!(
        tracks,
        [
            ("/music/orig/1.flac".to_owned(), None),
            (
                "/music/2015/1.flac".to_owned(),
                Some("2015 Remaster".to_owned())
            ),
        ]
    );
}

#[test]
fn an_albums_title_is_shared_when_another_of_its_artist_has_it() {
    let mut fixture = LibraryFixture::new();
    let music = fixture.source("Music", "/music");
    let album = |path: &str, artist: &str, title: &str| {
        track(path)
            .artist(artist)
            .album(title)
            .title(path)
            .year(1992)
    };
    // Added remaster first: the original still sorts first.
    let remaster = fixture.add(
        music,
        album("/music/2015/1.flac", "Iron Maiden", "Fear of the Dark").edition("2015 Remaster"),
    );
    fixture.add(
        music,
        album("/music/orig/1.flac", "Iron Maiden", "fear of the  dark"),
    );
    fixture.add(
        music,
        album("/music/other/1.flac", "Tribute", "Fear of the Dark"),
    );
    fixture.add(
        music,
        album(
            "/music/nvm/1.flac",
            "Iron Maiden",
            "No Prayer for the Dying",
        ),
    );
    let reader = fixture.reader();
    let maiden = reader
        .artists(ArtistView::Album, &ALL)
        .unwrap()
        .into_iter()
        .find(|artist| artist.name == "Iron Maiden")
        .unwrap()
        .id;
    let albums: Vec<_> = reader
        .albums(ArtistScope::AlbumArtist(maiden), &ALL)
        .unwrap()
        .into_iter()
        .map(|album| (album.title, album.edition, album.title_shared))
        .collect();
    assert_eq!(
        albums,
        [
            ("fear of the  dark".to_owned(), None, true),
            (
                "Fear of the Dark".to_owned(),
                Some("2015 Remaster".to_owned()),
                true
            ),
            ("No Prayer for the Dying".to_owned(), None, false),
        ],
        "titles compared as album identity compares them; no edition first"
    );
    let tracks: Vec<_> = reader
        .track_rows(&TrackSet::AllAlbums(ArtistScope::All), &ALL)
        .unwrap()
        .into_iter()
        .map(|row| (row.title, row.title_shared))
        .collect();
    assert!(tracks.contains(&("/music/2015/1.flac".to_owned(), true)));
    assert!(
        tracks.contains(&("/music/other/1.flac".to_owned(), false)),
        "another artist's album doesn't count"
    );
    let read = reader
        .tracks(&TrackSet::Tracks(vec![remaster]), &ALL)
        .unwrap();
    assert!(read[0].title_shared, "a track knows too");
}

/// How SQLite will run a query: `EXPLAIN QUERY PLAN`'s steps.
fn plan(reader: &ReadConn, (sql, params): (String, Vec<Value>)) -> Vec<String> {
    let mut statement = reader
        .conn
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .unwrap();
    statement
        .query_map(params_from_iter(params), |row| row.get(3))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// Whether a plan reads the whole `tracks` table, or goes through the index on `preferred`,
/// which matches nearly every track (DESIGN.md §7.7, step 46c's F1).
fn reads_every_track(plan: &[String]) -> bool {
    plan.iter().any(|step| {
        step.starts_with("SCAN t ") || step == "SCAN t" || step.contains("INDEX tracks_preferred")
    })
}

#[test]
fn queries_for_one_artist_start_from_its_albums() {
    let library = LibraryFixture::new();
    let reader = library.reader();
    let browse = Browse::default();
    let artist = ArtistScope::AlbumArtist(ArtistId(1));
    let queries = [
        ("albums", albums_sql(artist, &browse)),
        ("totals", totals_sql(ArtistView::Album, artist, &browse)),
        (
            "all albums",
            fetch_sql(&TrackSet::AllAlbums(artist), &browse),
        ),
    ];
    for (name, query) in queries {
        let plan = plan(&reader, query);
        assert!(
            plan.iter().any(|step| step.contains("albums_artist_title")),
            "{name}: {plan:#?}"
        );
        assert!(!reads_every_track(&plan), "{name}: {plan:#?}");
    }
}

#[test]
fn an_albums_tracks_are_found_by_the_album() {
    let library = LibraryFixture::new();
    let reader = library.reader();
    let set = TrackSet::Album {
        album: AlbumId(1),
        artist: ArtistScope::All,
    };
    let plan = plan(&reader, fetch_sql(&set, &Browse::default()));
    assert!(
        plan.iter().any(|step| step.contains("tracks_album")),
        "{plan:#?}"
    );
    assert!(!reads_every_track(&plan), "{plan:#?}");
}

#[test]
fn the_album_artist_totals_add_up_from_the_artist_rows() {
    let library = LibraryFixture::synthetic(3_000, 5);
    let reader = library.reader();
    for filter in ["", "genre=rock", "year>=1990 -genre=pop", "ka", "zzzz"] {
        for all_copies in [false, true] {
            let browse = Browse {
                all_copies,
                filter: sap_core::filter::parse(filter).unwrap(),
            };
            let rows = reader.artists(ArtistView::Album, &browse).unwrap();
            assert_eq!(
                Totals::of_album_artists(&rows),
                reader
                    .totals(ArtistView::Album, ArtistScope::All, &browse)
                    .unwrap(),
                "{filter:?}, every copy: {all_copies}"
            );
        }
    }
}
