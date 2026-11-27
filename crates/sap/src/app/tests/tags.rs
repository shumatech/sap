// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Editing tags from the Library, through the app against a real library (DESIGN.md §3.6a).
//! The library service is faked: the tests write the library as it would, and send its events.

use sap_core::model::{ArtistId, SourceId, TagEdit, TagField, TrackId};
use sap_core::ports::LibraryRead as _;
use sap_library::{Failed, LibraryCommand, TagsProgress, TagsReport, TrackEdits};

use super::*;

/// Pink Floyd's *Animals*: the app, the source, and *Dogs*. The Library starts on Pink Floyd.
fn animals() -> (AppHarness, SourceId, TrackId) {
    let mut harness = AppHarness::new();
    let music = harness.library().source("Music", "/music");
    harness.library().add(
        music,
        library_track("Pink Floyd", "Animals", 1, "Pigs on the Wing"),
    );
    let dogs = harness
        .library()
        .add(music, library_track("Pink Floyd", "Animals", 2, "Dogs"));
    (harness, music, dogs)
}

/// *Dogs* as the library reads it after an edit: its file, with `change` made.
fn dogs_edited(change: impl FnOnce(&mut Track)) -> Track {
    let mut track = library_track("Pink Floyd", "Animals", 2, "Dogs");
    change(&mut track);
    track
}

fn library_event(harness: &mut AppHarness, event: LibraryEvent) {
    harness.event(AppEvent::Library(event));
}

/// The service's events after writing `written` files, `failed` not.
fn written(harness: &mut AppHarness, written: usize, failed: Vec<Failed>) {
    let any = written > 0;
    library_event(
        harness,
        LibraryEvent::TagsWritten(TagsReport { written, failed }),
    );
    if any {
        library_event(harness, LibraryEvent::Changed);
    }
}

#[test]
fn e_edits_a_tracks_title_and_the_highlight_stays_on_it() {
    let (mut harness, music, dogs) = animals();
    harness.keys("right right down e");
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("Edit track"), "{screen}");
    assert!(
        screen.contains("/music/Pink Floyd/Animals/02 Dogs.flac"),
        "{screen}"
    );
    assert!(!screen.contains("Artists       ▏"), "{screen}");
    harness.keys("space ( L i v e ) enter");
    assert_eq!(
        harness.library_commands(),
        [LibraryCommand::WriteTags(vec![TrackEdits::Track {
            track: dogs,
            edits: vec![TagEdit::set(TagField::Title, ["Dogs (Live)"])],
        }])]
    );

    library_event(
        &mut harness,
        LibraryEvent::TagsProgress(TagsProgress { total: 1, done: 0 }),
    );
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("✎ Writing tags 0/1"), "{screen}");

    harness.library().add(
        music,
        dogs_edited(|track| track.title = Some("Dogs (Live)".to_owned())),
    );
    written(&mut harness, 1, Vec::new());
    assert_eq!(harness.toast(), Some(("Wrote 1 file".to_owned(), false)));
    assert_eq!(harness.app().state().tag_write, None);
    // `a` adds the highlighted track, so it shows where the highlight is.
    harness.keys("a");
    assert_eq!(titles(&harness), ["Dogs (Live)"]);
}

#[test]
fn the_highlight_follows_a_track_to_its_new_album() {
    let (mut harness, music, _) = animals();
    harness.keys("right right down e down down down ctrl-u R e m i x enter");
    harness.library().add(
        music,
        dogs_edited(|track| track.album = Some("Remix".to_owned())),
    );
    written(&mut harness, 1, Vec::new());
    // Left behind, the Albums pane would still be on *Animals*, its tracks Pigs.
    harness.keys("a");
    assert_eq!(titles(&harness), ["Dogs"]);
    harness.keys("left a");
    assert_eq!(titles(&harness), ["Dogs", "Dogs"], "on the new album");
}

#[test]
fn a_failure_shows_in_the_toast_and_the_error_view() {
    let (mut harness, _, _) = animals();
    harness.keys("right right e x enter");
    let failure = Failed {
        location: "/music/Pink Floyd/Animals/01 Pigs on the Wing.flac".to_owned(),
        error: "Permission denied (os error 13)".to_owned(),
    };
    written(&mut harness, 1, vec![failure]);
    assert_eq!(
        harness.toast(),
        Some(("Wrote 1 of 2 files; 1 failed (press !)".to_owned(), true))
    );
    let errors: Vec<String> = harness
        .app()
        .state()
        .toasts
        .errors()
        .map(|error| error.text.clone())
        .collect();
    assert_eq!(
        errors,
        [
            "Couldn't write the tags of /music/Pink Floyd/Animals/01 Pigs on the Wing.flac: \
          Permission denied (os error 13)"
        ]
    );
}

#[test]
fn nothing_written_leaves_the_highlight_alone() {
    let (mut harness, music, _) = animals();
    harness.keys("right right down e down down down ctrl-u R e m i x enter");
    let failure = Failed {
        location: "/music/Pink Floyd/Animals/02 Dogs.flac".to_owned(),
        error: "Permission denied (os error 13)".to_owned(),
    };
    written(&mut harness, 0, vec![failure]);
    assert_eq!(
        harness.toast(),
        Some(("Couldn't write 1 file (press !)".to_owned(), true))
    );
    // A rescan later finds the album changed some other way: the highlight stays put.
    harness.library().add(
        music,
        dogs_edited(|track| track.album = Some("Remix".to_owned())),
    );
    library_event(&mut harness, LibraryEvent::Changed);
    harness.keys("a");
    assert_eq!(titles(&harness), ["Pigs on the Wing"]);
}

#[test]
fn the_artists_row_shows_only_for_a_track_whose_credits_differ() {
    let mut harness = AppHarness::new();
    let music = harness.library().source("Music", "/music");
    let mut lucky = library_track(
        "Daft Punk feat. Pharrell Williams",
        "Random Access Memories",
        8,
        "Get Lucky",
    );
    lucky.artists = vec!["Daft Punk".to_owned(), "Pharrell Williams".to_owned()];
    harness.library().add(music, lucky);
    harness.keys("right right e");
    let screen = harness.snapshot(100, 30);
    assert!(
        screen.contains("Artists       ▏Daft Punk; Pharrell Williams"),
        "{screen}"
    );
    harness.keys("down down ctrl-u T h o m a s enter");
    let [LibraryCommand::WriteTags(edits)] = &harness.library_commands()[..] else {
        panic!("no write");
    };
    let [TrackEdits::Track { edits, .. }] = &edits[..] else {
        panic!("not one track");
    };
    assert_eq!(edits, &[TagEdit::set(TagField::Artists, ["Thomas"])]);
}

/// *The Wall*, two tracks from each disc: one genre, a track total per disc.
fn the_wall() -> Vec<Track> {
    [
        (1, 1, "In the Flesh?"),
        (1, 2, "The Thin Ice"),
        (2, 1, "Hey You"),
        (2, 2, "Is There Anybody Out There?"),
    ]
    .into_iter()
    .map(|(disc, number, title)| {
        let mut track = library_track("Pink Floyd", "The Wall", number, title);
        track.locator = Locator::File(
            format!("/music/Pink Floyd/The Wall/{disc}-{number:02} {title}.flac").into(),
        );
        track.disc_no = Some(disc);
        track.track_total = Some(if disc == 1 { 13 } else { 13 - 1 });
        track.genres = vec!["Rock".to_owned()];
        track.year = Some(1979);
        track
    })
    .collect()
}

/// The app with *The Wall* in the library, and its tracks.
fn on_the_wall() -> (AppHarness, SourceId, Vec<TrackId>) {
    let mut harness = AppHarness::new();
    let music = harness.library().source("Music", "/music");
    let tracks = the_wall()
        .into_iter()
        .map(|track| harness.library().add(music, track))
        .collect();
    (harness, music, tracks)
}

/// The edits the one `WriteTags` sent, by track.
fn edits_sent(harness: &mut AppHarness) -> Vec<(TrackId, Vec<TagEdit>)> {
    let writes: Vec<Vec<TrackEdits>> = harness
        .library_commands()
        .into_iter()
        .filter_map(|command| match command {
            LibraryCommand::WriteTags(edits) => Some(edits),
            _ => None,
        })
        .collect();
    let [edits] = &writes[..] else {
        panic!("{} writes", writes.len());
    };
    edits
        .iter()
        .map(|edits| match edits {
            TrackEdits::Track { track, edits } => (*track, edits.clone()),
            TrackEdits::Rename { .. } => panic!("a rename"),
        })
        .collect()
}

#[test]
fn e_on_an_album_shows_the_tags_its_tracks_share() {
    let (mut harness, music, _) = animals();
    let mut pigs = library_track("Pink Floyd", "Animals", 1, "Pigs on the Wing");
    pigs.genres = vec!["Progressive Rock".to_owned()];
    harness.library().add(music, pigs);
    for track in the_wall() {
        harness.library().add(music, track);
    }
    // *The Wall*, with a year, comes first.
    harness.keys("right down e");
    let screen = harness.snapshot(100, 30);
    assert!(
        screen.contains("Animals · Pink Floyd · 2 tracks"),
        "{screen}"
    );
    assert!(
        screen.contains("Genre         ▏multiple values"),
        "{screen}"
    );
    harness.keys("esc up e");
    let screen = harness.snapshot(100, 30);
    for shown in [
        "Edit album",
        "The Wall · Pink Floyd · 4 tracks",
        "Album         ▏The Wall",
        "Year          ▏1979",
        "Genre         ▏Rock",
        "Track total   ▏multiple values",
    ] {
        assert!(screen.contains(shown), "{shown}\n{screen}");
    }
}

#[test]
fn an_album_edit_sends_each_changed_field_to_every_track() {
    let (mut harness, _, tracks) = on_the_wall();
    // Past Album, Edition and Album artist: the year emptied, the track total typed over
    // `multiple values`, the genre left alone.
    harness.keys("right e down down down ctrl-u down down 1 3");
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("2 changes · writes 4 tracks"), "{screen}");
    harness.keys("enter");
    let edits = vec![
        TagEdit::remove(TagField::Year),
        TagEdit::set(TagField::TrackTotal, ["13"]),
    ];
    let expected: Vec<_> = tracks.iter().map(|&track| (track, edits.clone())).collect();
    assert_eq!(edits_sent(&mut harness), expected);

    // `multiple values` typed in then emptied removes the tag from every track.
    let (mut harness, _, tracks) = on_the_wall();
    harness.keys("right e down down down down down x ctrl-u enter");
    let edits = vec![TagEdit::remove(TagField::TrackTotal)];
    let expected: Vec<_> = tracks.iter().map(|&track| (track, edits.clone())).collect();
    assert_eq!(edits_sent(&mut harness), expected);
}

#[test]
fn under_a_filter_every_track_of_the_album_is_edited() {
    let (mut harness, _, tracks) = on_the_wall();
    harness.keys("tab d i s c = 2 enter right");
    let screen = harness.snapshot(100, 30);
    assert!(!screen.contains("In the Flesh?"), "filtered\n{screen}");
    harness.keys("e");
    let screen = harness.snapshot(100, 30);
    assert!(
        screen.contains("The Wall · Pink Floyd · 4 tracks"),
        "{screen}"
    );
    harness.keys("down P i n k space F l o y d enter");
    let edited: Vec<TrackId> = edits_sent(&mut harness)
        .into_iter()
        .map(|(track, _)| track)
        .collect();
    assert_eq!(edited, tracks);
}

#[test]
fn a_changed_album_artist_takes_the_highlight_to_the_album_under_its_new_artist() {
    let (mut harness, music, _) = animals();
    for track in the_wall() {
        harness.library().add(music, track);
    }
    harness.keys("right e down R o g e r space W a t e r s enter");
    for mut track in the_wall() {
        track.album_artist = Some("Roger Waters".to_owned());
        harness.library().add(music, track);
    }
    written(&mut harness, 4, Vec::new());
    // The Albums pane keeps the focus: `a` adds the album.
    harness.keys("a");
    let wall = [
        "In the Flesh?",
        "The Thin Ice",
        "Hey You",
        "Is There Anybody Out There?",
    ];
    assert_eq!(titles(&harness), wall);
    // And the artist is Roger Waters, whose tracks are the album's.
    harness.keys("left a");
    assert_eq!(titles(&harness), [wall, wall].concat());
}

#[test]
fn a_track_with_no_year_shows_none_in_the_list_as_in_its_dialog() {
    let mut harness = AppHarness::new();
    let music = harness.library().source("Music", "/music");
    let mut tagged = library_track("The White Stripes", "Icky Thump", 1, "Icky Thump");
    tagged.year = Some(2007);
    harness.library().add(music, tagged);
    harness.library().add(
        music,
        library_track(
            "The White Stripes",
            "Icky Thump",
            2,
            "You Don't Know What Love Is",
        ),
    );
    harness.keys("right right");
    let screen = harness.snapshot(100, 30);
    let details: Vec<&str> = screen
        .lines()
        .filter(|line| line.contains("4:00 · "))
        .collect();
    let [first, second] = details[..] else {
        panic!("{screen}");
    };
    assert!(first.contains("4:00 · 2007 · FLAC"), "{screen}");
    assert!(
        second.contains("4:00 · FLAC"),
        "not the album's year\n{screen}"
    );
    harness.keys("down e");
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("Year          ▏ "), "{screen}");
}

/// The one artist rename sent: its artist and new name.
fn rename_sent(harness: &mut AppHarness) -> (ArtistId, String) {
    let commands = harness.library_commands();
    let [LibraryCommand::WriteTags(edits)] = &commands[..] else {
        panic!("{commands:?}");
    };
    let [TrackEdits::Rename { artist, name }] = &edits[..] else {
        panic!("{edits:?}");
    };
    (*artist, name.clone())
}

#[test]
fn renaming_an_artist_to_an_existing_name_merges_them_and_the_highlight_follows() {
    let mut harness = AppHarness::new();
    let music = harness.library().source("Music", "/music");
    let lemonade = |number, title| library_track("Beyonce", "Lemonade", number, title);
    harness
        .library()
        .add(music, library_track("ABBA", "Arrival", 1, "Dancing Queen"));
    harness
        .library()
        .add(music, lemonade(1, "Pray You Catch Me"));
    harness.library().add(music, lemonade(2, "Hold Up"));
    harness
        .library()
        .add(music, library_track("Beyoncé", "4", 1, "Halo"));
    let beyonce = harness
        .library()
        .reader()
        .artist_named("Beyonce")
        .unwrap()
        .unwrap();

    harness.keys("down e");
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("Rename artist"), "{screen}");
    assert!(screen.contains("Changes 2 tracks."), "{screen}");
    harness.keys("ctrl-u B e y o n c é");
    let screen = harness.snapshot(100, 30);
    assert!(
        screen.contains("Changes 2 tracks. Beyoncé is already an artist with 1"),
        "{screen}"
    );
    assert!(screen.contains("album, so the two merge."), "{screen}");
    harness.keys("enter");
    assert_eq!(
        rename_sent(&mut harness),
        (beyonce.id, "Beyoncé".to_owned())
    );

    for (number, title) in [(1, "Pray You Catch Me"), (2, "Hold Up")] {
        let mut track = lemonade(number, title);
        track.artist = Some("Beyoncé".to_owned());
        track.artists = vec!["Beyoncé".to_owned()];
        harness.library().add(music, track);
    }
    written(&mut harness, 2, Vec::new());
    // Left behind, the cursor would fall to ABBA.
    harness.keys("a");
    assert_eq!(titles(&harness), ["Halo", "Pray You Catch Me", "Hold Up"]);
}

#[test]
fn a_made_up_various_artists_cant_be_renamed_but_one_in_the_tags_can() {
    let mut harness = AppHarness::new();
    let music = harness.library().source("Music", "/music");
    harness.library().add_album(
        music,
        &[
            library_track("Blur", "Now", 1, "Song 2"),
            library_track("Oasis", "Now", 2, "Wonderwall"),
        ],
    );
    // The album artists: Various Artists alone.
    harness.keys("e");
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("Name ▏Various Artists"), "{screen}");
    assert!(screen.contains("can't be renamed"), "{screen}");
    harness.keys("enter");
    assert_eq!(harness.library_commands(), []);

    let mut tagged = library_track("Moby", "Hits", 1, "Porcelain");
    tagged.album_artist = Some("Various Artists".to_owned());
    harness.library().add(music, tagged);
    harness.event(AppEvent::Library(LibraryEvent::Changed));
    harness.keys("e");
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("Changes 1 track."), "{screen}");
}

#[test]
fn in_the_track_artist_view_a_credited_artist_is_renamed_and_followed() {
    let mut harness = AppHarness::new();
    let music = harness.library().source("Music", "/music");
    let lucky = || {
        let mut track = library_track(
            "Daft Punk feat. Pharrell Williams",
            "Random Access Memories",
            8,
            "Get Lucky",
        );
        track.album_artist = Some("Daft Punk".to_owned());
        track.artists = vec!["Daft Punk".to_owned(), "Pharrell Williams".to_owned()];
        track
    };
    harness.library().add(music, lucky());
    harness.library().add(
        music,
        library_track("Daft Punk", "Homework", 7, "Around the World"),
    );
    // Track artists: Daft Punk, Pharrell Williams.
    harness.keys("t down e");
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("Changes 1 track."), "{screen}");
    harness.keys("ctrl-u P h a r r e l l enter");
    let (_, name) = rename_sent(&mut harness);
    assert_eq!(name, "Pharrell");

    // The credit renamed; *Daft Punk feat. Pharrell Williams* is one value, left as it is.
    let mut renamed = lucky();
    renamed.artists[1] = "Pharrell".to_owned();
    harness.library().add(music, renamed);
    written(&mut harness, 1, Vec::new());
    harness.keys("a");
    assert_eq!(
        titles(&harness),
        ["Get Lucky"],
        "on Pharrell, not Daft Punk"
    );
}
