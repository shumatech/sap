// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use sap_core::model::{AudioProperties, BitrateMode, Codec, SourceId, TrackId};
use sap_core::ports::{ArtistScope, Browse, LibraryRead as _, TrackSet};

use super::*;
use crate::fixture::{LibraryFixture, TrackBuilder, track};

/// No filter, as a constant.
const NO_FILTER: sap_core::filter::Query = sap_core::filter::Query {
    terms: Vec::new(),
    spans: Vec::new(),
};

const ALL: Browse = Browse {
    all_copies: true,
    filter: NO_FILTER,
};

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
        sample_rate: Some(44_100),
        ..AudioProperties::new(Codec::Mp3)
    }
}

/// Track `number` of Animals by Pink Floyd, at `path`.
fn animals(path: &str, number: u32, audio: AudioProperties) -> TrackBuilder {
    let titles = [
        "Pigs on the Wing 1",
        "Dogs",
        "Pigs",
        "Sheep",
        "Pigs on the Wing 2",
    ];
    track(path)
        .artist("Pink Floyd")
        .album("Animals")
        .year(1977)
        .title(titles[usize::try_from(number - 1).unwrap()])
        .number(number)
        .seconds(60)
        .audio(audio)
}

/// `(preferred, copy_group)` of a track.
fn flags(library: &LibraryFixture, id: TrackId) -> (bool, Option<i64>) {
    library
        .db()
        .conn()
        .query_row(
            "SELECT preferred, copy_group FROM tracks WHERE id = ?1",
            [id.0],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
}

/// The album's tracks as shown: `number codec (alternates)`.
fn shown(library: &LibraryFixture) -> Vec<String> {
    let reader = library.reader();
    let tracks = reader
        .tracks(&TrackSet::AllAlbums(ArtistScope::All), &Browse::default())
        .unwrap();
    let rows = reader
        .track_rows(&TrackSet::AllAlbums(ArtistScope::All), &Browse::default())
        .unwrap();
    tracks
        .iter()
        .zip(rows)
        .map(|(track, row)| {
            format!(
                "{} {} ({})",
                track.track_no.unwrap_or(0),
                track.audio.codec.short_name(),
                row.alternates
            )
        })
        .collect()
}

fn two_sources(library: &mut LibraryFixture) -> (SourceId, SourceId) {
    (
        library.source("Music", "/music"),
        library.source("NAS", "/nas"),
    )
}

#[test]
fn the_best_copy_is_shown_and_the_rest_hidden() {
    let mut library = LibraryFixture::new();
    let (music, nas) = two_sources(&mut library);
    let mp3 = library.add(music, animals("/music/animals/2.mp3", 2, mp3(320)));
    let flac = library.add(nas, animals("/nas/animals/2.flac", 2, flac()));
    assert_eq!(flags(&library, flac), (true, Some(flac.0)));
    assert_eq!(flags(&library, mp3), (false, Some(flac.0)));
    assert_eq!(shown(&library), ["2 FLAC (1)"]);
    let sources = library.reader().sources().unwrap();
    assert_eq!(
        sources.iter().map(|s| s.hidden_count).collect::<Vec<_>>(),
        [1, 0]
    );
    let all = library
        .reader()
        .tracks(&TrackSet::AllAlbums(ArtistScope::All), &ALL)
        .unwrap();
    assert_eq!(all.len(), 2, "every copy is still there");
}

#[test]
fn removing_the_better_source_promotes_the_other_copy() {
    let mut library = LibraryFixture::new();
    let (music, nas) = two_sources(&mut library);
    let mp3 = library.add(music, animals("/music/animals/2.mp3", 2, mp3(320)));
    library.add(nas, animals("/nas/animals/2.flac", 2, flac()));
    let write = library.write();
    write.remove_source(nas).unwrap();
    write.commit().unwrap();
    assert_eq!(flags(&library, mp3), (true, None));
    assert_eq!(shown(&library), ["2 MP3 (0)"]);
}

#[test]
fn a_better_copy_upgrades_the_track_in_place() {
    let mut library = LibraryFixture::new();
    let (music, nas) = two_sources(&mut library);
    for number in 1..=3 {
        library.add(
            music,
            animals(&format!("/music/animals/{number}.mp3"), number, mp3(320)),
        );
    }
    let album = library
        .reader()
        .albums(ArtistScope::All, &Browse::default())
        .unwrap()[0]
        .id;
    assert_eq!(shown(&library), ["1 MP3 (0)", "2 MP3 (0)", "3 MP3 (0)"]);
    library.add(nas, animals("/nas/animals/2.flac", 2, flac()));
    assert_eq!(
        shown(&library),
        ["1 MP3 (0)", "2 FLAC (1)", "3 MP3 (0)"],
        "the album is complete in mixed formats"
    );
    let albums = library
        .reader()
        .albums(ArtistScope::All, &Browse::default())
        .unwrap();
    assert_eq!(albums.len(), 1);
    assert_eq!(albums[0].id, album, "the same album");
    assert_eq!(albums[0].track_count, 3);
}

#[test]
fn quality_beats_source_priority_and_priority_breaks_ties() {
    let mut library = LibraryFixture::new();
    let (music, nas) = two_sources(&mut library);
    let low = library.add(music, animals("/music/a/1.mp3", 1, mp3(128)));
    let high = library.add(nas, animals("/nas/a/1.mp3", 1, mp3(320)));
    assert_eq!(
        (flags(&library, high).0, flags(&library, low).0),
        (true, false)
    );

    let first = library.add(music, animals("/music/a/3.mp3", 3, mp3(320)));
    let second = library.add(nas, animals("/nas/a/3.mp3", 3, mp3(320)));
    assert_eq!(
        (flags(&library, first).0, flags(&library, second).0),
        (true, false),
        "Music is higher in the list"
    );
}

#[test]
fn recording_ids_only_tell_copies_apart() {
    let mut library = LibraryFixture::new();
    let (music, nas) = two_sources(&mut library);
    let with = |id: &'static str| {
        move |track: &mut Track| track.musicbrainz.recording = Some(id.to_owned())
    };
    // The same recording on a compilation is not a copy.
    let album = library.add(
        music,
        animals("/music/a/2.mp3", 2, mp3(320)).with(with("rec-dogs")),
    );
    let compilation = library.add(
        nas,
        animals("/nas/best/2.flac", 2, flac())
            .album("Echoes")
            .with(with("rec-dogs")),
    );
    assert_eq!(
        (flags(&library, album), flags(&library, compilation)),
        ((true, None), (true, None))
    );

    // Same tags and recording: copies.
    let flac_copy = library.add(
        nas,
        animals("/nas/a/2.flac", 2, flac()).with(with("rec-dogs")),
    );
    assert_eq!(flags(&library, album), (false, Some(flac_copy.0)));
    assert_eq!(flags(&library, compilation), (true, None));

    // Same tags, different recordings.
    let c = library.add(
        music,
        animals("/music/a/3.mp3", 3, mp3(320)).with(with("rec-1")),
    );
    let d = library.add(nas, animals("/nas/a/3.flac", 3, flac()).with(with("rec-2")));
    assert_eq!(
        (flags(&library, c), flags(&library, d)),
        ((true, None), (true, None))
    );
}

#[test]
fn a_retagged_copy_leaves_its_group() {
    let mut library = LibraryFixture::new();
    let (music, nas) = two_sources(&mut library);
    let mp3_id = library.add(music, animals("/music/a/2.mp3", 2, mp3(320)));
    let flac_id = library.add(nas, animals("/nas/a/2.flac", 2, flac()));
    assert!(!flags(&library, mp3_id).0);
    // The same file, re-read with another title.
    let again = library.add(
        music,
        animals("/music/a/2.mp3", 2, mp3(320)).title("Dogs (Live)"),
    );
    assert_eq!(again, mp3_id);
    assert_eq!(flags(&library, mp3_id), (true, None));
    assert_eq!(
        flags(&library, flac_id),
        (true, None),
        "its old group shrank to one"
    );
}

#[test]
fn a_copy_that_loses_its_tags_is_shown() {
    let mut library = LibraryFixture::new();
    let (music, nas) = two_sources(&mut library);
    let mp3_id = library.add(music, animals("/music/a/2.mp3", 2, mp3(320)));
    let flac_id = library.add(nas, animals("/nas/a/2.flac", 2, flac()));
    assert!(!flags(&library, mp3_id).0);
    // The same file, re-read without its tags.
    let again = library.add(music, track("/music/a/2.mp3").audio(mp3(320)));
    assert_eq!(again, mp3_id);
    assert_eq!(flags(&library, mp3_id), (true, None));
    assert_eq!(flags(&library, flac_id), (true, None));
}

#[test]
fn copies_without_core_tags_are_never_duplicates() {
    let mut library = LibraryFixture::new();
    let (music, nas) = two_sources(&mut library);
    let a = library.add(music, track("/music/x/untitled.mp3").audio(mp3(320)));
    let b = library.add(nas, track("/nas/x/untitled.flac").audio(flac()));
    assert_eq!(
        (flags(&library, a), flags(&library, b)),
        ((true, None), (true, None))
    );
}

#[test]
fn json_strings_escape_what_json_requires() {
    assert_eq!(json_strings([].into_iter()), "[]");
    assert_eq!(
        json_strings(["a\u{1F}b", "say \"hi\"", "back\\slash", "é"].into_iter()),
        r#"["a\u001fb","say \"hi\"","back\\slash","é"]"#
    );
}
