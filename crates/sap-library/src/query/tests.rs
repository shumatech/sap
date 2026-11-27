// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use sap_core::filter::parse;
use sap_core::model::{AudioProperties, BitrateMode, Codec};
use sap_core::ports::{ArtistScope, ArtistView, Browse, LibraryRead as _, TrackSet};

use super::*;
use crate::fixture::{LibraryFixture, track};

fn flac() -> AudioProperties {
    AudioProperties {
        bit_depth: Some(16),
        sample_rate: Some(44_100),
        bitrate_kbps: Some(900),
        ..AudioProperties::new(Codec::Flac)
    }
}

fn mp3(kbps: u32) -> AudioProperties {
    AudioProperties {
        bitrate_kbps: Some(kbps),
        bitrate_mode: BitrateMode::Constant,
        ..AudioProperties::new(Codec::Mp3)
    }
}

/// A small library covering every field.
fn library() -> LibraryFixture {
    let mut library = LibraryFixture::new();
    let music = library.source("Music", "/music");
    let nas = library.source("NAS Archive", "/nas");
    for (number, title, seconds) in [
        (1, "Pigs on the Wing", 85),
        (2, "Dogs", 1023),
        (3, "Pigs", 681),
    ] {
        library.add(
            nas,
            track(&format!("/nas/Pink Floyd/Animals/{number}.flac"))
                .artist("Pink Floyd")
                .album("Animals")
                .title(title)
                .genre("Progressive Rock")
                .year(1977)
                .number(number)
                .disc(1)
                .seconds(seconds)
                .audio(flac()),
        );
    }
    library.add(
        music,
        track("/music/Björk/Homogenic/03.mp3")
            .artist("Björk")
            .album("Homogenic")
            .title("Jóga")
            .genre("Electronic")
            .year(1997)
            .number(3)
            .seconds(305)
            .audio(mp3(320)),
    );
    library.add(
        music,
        track("/music/Now 100/01.mp3")
            .artist("Daft Punk feat. Pharrell Williams")
            .album("Now 100")
            .title("Get Lucky")
            .genre("Pop")
            .year(2018)
            .number(1)
            .disc(2)
            .seconds(248)
            .compilation()
            .audio(mp3(128)),
    );
    library.add(
        music,
        track("/music/Live/01.mp3")
            .artists(&["Simon & Garfunkel", "Paul Simon"])
            .album("Live")
            .title("The Boxer")
            .seconds(310)
            .audio(mp3(192)),
    );
    library.add(music, track("/music/Mystery/untitled.mp3").audio(mp3(128)));
    library
}

fn browse(filter: &str) -> Browse {
    Browse {
        all_copies: false,
        filter: parse(filter).unwrap_or_else(|error| panic!("{filter}: {error}")),
    }
}

/// The titles a filter shows, sorted.
fn titles(library: &LibraryFixture, filter: &str) -> Vec<String> {
    let mut titles: Vec<String> = library
        .reader()
        .track_rows(&TrackSet::AllAlbums(ArtistScope::All), &browse(filter))
        .unwrap()
        .into_iter()
        .map(|row| row.title)
        .collect();
    titles.sort();
    titles
}

#[test]
fn an_empty_filter_shows_everything() {
    let library = library();
    assert_eq!(titles(&library, "").len(), 7);
    assert_eq!(SqlQuery::new(&Query::default()).condition, "1");
}

#[test]
fn words_match_artist_album_or_title_ignoring_case_and_accents() {
    let library = library();
    assert_eq!(
        titles(&library, "FLOYD"),
        ["Dogs", "Pigs", "Pigs on the Wing"]
    );
    assert_eq!(titles(&library, "bjork"), ["Jóga"]);
    assert_eq!(titles(&library, "joga"), ["Jóga"]);
    assert_eq!(titles(&library, "homogenic"), ["Jóga"]);
    assert_eq!(
        titles(&library, "various"),
        ["Get Lucky"],
        "the resolved album artist counts"
    );
    assert_eq!(
        titles(&library, "pigs wing"),
        ["Pigs on the Wing"],
        "terms are ANDed"
    );
    assert_eq!(
        titles(&library, "mystery"),
        ["untitled"],
        "an untagged album is its directory"
    );
}

#[test]
fn text_fields() {
    let library = library();
    assert_eq!(titles(&library, "artist=punk"), ["Get Lucky"]);
    assert_eq!(titles(&library, "a=simon"), ["The Boxer"]);
    assert_eq!(titles(&library, "albumartist=various"), ["Get Lucky"]);
    assert_eq!(titles(&library, "aa=floyd").len(), 3);
    assert_eq!(titles(&library, "album=now"), ["Get Lucky"]);
    assert_eq!(titles(&library, "title=pigs"), ["Pigs", "Pigs on the Wing"]);
    assert_eq!(titles(&library, "genre=rock").len(), 3);
    assert_eq!(titles(&library, "f=flac").len(), 3);
    assert_eq!(titles(&library, "format=mp3").len(), 4);
    assert_eq!(titles(&library, "path=homogenic"), ["Jóga"]);
    assert_eq!(titles(&library, "s=archive").len(), 3, "a source's name");
    assert_eq!(
        titles(&library, "source=/music").len(),
        4,
        "or its location"
    );
    assert_eq!(
        titles(&library, r#"album="now 100""#),
        ["Get Lucky"],
        "quoting"
    );
}

#[test]
fn exact_matches() {
    let library = library();
    assert_eq!(titles(&library, "title==pigs"), ["Pigs"]);
    assert_eq!(titles(&library, r#"artist=="pink floyd""#).len(), 3);
    assert_eq!(titles(&library, "artist==pink"), Vec::<String>::new());
    assert_eq!(
        titles(&library, r#"artist=="Paul Simon""#),
        ["The Boxer"],
        "any credited artist"
    );
}

#[test]
fn numbers_ranges_and_durations() {
    let library = library();
    assert_eq!(titles(&library, "year=1977").len(), 3);
    assert_eq!(titles(&library, "y>=1997"), ["Get Lucky", "Jóga"]);
    assert_eq!(titles(&library, "year<1997").len(), 3);
    assert_eq!(titles(&library, "year=1990..2000"), ["Jóga"]);
    assert_eq!(titles(&library, "n=3"), ["Jóga", "Pigs"]);
    assert_eq!(titles(&library, "disc=2"), ["Get Lucky"]);
    assert_eq!(titles(&library, "br>=320").len(), 4);
    assert_eq!(titles(&library, "bitrate<192"), ["Get Lucky", "untitled"]);
    assert_eq!(titles(&library, "d>10:00"), ["Dogs", "Pigs"]);
    assert_eq!(titles(&library, "d=17:03"), ["Dogs"]);
    assert_eq!(titles(&library, "d<=1:25"), ["Pigs on the Wing"]);
    assert_eq!(titles(&library, "d=4:00..5:06"), ["Get Lucky", "Jóga"]);
}

#[test]
fn alternatives_and_negation() {
    let library = library();
    assert_eq!(
        titles(&library, "genre=pop|electronic"),
        ["Get Lucky", "Jóga"]
    );
    assert_eq!(titles(&library, "year=1977|2018").len(), 4);
    // Negations include tracks where the field is empty.
    assert_eq!(
        titles(&library, "genre!=rock"),
        ["Get Lucky", "Jóga", "The Boxer", "untitled"]
    );
    assert_eq!(
        titles(&library, "genre!=rock|pop"),
        ["Jóga", "The Boxer", "untitled"]
    );
    assert_eq!(
        titles(&library, "-genre=rock"),
        ["Get Lucky", "Jóga", "The Boxer", "untitled"]
    );
    assert_eq!(titles(&library, "year!=1977").len(), 4);
    assert_eq!(titles(&library, "-year>=1990").len(), 5);
    assert_eq!(titles(&library, "-floyd -f=mp3"), Vec::<String>::new());
}

#[test]
fn genre_matches_each_genre_on_its_own() {
    let mut library = LibraryFixture::new();
    let music = library.source("Music", "/music");
    for (title, genres) in [
        ("Classic", &["Rock", "Classic Rock"][..]),
        ("Hard", &["Hard Rock"]),
        ("Heavy", &["Metal", "Heavy Metal"]),
        ("French", &["Électronique"]),
        ("None", &[]),
    ] {
        library.add(
            music,
            track(&format!("/music/{title}.flac"))
                .artist("A")
                .album("B")
                .title(title)
                .genres(genres)
                .audio(flac()),
        );
    }
    let cases: [(&str, &[&str]); 11] = [
        ("genre=rock", &["Classic", "Hard"]),
        ("genre==rock", &["Classic"]),
        ("g==ROCK", &["Classic"]),
        ("genre==rock|metal", &["Classic", "Heavy"]),
        ("genre=rock genre=classic", &["Classic"]),
        ("genre==rock genre==metal", &[]),
        ("genre!=rock", &["French", "Heavy", "None"]),
        ("-genre==rock", &["French", "Hard", "Heavy", "None"]),
        ("genre==electronique", &["French"]),
        (r#"genre="rock; classic rock""#, &[]),
        ("genre==metal -genre=heavy", &[]),
    ];
    for (filter, expected) in cases {
        assert_eq!(titles(&library, filter), expected, "{filter}");
    }
}

#[test]
fn values_are_always_bound() {
    let library = library();
    for hostile in [
        r#"title="x' OR '1'='1""#,
        r#"artist="'); DROP TABLE tracks; --""#,
        r#"genre="%""#,
        r#"path="_""#,
    ] {
        let query = parse(hostile).unwrap();
        let sql = SqlQuery::new(&query);
        assert!(
            !sql.condition.contains('\''),
            "{hostile}: {}",
            sql.condition
        );
        assert!(!sql.condition.contains("DROP"));
        assert_ne!(
            sql.params,
            Vec::new(),
            "{hostile}: the value is a parameter"
        );
        assert_eq!(titles(&library, hostile), Vec::<String>::new(), "{hostile}");
    }
    assert_eq!(library.count("tracks"), 7, "nothing was dropped");
}

#[test]
fn counts_follow_the_filter() {
    let library = library();
    let reader = library.reader();
    let filtered = browse("year>=1990");
    let artists: Vec<(String, u64)> = reader
        .artists(ArtistView::Album, &filtered)
        .unwrap()
        .into_iter()
        .map(|artist| (artist.name, artist.track_count))
        .collect();
    assert_eq!(
        artists,
        [("Björk".to_owned(), 1), ("Various Artists".to_owned(), 1)]
    );
    let albums = reader
        .albums(ArtistScope::All, &browse("floyd pigs"))
        .unwrap();
    assert_eq!(albums.len(), 1);
    assert_eq!(albums[0].track_count, 2);
    let totals = reader
        .totals(ArtistView::Track, ArtistScope::All, &browse("f=mp3"))
        .unwrap();
    assert_eq!((totals.tracks, totals.albums), (4, 4));
    assert_eq!(
        totals.artists, 4,
        "Björk, Daft Punk feat. Pharrell Williams, Simon & Garfunkel and Paul Simon"
    );
}

/// *Fear of the Dark* three times: the original, the 2015 Remaster and the Expanded Edition,
/// each with its title track, titled after the edition.
fn editions() -> LibraryFixture {
    let mut library = LibraryFixture::new();
    let music = library.source("Music", "/music");
    for (directory, edition, title) in [
        ("orig", None, "Original"),
        ("2015", Some("2015 Remaster"), "Remaster"),
        ("exp", Some("Expanded Edition"), "Expanded"),
    ] {
        let mut builder = track(&format!("/music/{directory}/1.flac"))
            .artist("Iron Maiden")
            .album("Fear of the Dark")
            .title(title)
            .year(1992);
        if let Some(edition) = edition {
            builder = builder.edition(edition);
        }
        library.add(music, builder);
    }
    library
}

#[test]
fn edition_matches_the_edition() {
    let library = editions();
    assert_eq!(titles(&library, "edition=remaster"), ["Remaster"]);
    assert_eq!(
        titles(&library, "ed=REMASTER"),
        ["Remaster"],
        "the alias, any case"
    );
    assert_eq!(titles(&library, "edition==remaster"), Vec::<String>::new());
    assert_eq!(titles(&library, "edition==\"2015 remaster\""), ["Remaster"]);
    assert_eq!(
        titles(&library, "edition=remaster|expanded"),
        ["Expanded", "Remaster"]
    );
    assert_eq!(
        titles(&library, "-edition=remaster"),
        ["Expanded", "Original"],
        "no edition is kept by a negation"
    );
    assert_eq!(
        titles(&library, "edition!=edition"),
        ["Original", "Remaster"]
    );
}

#[test]
fn a_word_matches_the_edition_but_album_doesnt() {
    let library = editions();
    assert_eq!(titles(&library, "remaster"), ["Remaster"]);
    assert_eq!(titles(&library, "dark expanded"), ["Expanded"]);
    assert_eq!(
        titles(&library, "album=remaster"),
        Vec::<String>::new(),
        "the album is its title alone"
    );
    assert_eq!(titles(&library, "album=dark").len(), 3);
}
