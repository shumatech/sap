// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::Position;
use sap_core::model::{AudioProperties, BitrateMode, Channels, Codec, TagEdit, TagField};
use sap_core::ports::LibraryRead;
use sap_core::queue::QueueOp;
use sap_core::status::PlayerStatus;

use super::*;
use crate::component::ViewCtx;
use crate::graphics::testing::{FakeArt, blocks_cache, caps};
use crate::graphics::{ArtPainter, Artwork, ArtworkCache, ImageProtocol};
use crate::intent::{CommandTarget, LineEdit, SaveInto, SaveTo};
use crate::keymap::Key;
use crate::snapshot;
use crate::testing::{FakeLibrary, World};
use crate::widgets::Borders;

fn world() -> World {
    let mut world = World::new();
    world.library = FakeLibrary::mockup();
    world
}

fn draw_with(
    view: &mut LibraryView,
    ctx: &ViewCtx<'_>,
    width: u16,
    height: u16,
) -> Terminal<TestBackend> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| view.render(frame, frame.area(), ctx))
        .unwrap();
    terminal
}

fn draw(view: &mut LibraryView, world: &World, width: u16, height: u16) -> String {
    snapshot::describe(
        draw_with(view, &world.ctx(), width, height)
            .backend()
            .buffer(),
    )
}

/// The lines drawn, without styles.
fn text(view: &mut LibraryView, world: &World, width: u16, height: u16) -> Vec<String> {
    let terminal = draw_with(view, &world.ctx(), width, height);
    let buf = terminal.backend().buffer();
    (0..buf.area.height)
        .map(|y| {
            (0..buf.area.width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
        })
        .collect()
}

fn act(view: &mut LibraryView, world: &World, actions: &[Action]) -> Handled {
    let mut handled = Handled::Ignored;
    for &action in actions {
        handled = view.handle(action, &world.ctx());
    }
    handled
}

fn artist(view: &LibraryView) -> Option<&str> {
    view.artists.selected().map(|artist| artist.name.as_str())
}

fn album(view: &LibraryView) -> Option<&str> {
    view.albums.selected().map(|album| album.title.as_str())
}

fn track(view: &LibraryView) -> Option<&str> {
    view.tracks.selected().map(|track| track.title.as_str())
}

/// Puts the cursors on `artist`, `album` (`None`: *All albums*) and `track`.
fn select(view: &mut LibraryView, world: &World, to: (&str, Option<&str>, Option<&str>)) {
    let ctx = world.ctx();
    view.refresh(LibraryPane::Tracks, &ctx);
    let (artist_name, album_title, track_title) = to;
    let at = view
        .artists
        .rows()
        .iter()
        .position(|row| row.name == artist_name)
        .unwrap();
    view.artists.list.select(at + 1, view.artists.len());
    view.moved_in(LibraryPane::Artists);
    view.refresh(LibraryPane::Tracks, &ctx);
    let at = album_title.map_or(0, |title| {
        1 + view
            .albums
            .rows()
            .iter()
            .position(|row| row.title == title)
            .unwrap()
    });
    view.albums.list.select(at, view.albums.len());
    view.moved_in(LibraryPane::Albums);
    view.refresh(LibraryPane::Tracks, &ctx);
    if let Some(title) = track_title {
        let at = view
            .tracks
            .rows()
            .iter()
            .position(|row| row.title == title)
            .unwrap();
        view.tracks.list.select(at, view.tracks.len());
    }
}

/// Plays the library's track called `title`.
fn play(world: &mut World, title: &str) {
    let set = TrackSet::AllAlbums(ArtistScope::All);
    let track = world
        .library
        .tracks(&set, &Browse::default())
        .unwrap()
        .into_iter()
        .find(|track| track.title.as_deref() == Some(title))
        .unwrap();
    world.queue.apply(QueueOp::Append(vec![Arc::new(track)]));
    world.play(0, Duration::from_secs(161));
}

#[test]
fn snapshot_library_mockups() {
    let mut out = String::new();
    for borders in [Borders::Full, Borders::Minimal] {
        let mut world = world();
        world.ui.borders = borders;
        play(&mut world, "Wish You Were Here");

        // Artwork style with the Albums pane focused (no artwork in tests: see below).
        let mut view = LibraryView::default();
        select(
            &mut view,
            &world,
            ("Pink Floyd", Some("Wish You Were Here"), None),
        );
        view.focus = LibraryPane::Albums;
        let _ = writeln!(
            out,
            "{borders:?}: artwork style\n{}",
            draw(&mut view, &world, 100, 20)
        );

        // Text style with the Artists pane focused.
        let mut view = LibraryView::default();
        for pane in [
            LibraryPane::Artists,
            LibraryPane::Albums,
            LibraryPane::Tracks,
        ] {
            view.set_style(pane, EntryStyle::Text);
        }
        select(&mut view, &world, ("Pink Floyd", Some("Animals"), None));
        let _ = writeln!(
            out,
            "{borders:?}: text style\n{}",
            draw(&mut view, &world, 100, 12)
        );

        // *All albums* in two-line tracks, the Tracks pane focused.
        let mut view = LibraryView::default();
        view.set_style(LibraryPane::Artists, EntryStyle::Text);
        view.set_style(LibraryPane::Albums, EntryStyle::Text);
        select(&mut view, &world, ("Pink Floyd", None, Some("Time")));
        view.focus = LibraryPane::Tracks;
        let _ = writeln!(
            out,
            "{borders:?}: all albums\n{}",
            draw(&mut view, &world, 100, 14)
        );
    }
    insta::assert_snapshot!(out);
}

#[test]
fn snapshot_artwork_entries() {
    let mut cache = blocks_cache(Arc::new(FakeArt::default()));
    let world = world();
    let mut view = LibraryView::default();
    let mut frame = |cache: &ArtworkCache| {
        let painter = ArtPainter::new(cache);
        let ctx = ViewCtx {
            art: Some(&painter),
            ..world.ctx()
        };
        let terminal = draw_with(&mut view, &ctx, 80, 12);
        (
            snapshot::describe(terminal.backend().buffer()),
            painter.into_used(),
        )
    };
    let (pending, used) = frame(&cache);
    cache.update(used);
    while cache.poll() {}
    let (ready, _) = frame(&cache);
    insta::assert_snapshot!(format!("pending\n{pending}\nready\n{ready}"));
}

/// The cursor rows of a sixel list, drawn twice so the images are ready the second time.
fn sixel_frames(world: &World, height: u16) -> Buffer {
    let mut cache = ArtworkCache::synchronous(Arc::new(FakeArt::default()));
    cache.configure(Some(Artwork::Image(ImageProtocol::Sixel)), &caps());
    let mut view = LibraryView::default();
    let mut frame = |cache: &ArtworkCache| {
        let painter = ArtPainter::new(cache);
        let ctx = ViewCtx {
            art: Some(&painter),
            ..world.ctx()
        };
        let terminal = draw_with(&mut view, &ctx, 80, height);
        (terminal.backend().buffer().clone(), painter.into_used())
    };
    let (_, used) = frame(&cache);
    cache.update(used);
    while cache.poll() {}
    frame(&cache).0
}

#[test]
fn an_image_entry_cut_off_at_the_bottom_shows_its_top() {
    let mut world = world();
    // Album 1 (Led Zeppelin IV) has an image; album 2 (Led Zeppelin II), earlier, comes first
    // and has the cursor.
    world.library = FakeLibrary::default();
    world.library.add(
        "Led Zeppelin",
        "Led Zeppelin IV",
        1971,
        &[(1, "Black Dog", 296)],
    );
    world.library.add(
        "Led Zeppelin",
        "Led Zeppelin II",
        1969,
        &[(1, "Whole Lotta Love", 334)],
    );
    // Rows: the filter row, the top border, *All albums* and the two albums (3 lines each):
    // album 1's art starts at y 8 and is whole in 13 lines, cut off in 10.
    let whole = sixel_frames(&world, 13);
    let art_x = (0..whole.area.width)
        .find(|&x| whole[(x, 8)].symbol().starts_with('\x1b'))
        .expect("the image, whole");
    let cut = sixel_frames(&world, 10);
    let top = cut[(art_x, 8)].symbol();
    assert!(top.starts_with('\x1b'), "an image, cut off: {top:?}");
    assert_ne!(
        top,
        whole[(art_x, 8)].symbol(),
        "its top rows, not the whole"
    );
}

#[test]
fn the_cursors_start_on_the_first_artist_album_and_track() {
    let world = world();
    let mut view = LibraryView::default();
    draw(&mut view, &world, 100, 20);
    assert_eq!(artist(&view), Some("Daft Punk"));
    assert_eq!(album(&view), Some("Random Access Memories"));
    assert_eq!(track(&view), Some("Give Life Back to Music"));
    assert_eq!(view.focus(), LibraryPane::Artists);
    assert_eq!(view.context(), KeyContext::LibraryArtists);
}

#[test]
fn moving_in_a_pane_updates_the_panes_to_its_right() {
    let world = world();
    let mut view = LibraryView::default();
    act(&mut view, &world, &[Action::Down]);
    assert_eq!(artist(&view), Some("Led Zeppelin"));
    draw(&mut view, &world, 100, 20);
    assert_eq!(album(&view), Some("Led Zeppelin IV"));
    assert_eq!(track(&view), Some("Black Dog"));

    act(&mut view, &world, &[Action::FocusRight, Action::Down]);
    assert_eq!(album(&view), Some("Physical Graffiti"));
    draw(&mut view, &world, 100, 20);
    assert_eq!(track(&view), Some("Custard Pie"));

    // Up from the first album reaches *All albums*, and the tracks are every one of the artist's.
    act(&mut view, &world, &[Action::Up, Action::Up]);
    assert_eq!(album(&view), None);
    draw(&mut view, &world, 100, 20);
    assert_eq!(view.tracks.rows().len(), 4);
    assert_eq!(view.albums.position(), "All");

    // A new artist starts its albums at the first.
    act(&mut view, &world, &[Action::FocusLeft, Action::Down]);
    draw(&mut view, &world, 100, 20);
    assert_eq!(artist(&view), Some("Pink Floyd"));
    assert_eq!(album(&view), Some("Meddle"));
}

#[test]
fn home_reaches_all_artists() {
    let world = world();
    let mut view = LibraryView::default();
    act(&mut view, &world, &[Action::Bottom]);
    assert_eq!(artist(&view), Some("The Who"));
    act(&mut view, &world, &[Action::Top]);
    assert_eq!(artist(&view), None);
    draw(&mut view, &world, 100, 20);
    assert_eq!(view.artists.position(), "All");
    // Every album, by album artist and then year.
    let albums: Vec<&str> = view
        .albums
        .rows()
        .iter()
        .map(|row| row.title.as_str())
        .collect();
    assert_eq!(
        albums[..3],
        [
            "Random Access Memories",
            "Led Zeppelin IV",
            "Physical Graffiti"
        ]
    );
    // `↑` wraps.
    act(&mut view, &world, &[Action::Up]);
    assert_eq!(artist(&view), Some("The Who"));
}

#[test]
fn held_keys_read_only_the_focused_pane() {
    let world = world();
    let mut view = LibraryView::default();
    draw(&mut view, &world, 100, 20);
    let reads = world.library.reads.get();
    act(
        &mut view,
        &world,
        &[Action::Down, Action::Down, Action::Down],
    );
    assert_eq!(
        world.library.reads.get(),
        reads,
        "the artists are already read"
    );
    draw(&mut view, &world, 100, 20);
    // The albums, their totals and the tracks: once each.
    assert_eq!(world.library.reads.get() - reads, 3);
    assert_eq!(artist(&view), Some("Rush"));
    assert_eq!(track(&view), Some("Tom Sawyer"));
}

#[test]
fn focus_moves_between_the_panes() {
    let world = world();
    let mut view = LibraryView::default();
    let contexts = [
        (Action::FocusLeft, KeyContext::LibraryArtists),
        (Action::FocusRight, KeyContext::LibraryAlbums),
        (Action::FocusRight, KeyContext::LibraryTracks),
        (Action::FocusRight, KeyContext::LibraryTracks),
        (Action::FocusLeft, KeyContext::LibraryAlbums),
    ];
    for (action, context) in contexts {
        assert_eq!(act(&mut view, &world, &[action]), Handled::Consumed);
        assert_eq!(view.context(), context, "after {action:?}");
    }
    assert_eq!(act(&mut view, &world, &[Action::Delete]), Handled::Ignored);
}

#[test]
fn v_cycles_the_focused_panes_style() {
    let world = world();
    let mut view = LibraryView::default();
    // Without artwork: one line, or three.
    act(&mut view, &world, &[Action::FocusRight, Action::CycleView]);
    assert_eq!(view.style(LibraryPane::Albums), EntryStyle::Text);
    assert_eq!(view.style(LibraryPane::Artists), EntryStyle::Artwork);
    assert_eq!(view.style(LibraryPane::Tracks), EntryStyle::Details);
    act(&mut view, &world, &[Action::CycleView]);
    assert_eq!(view.style(LibraryPane::Albums), EntryStyle::Details);
    act(&mut view, &world, &[Action::CycleView]);
    assert_eq!(view.style(LibraryPane::Albums), EntryStyle::Text);
}

#[test]
fn v_cycles_through_three_styles_with_artwork() {
    let cache = blocks_cache(Arc::new(FakeArt::default()));
    let painter = ArtPainter::new(&cache);
    let world = world();
    let mut view = LibraryView::default();
    // Drawn with artwork; keys come without the painter, as they do in the app.
    let ctx = ViewCtx {
        art: Some(&painter),
        ..world.ctx()
    };
    draw_with(&mut view, &ctx, 80, 12);
    let mut styles = Vec::new();
    for _ in 0..4 {
        assert_eq!(
            act(&mut view, &world, &[Action::CycleView]),
            Handled::Consumed
        );
        styles.push(view.style(LibraryPane::Artists));
    }
    assert_eq!(
        styles,
        [
            EntryStyle::Text,
            EntryStyle::Details,
            EntryStyle::Artwork,
            EntryStyle::Text
        ]
    );
}

#[test]
fn v_cycles_tracks_through_three_styles_without_artwork() {
    let world = world();
    let mut view = LibraryView {
        focus: LibraryPane::Tracks,
        ..LibraryView::default()
    };
    // Two lines to start, then three, one, two.
    let mut styles = vec![view.style(LibraryPane::Tracks)];
    for _ in 0..3 {
        act(&mut view, &world, &[Action::CycleView]);
        styles.push(view.style(LibraryPane::Tracks));
    }
    assert_eq!(
        styles,
        [
            EntryStyle::Details,
            EntryStyle::Artwork,
            EntryStyle::Text,
            EntryStyle::Details
        ]
    );
}

#[test]
fn snapshot_three_line_tracks() {
    let mut world = world();
    // Every genre and the whole format, with its hidden copy after it.
    world.library.set_genres(
        "Wish You Were Here",
        &[
            "Progressive Rock",
            "Psychedelic Rock",
            "Art Rock",
            "Folk Rock",
        ],
    );
    world.library.set_audio(
        "Wish You Were Here",
        &AudioProperties {
            bitrate_kbps: Some(1011),
            bitrate_mode: BitrateMode::Variable,
            sample_rate: Some(44_100),
            bit_depth: Some(16),
            channels: Some(Channels::Stereo),
            ..AudioProperties::new(Codec::Flac)
        },
    );
    let mut view = LibraryView::default();
    view.set_style(LibraryPane::Artists, EntryStyle::Text);
    view.set_style(LibraryPane::Albums, EntryStyle::Text);
    view.set_style(LibraryPane::Tracks, EntryStyle::Artwork);
    view.focus = LibraryPane::Tracks;
    select(
        &mut view,
        &world,
        ("Pink Floyd", Some("Wish You Were Here"), None),
    );
    let album = draw(&mut view, &world, 200, 20);
    select(&mut view, &world, ("Pink Floyd", None, Some("Time")));
    let all = draw(&mut view, &world, 120, 14);
    insta::assert_snapshot!(format!("album\n{album}\nall albums\n{all}"));
}

#[test]
fn snapshot_details_entries() {
    // Artwork on, but the Artists and Albums panes leave it out.
    let cache = blocks_cache(Arc::new(FakeArt::default()));
    let painter = ArtPainter::new(&cache);
    let world = world();
    let ctx = ViewCtx {
        art: Some(&painter),
        ..world.ctx()
    };
    let mut view = LibraryView::default();
    view.set_style(LibraryPane::Artists, EntryStyle::Details);
    view.set_style(LibraryPane::Albums, EntryStyle::Details);
    view.set_style(LibraryPane::Tracks, EntryStyle::Details);
    let terminal = draw_with(&mut view, &ctx, 80, 12);
    insta::assert_snapshot!(snapshot::describe(terminal.backend().buffer()));
}

#[test]
fn t_switches_to_track_artists_and_back() {
    let world = world();
    let mut view = LibraryView::default();
    select(&mut view, &world, ("Pink Floyd", Some("Animals"), None));
    act(&mut view, &world, &[Action::ToggleArtists]);
    assert_eq!(view.artist_view(), ArtistView::Track);
    draw(&mut view, &world, 100, 20);
    // The same artist and album.
    assert_eq!(artist(&view), Some("Pink Floyd"));
    assert_eq!(album(&view), Some("Animals"));
    let names: Vec<&str> = view
        .artists
        .rows()
        .iter()
        .map(|row| row.name.as_str())
        .collect();
    assert!(names.contains(&"Daft Punk feat. Pharrell Williams"));
    let lines = text(&mut view, &world, 100, 20);
    assert!(lines[1].contains("Track artists"), "{}", lines[1]);

    act(&mut view, &world, &[Action::ToggleArtists]);
    assert_eq!(view.artist_view(), ArtistView::Album);
    let lines = text(&mut view, &world, 100, 20);
    assert!(lines[1].contains("┏ Artists ━"), "{}", lines[1]);
}

#[test]
fn a_track_artist_shows_the_albums_they_are_on_narrowed_to_their_tracks() {
    let world = world();
    let mut view = LibraryView::new(LibraryOptions {
        artists: ArtistView::Track,
        ..LibraryOptions::default()
    });
    select(
        &mut view,
        &world,
        (
            "Daft Punk feat. Pharrell Williams",
            Some("Random Access Memories"),
            None,
        ),
    );
    let titles: Vec<&str> = view
        .tracks
        .rows()
        .iter()
        .map(|row| row.title.as_str())
        .collect();
    assert_eq!(titles, ["Get Lucky"]);
}

#[test]
fn tall_entries_take_one_line_in_a_narrow_pane() {
    let world = world();
    let mut view = LibraryView::default();
    // 3 : 3 : 4 of 60 columns: the Artists and Albums panes are 18 wide.
    let lines = text(&mut view, &world, 60, 8);
    assert!(lines[3].contains("Daft Punk"), "{}", lines[3]);
    assert!(lines[4].contains("Led Zeppelin"), "{}", lines[4]);
    assert_eq!(view.style(LibraryPane::Artists), EntryStyle::Artwork);
    // Wider, three lines.
    let lines = text(&mut view, &world, 80, 12);
    assert!(lines[3].contains("1 album"), "{}", lines[3]);
}

#[test]
fn the_view_follows_the_library() {
    let mut world = world();
    let mut view = LibraryView::default();
    select(
        &mut view,
        &world,
        (
            "Pink Floyd",
            Some("Wish You Were Here"),
            Some("Have a Cigar"),
        ),
    );
    // Unchanged, nothing is read again.
    let reads = world.library.reads.get();
    draw(&mut view, &world, 100, 20);
    assert_eq!(world.library.reads.get(), reads);

    // Another album goes: everything stays where it was.
    world.library.remove_album("Meddle");
    world.library_version += 1;
    draw(&mut view, &world, 100, 20);
    assert_eq!(
        (artist(&view), album(&view), track(&view)),
        (
            Some("Pink Floyd"),
            Some("Wish You Were Here"),
            Some("Have a Cigar")
        )
    );
    assert_eq!(view.albums.position(), "2/3");

    // The album goes: the first is shown.
    world.library.remove_album("Wish You Were Here");
    world.library_version += 1;
    draw(&mut view, &world, 100, 20);
    assert_eq!(album(&view), Some("The Dark Side of the Moon"));
    assert_eq!(track(&view), Some("Breathe (In the Air)"));
}

#[test]
fn snapshot_empty_library_and_read_errors() {
    let mut out = String::new();
    for borders in [Borders::Full, Borders::Minimal] {
        let mut world = World::new();
        world.ui.borders = borders;
        let mut view = LibraryView::default();
        let _ = writeln!(
            out,
            "{borders:?}: empty\n{}",
            draw(&mut view, &world, 100, 7)
        );
        world.library = FakeLibrary::mockup();
        world.library.fail = true;
        world.library_version += 1;
        let _ = writeln!(
            out,
            "{borders:?}: unreadable\n{}",
            draw(&mut view, &world, 100, 5)
        );
    }
    insta::assert_snapshot!(out);
}

#[test]
fn enter_in_an_empty_library_opens_sources() {
    let world = World::new();
    let mut view = LibraryView::default();
    assert_eq!(
        act(&mut view, &world, &[Action::Activate]),
        Handled::Intent(Intent::Show(ManagerMode::Sources))
    );
    assert_eq!(act(&mut view, &world, &[Action::Down]), Handled::Ignored);
}

#[test]
fn the_playing_track_is_marked() {
    let mut world = world();
    play(&mut world, "Have a Cigar");
    let mut view = LibraryView::default();
    view.set_style(LibraryPane::Tracks, EntryStyle::Text);
    select(
        &mut view,
        &world,
        ("Pink Floyd", Some("Wish You Were Here"), None),
    );
    let lines = text(&mut view, &world, 100, 12);
    assert!(
        lines.iter().any(|line| line.contains("▶3  Have a Cigar")),
        "{lines:#?}"
    );
    // Not once it's stopped.
    world.status = PlayerStatus::default();
    let lines = text(&mut view, &world, 100, 12);
    assert!(lines.iter().all(|line| !line.contains('▶')), "{lines:#?}");
}

/// *The Wall* on two discs, and *Animals*, all on disc 1 but for one track with no disc number.
fn discs() -> World {
    let mut world = World::new();
    world.library.add(
        "Pink Floyd",
        "The Wall",
        1979,
        &[
            (1, "In the Flesh?", 196),
            (4, "Mother", 334),
            (1, "Hey You", 280),
            (6, "Comfortably Numb", 383),
        ],
    );
    world.library.add(
        "Pink Floyd",
        "Animals",
        1977,
        &[(1, "Pigs on the Wing 1", 85), (2, "Dogs", 1023)],
    );
    for (title, disc) in [
        ("In the Flesh?", 1),
        ("Mother", 1),
        ("Hey You", 2),
        ("Comfortably Numb", 2),
        ("Pigs on the Wing 1", 1),
    ] {
        world.library.set_disc(title, Some(disc));
    }
    world
}

/// The Tracks pane's lines (the rightmost of the three, at 100 columns), trimmed.
fn track_lines(view: &mut LibraryView, world: &World) -> Vec<String> {
    text(view, world, 100, 14)
        .iter()
        .skip(2)
        .map(|line| {
            line.chars()
                .skip(60)
                .collect::<String>()
                .trim_matches(|c: char| c == '│' || c == '┃' || c.is_whitespace())
                .to_owned()
        })
        .take_while(|line| !line.starts_with('└') && !line.starts_with('┗'))
        .collect()
}

#[test]
fn each_disc_of_an_album_with_more_than_one_has_a_heading() {
    let world = discs();
    let mut view = LibraryView::default();
    view.set_style(LibraryPane::Tracks, EntryStyle::Text);
    select(&mut view, &world, ("Pink Floyd", Some("The Wall"), None));
    let lines = track_lines(&mut view, &world);
    assert_eq!(
        lines[..6],
        [
            "Disc 1",
            "▸ 1  In the Flesh?",
            "4  Mother",
            "Disc 2",
            "1  Hey You",
            "6  Comfortably Numb",
        ],
        "{lines:#?}"
    );
    // The cursor goes from the last track of disc 1 to the first of disc 2.
    view.focus = LibraryPane::Tracks;
    act(&mut view, &world, &[Action::Down, Action::Down]);
    assert_eq!(track(&view), Some("Hey You"));
    act(&mut view, &world, &[Action::Up]);
    assert_eq!(track(&view), Some("Mother"));

    // Two lines: the heading still takes one.
    view.set_style(LibraryPane::Tracks, EntryStyle::Details);
    act(&mut view, &world, &[Action::Top]);
    let lines = track_lines(&mut view, &world);
    assert_eq!(lines[0], "Disc 1", "{lines:#?}");
    assert!(lines[1].contains("In the Flesh?"), "{lines:#?}");
    assert!(
        lines[2].starts_with('▌') && lines[2].contains("3:16"),
        "{lines:#?}"
    );

    // One disc, its unnumbered track counted as disc 1: no headings.
    select(&mut view, &world, ("Pink Floyd", Some("Animals"), None));
    let lines = track_lines(&mut view, &world);
    assert!(
        lines.iter().all(|line| !line.contains("Disc")),
        "{lines:#?}"
    );
}

#[test]
fn under_all_albums_a_track_says_its_disc_instead() {
    let world = discs();
    let mut view = LibraryView::default();
    select(&mut view, &world, ("Pink Floyd", None, None));
    let lines = text(&mut view, &world, 200, 30);
    let all = lines.join("\n");
    let heading = |line: &String| line.split(['│', '┃']).any(|pane| pane.trim() == "Disc 1");
    assert!(!lines.iter().any(heading), "no headings: {all}");
    assert!(all.contains("The Wall (1979) · Disc 2 · 4:40"), "{all}");
    assert!(
        all.contains("Animals (1977) · 1:25"),
        "a single disc: {all}"
    );

    view.set_style(LibraryPane::Tracks, EntryStyle::Text);
    let all = text(&mut view, &world, 200, 30).join("\n");
    assert!(all.contains("Hey You · The Wall · Disc 2"), "{all}");
    assert!(all.contains("Dogs · Animals "), "{all}");
}

#[test]
fn quick_find_leaves_the_disc_headings_out() {
    let world = discs();
    let mut view = LibraryView::default();
    view.set_style(LibraryPane::Tracks, EntryStyle::Text);
    select(&mut view, &world, ("Pink Floyd", Some("The Wall"), None));
    view.focus = LibraryPane::Tracks;
    find(&mut view, &world, "o");
    let lines = track_lines(&mut view, &world);
    assert!(
        lines.iter().all(|line| !line.contains("Disc")),
        "{lines:#?}"
    );
    assert!(
        lines.iter().any(|line| line.contains("Hey You")),
        "{lines:#?}"
    );
}

#[test]
fn tracks_without_credited_artists_still_show_under_all_artists() {
    let mut world = World::new();
    world
        .library
        .add("Rush", "Moving Pictures", 1981, &[(1, "Tom Sawyer", 276)]);
    world.library.uncredit();
    let mut view = LibraryView::new(LibraryOptions {
        artists: ArtistView::Track,
        ..LibraryOptions::default()
    });
    let lines = text(&mut view, &world, 100, 12).join("\n");
    assert!(!lines.contains("empty"), "{lines}");
    assert!(lines.contains("Tom Sawyer"), "{lines}");
}

/// The intent `action` asks for.
fn intent(view: &mut LibraryView, world: &World, action: Action) -> Intent {
    match act(view, world, &[action]) {
        Handled::Intent(intent) => intent,
        other => panic!("{action:?}: {other:?}"),
    }
}

fn tracks(set: TrackSet) -> LibraryTracks {
    LibraryTracks {
        set,
        browse: Browse::default(),
    }
}

#[test]
fn enter_and_add_keys_take_the_focused_entry() {
    let world = world();
    let mut view = LibraryView::default();
    select(
        &mut view,
        &world,
        (
            "Pink Floyd",
            Some("Wish You Were Here"),
            Some("Have a Cigar"),
        ),
    );
    let floyd = view.artists.selected().unwrap().id;
    let wish = view.albums.selected().unwrap().id;
    let cigar = view.tracks.selected().unwrap().id;
    let everything = TrackSet::AllAlbums(ArtistScope::AlbumArtist(floyd));

    view.focus = LibraryPane::Artists;
    assert_eq!(
        intent(&mut view, &world, Action::Activate),
        Intent::Play {
            tracks: tracks(everything.clone()),
            at: Where::Replace,
            from: None,
        },
        "an artist: all their tracks, in the queue's place"
    );
    for (action, at) in [
        (Action::Append, Where::End),
        (Action::Prepend, Where::Start),
        (Action::PlayNext, Where::Next),
    ] {
        assert_eq!(
            intent(&mut view, &world, action),
            Intent::Enqueue {
                tracks: tracks(everything.clone()),
                at,
            },
            "{action:?}"
        );
    }

    view.focus = LibraryPane::Albums;
    let album = TrackSet::Album {
        album: wish,
        artist: ArtistScope::AlbumArtist(floyd),
    };
    assert_eq!(
        intent(&mut view, &world, Action::Append),
        Intent::Enqueue {
            tracks: tracks(album),
            at: Where::End,
        },
        "an album: its tracks"
    );
    view.focus = LibraryPane::Tracks;
    assert_eq!(
        intent(&mut view, &world, Action::Append),
        Intent::Enqueue {
            tracks: tracks(TrackSet::Tracks(vec![cigar])),
            at: Where::End,
        },
        "a track: itself"
    );

    // The *All* entries: everything in scope.
    view.focus = LibraryPane::Albums;
    act(&mut view, &world, &[Action::Top]);
    assert_eq!(
        intent(&mut view, &world, Action::Append),
        Intent::Enqueue {
            tracks: tracks(everything),
            at: Where::End,
        },
        "All albums"
    );
    view.focus = LibraryPane::Artists;
    act(&mut view, &world, &[Action::Top]);
    assert_eq!(
        intent(&mut view, &world, Action::Append),
        Intent::Enqueue {
            tracks: tracks(TrackSet::AllAlbums(ArtistScope::All)),
            at: Where::End,
        },
        "All artists"
    );
}

#[test]
fn library_enter_says_where_enter_puts_the_tracks() {
    let world = world();
    let view_with = |enter| {
        let mut view = LibraryView::new(LibraryOptions {
            enter,
            all_copies: true,
            ..LibraryOptions::default()
        });
        select(
            &mut view,
            &world,
            ("Rush", Some("Moving Pictures"), Some("YYZ")),
        );
        view
    };
    let mut view = view_with(Enter::Replace);
    let rush = view.artists.selected().unwrap().id;
    let pictures = view.albums.selected().unwrap().id;
    let yyz = view.tracks.selected().unwrap().id;
    let album = TrackSet::Album {
        album: pictures,
        artist: ArtistScope::AlbumArtist(rush),
    };
    let every_copy = |set| LibraryTracks {
        set,
        browse: Browse {
            all_copies: true,
            ..Browse::default()
        },
    };
    view.focus = LibraryPane::Tracks;
    assert_eq!(
        intent(&mut view, &world, Action::Activate),
        Intent::Play {
            tracks: every_copy(album.clone()),
            at: Where::Replace,
            from: Some(yyz),
        },
        "a track brings its pane, and plays from itself"
    );
    view.focus = LibraryPane::Albums;
    assert_eq!(
        intent(&mut view, &world, Action::Activate),
        Intent::Play {
            tracks: every_copy(album),
            at: Where::Replace,
            from: None,
        }
    );

    let mut view = view_with(Enter::Append);
    view.focus = LibraryPane::Tracks;
    assert_eq!(
        intent(&mut view, &world, Action::Activate),
        Intent::Play {
            tracks: every_copy(TrackSet::Tracks(vec![yyz])),
            at: Where::End,
            from: None,
        },
        "append: a track is itself"
    );

    let mut view = view_with(Enter::Next);
    view.focus = LibraryPane::Tracks;
    assert_eq!(
        intent(&mut view, &world, Action::Activate),
        Intent::Play {
            tracks: every_copy(TrackSet::Tracks(vec![yyz])),
            at: Where::Next,
            from: None,
        }
    );
}

#[test]
fn nothing_is_played_from_an_unreadable_library() {
    let mut world = world();
    world.library.fail = true;
    let mut view = LibraryView::default();
    for action in [
        Action::Activate,
        Action::Append,
        Action::Prepend,
        Action::PlayNext,
        Action::Reveal,
    ] {
        assert_eq!(
            act(&mut view, &world, &[action]),
            Handled::Ignored,
            "{action:?}"
        );
    }
}

#[test]
fn c_reveals_the_playing_track() {
    let mut world = world();
    let mut view = LibraryView::default();
    act(&mut view, &world, &[Action::Down]);
    assert_eq!(
        act(&mut view, &world, &[Action::Reveal]),
        Handled::Consumed,
        "nothing playing: nothing to do"
    );
    assert_eq!(view.focus(), LibraryPane::Artists);

    play(&mut world, "Get Lucky");
    act(&mut view, &world, &[Action::Reveal]);
    assert_eq!(view.focus(), LibraryPane::Tracks);
    assert_eq!(artist(&view), Some("Daft Punk"));
    assert_eq!(album(&view), Some("Random Access Memories"));
    assert_eq!(track(&view), Some("Get Lucky"));

    // In the track-artist view, the credited artist.
    let mut view = LibraryView::new(LibraryOptions {
        artists: ArtistView::Track,
        ..LibraryOptions::default()
    });
    act(&mut view, &world, &[Action::Reveal]);
    assert_eq!(artist(&view), Some("Daft Punk feat. Pharrell Williams"));
    assert_eq!(album(&view), Some("Random Access Memories"));
    assert_eq!(track(&view), Some("Get Lucky"));
}

#[test]
fn a_revealed_track_whose_artist_isnt_listed_is_found_under_all_artists() {
    let mut world = world();
    play(&mut world, "Tom Sawyer");
    world.library.uncredit();
    let mut view = LibraryView::new(LibraryOptions {
        artists: ArtistView::Track,
        ..LibraryOptions::default()
    });
    act(&mut view, &world, &[Action::Reveal]);
    assert_eq!(artist(&view), None, "All artists");
    assert_eq!(album(&view), Some("Moving Pictures"));
    assert_eq!(track(&view), Some("Tom Sawyer"));
}

#[test]
fn snapshot_narrow_library() {
    let mut out = String::new();
    let mut world = world();
    play(&mut world, "Wish You Were Here");
    let mut view = LibraryView::default();
    view.set_style(LibraryPane::Tracks, EntryStyle::Text);
    select(
        &mut view,
        &world,
        ("Pink Floyd", Some("Wish You Were Here"), None),
    );
    let _ = writeln!(
        out,
        "60 columns: every pane\n{}",
        draw(&mut view, &world, 60, 10)
    );
    for (pane, borders) in [
        (LibraryPane::Artists, Borders::Full),
        (LibraryPane::Albums, Borders::Full),
        (LibraryPane::Tracks, Borders::Full),
        (LibraryPane::Tracks, Borders::Minimal),
    ] {
        view.focus = pane;
        world.ui.borders = borders;
        let _ = writeln!(
            out,
            "59 columns, {pane:?} focused, {borders:?} borders\n{}",
            draw(&mut view, &world, 59, 10)
        );
    }
    insta::assert_snapshot!(out);
}

/// The narrow view's title row.
fn title(view: &mut LibraryView, world: &World) -> String {
    text(view, world, 40, 10)[1].clone()
}

#[test]
fn right_drills_in_and_left_goes_back_up() {
    let world = world();
    let mut view = LibraryView::default();
    assert!(title(&mut view, &world).contains(" Artists "));
    act(&mut view, &world, &[Action::FocusRight]);
    assert!(title(&mut view, &world).contains(" Daft Punk "));
    act(&mut view, &world, &[Action::FocusRight]);
    assert!(
        title(&mut view, &world).contains(" Daft Punk › Random Access Memories "),
        "{}",
        title(&mut view, &world)
    );
    act(
        &mut view,
        &world,
        &[Action::FocusLeft, Action::Top, Action::FocusRight],
    );
    assert!(
        title(&mut view, &world).contains(" Daft Punk › All albums "),
        "{}",
        title(&mut view, &world)
    );
    act(&mut view, &world, &[Action::FocusLeft, Action::FocusLeft]);
    act(&mut view, &world, &[Action::Top, Action::FocusRight]);
    assert!(title(&mut view, &world).contains(" All artists "));
    act(&mut view, &world, &[Action::FocusLeft, Action::FocusLeft]);
    assert!(
        title(&mut view, &world).contains(" Artists "),
        "← stops at the Artists pane"
    );
}

#[test]
fn reveal_while_narrow_shows_the_tracks_pane() {
    let mut world = world();
    play(&mut world, "Get Lucky");
    let mut view = LibraryView::default();
    act(&mut view, &world, &[Action::Reveal]);
    let lines = text(&mut view, &world, 40, 10);
    assert!(lines[1].contains("Daft Punk › Random Access"), "{lines:#?}");
    assert!(
        lines.iter().any(|line| line.contains("Get Lucky")),
        "{lines:#?}"
    );
    assert_eq!(track(&view), Some("Get Lucky"));
}

/// Focuses the filter bar and types `text` into it, at the world's time.
fn type_filter(view: &mut LibraryView, world: &World, text: &str) {
    if !view.is_filtering() {
        act(view, world, &[Action::SwitchFocus]);
    }
    for c in text.chars() {
        assert_eq!(view.key(KeyChord::char(c), &world.ctx()), Handled::Consumed);
    }
}

fn artist_names(view: &mut LibraryView, world: &World) -> Vec<String> {
    view.refresh(LibraryPane::Tracks, &world.ctx());
    view.artists
        .rows()
        .iter()
        .map(|artist| artist.name.clone())
        .collect()
}

#[test]
fn the_filter_applies_once_typing_pauses() {
    let mut world = world();
    let mut view = LibraryView::default();
    assert_eq!(artist_names(&mut view, &world).len(), 5);
    type_filter(&mut view, &world, "floy");
    assert_eq!(view.context(), KeyContext::Filter);
    assert_eq!(view.wake_at(), Some(world.now + FILTER_PAUSE));

    world.now += Duration::from_millis(149);
    assert_eq!(artist_names(&mut view, &world).len(), 5, "not yet");
    // Another key starts the wait again.
    type_filter(&mut view, &world, "d");
    world.now += Duration::from_millis(1);
    assert_eq!(artist_names(&mut view, &world).len(), 5, "still not");
    world.now += FILTER_PAUSE;
    assert_eq!(artist_names(&mut view, &world), ["Pink Floyd"]);
    assert_eq!(view.wake_at(), None);
    assert_eq!(view.context(), KeyContext::Filter, "the bar keeps focus");
}

#[test]
fn enter_or_tab_applies_the_filter_at_once_and_returns_to_the_panes() {
    let world = world();
    for leave in [Action::Submit, Action::SwitchFocus] {
        let mut view = LibraryView::default();
        type_filter(&mut view, &world, "rush");
        act(&mut view, &world, &[leave]);
        assert_eq!(artist_names(&mut view, &world), ["Rush"], "{leave:?}");
        assert_eq!(view.context(), KeyContext::LibraryArtists);
        assert_eq!(view.wake_at(), None);
    }
}

#[test]
fn esc_clears_the_filter() {
    let world = world();
    let mut view = LibraryView::default();
    type_filter(&mut view, &world, "rush");
    act(&mut view, &world, &[Action::Submit]);
    assert_eq!(artist_names(&mut view, &world), ["Rush"]);
    act(&mut view, &world, &[Action::SwitchFocus, Action::Back]);
    assert_eq!(artist_names(&mut view, &world).len(), 5);
    assert_eq!(view.context(), KeyContext::LibraryArtists);
    assert!(text(&mut view, &world, 80, 4)[0].starts_with(" Filter ▏ "));
}

#[test]
fn editing_keys_and_actions_edit_the_filter() {
    let world = world();
    let mut view = LibraryView::default();
    type_filter(&mut view, &world, "pink floyd");
    act(&mut view, &world, &[Action::DeleteWord]);
    assert_eq!(view.filter.value(), "pink ");
    view.key(KeyChord::new(Key::Backspace), &world.ctx());
    assert_eq!(view.filter.value(), "pink");
    act(&mut view, &world, &[Action::ClearLine]);
    assert_eq!(view.filter.value(), "");
    assert!(view.wake_at().is_some(), "each edit waits to apply");
}

#[test]
fn the_cursor_is_in_the_filter_bar_while_it_has_focus() {
    let world = world();
    let mut view = LibraryView::default();
    let cursor = |view: &mut LibraryView| {
        let mut terminal = draw_with(view, &world.ctx(), 80, 8);
        terminal.get_cursor_position().unwrap()
    };
    type_filter(&mut view, &world, "rush");
    // After ` Filter ▏rush`.
    assert_eq!(cursor(&mut view), Position::new(13, 0));
    view.key(KeyChord::new(Key::Home), &world.ctx());
    assert_eq!(cursor(&mut view), Position::new(9, 0));
}

#[test]
fn snapshot_filter_errors_and_totals() {
    let mut world = world();
    let mut view = LibraryView::default();
    type_filter(&mut view, &world, "floyd");
    act(&mut view, &world, &[Action::Submit]);
    let filtered = draw(&mut view, &world, 100, 6);
    type_filter(&mut view, &world, " yeer>1970");
    world.now += FILTER_PAUSE;
    let error = draw(&mut view, &world, 100, 6);
    let narrow = draw(&mut view, &world, 50, 6);
    insta::assert_snapshot!(format!(
        "filtered\n{filtered}\nan error: the last results stay\n{error}\n\
         too narrow for the error\n{narrow}"
    ));
    assert_eq!(artist_names(&mut view, &world), ["Pink Floyd"]);
}

#[test]
fn play_and_enqueue_carry_the_filter() {
    let world = world();
    let mut view = LibraryView::default();
    type_filter(&mut view, &world, "wish");
    act(&mut view, &world, &[Action::Submit, Action::Top]);
    let Handled::Intent(Intent::Enqueue { tracks, .. }) = act(&mut view, &world, &[Action::Append])
    else {
        panic!("not an enqueue");
    };
    assert_eq!(tracks.set, TrackSet::AllAlbums(ArtistScope::All));
    assert_eq!(tracks.browse.filter, filter::parse("wish").unwrap());
}

#[test]
fn leaving_the_bar_remembers_a_new_valid_filter() {
    let mut world = world();
    world.library.history = vec!["floyd".to_owned()];
    let mut view = LibraryView::default();
    type_filter(&mut view, &world, " rush ");
    assert_eq!(
        act(&mut view, &world, &[Action::Submit]),
        Handled::Intent(Intent::RememberFilter("rush".to_owned()))
    );
    assert_eq!(
        view.history.as_deref(),
        Some(&["rush".to_owned(), "floyd".to_owned()][..])
    );
    for (text, why) in [
        ("", "empty"),
        ("yeer>1", "invalid"),
        ("rush", "already the newest"),
        ("floyd", "in the history: it keeps its place"),
    ] {
        act(&mut view, &world, &[Action::SwitchFocus, Action::ClearLine]);
        type_filter(&mut view, &world, text);
        assert_eq!(
            act(&mut view, &world, &[Action::Submit]),
            Handled::Consumed,
            "{why}"
        );
    }
    assert_eq!(
        view.history.as_deref(),
        Some(&["rush".to_owned(), "floyd".to_owned()][..])
    );
    act(&mut view, &world, &[Action::SwitchFocus, Action::ClearLine]);
    type_filter(&mut view, &world, "who");
    assert_eq!(
        act(&mut view, &world, &[Action::Back]),
        Handled::Consumed,
        "Esc forgets it"
    );
}

/// The filter bar's text.
fn bar(view: &LibraryView) -> &str {
    view.filter.value()
}

/// The mockup's library with `history`, newest first, and a view on it.
fn with_history(history: &[&str]) -> (World, LibraryView) {
    let mut world = world();
    world.library.history = history.iter().map(|&used| used.to_owned()).collect();
    (world, LibraryView::default())
}

#[test]
fn up_and_down_step_through_the_history() {
    let (world, mut view) = with_history(&["floyd", "rush"]);
    type_filter(&mut view, &world, "who");
    act(&mut view, &world, &[Action::Down]);
    assert_eq!(
        bar(&view),
        "who",
        "not in the history: already past the newest"
    );
    act(&mut view, &world, &[Action::Up]);
    assert_eq!(bar(&view), "floyd", "the newest");
    assert_eq!(
        artist_names(&mut view, &world),
        ["Pink Floyd"],
        "applied at once"
    );
    act(&mut view, &world, &[Action::Up]);
    assert_eq!(bar(&view), "rush");
    act(&mut view, &world, &[Action::Up]);
    assert_eq!(bar(&view), "rush", "the oldest");
    act(&mut view, &world, &[Action::Down]);
    assert_eq!(bar(&view), "floyd");
    act(&mut view, &world, &[Action::Down]);
    assert_eq!(bar(&view), "who", "past the newest: what was being typed");
    assert_eq!(artist_names(&mut view, &world), ["The Who"]);
    act(&mut view, &world, &[Action::Down]);
    assert_eq!(bar(&view), "who", "and nothing below it");

    // An edited filter is new text: `↑` starts from the newest, and `↓` brings the edit back.
    act(&mut view, &world, &[Action::Up, Action::Up]);
    type_filter(&mut view, &world, " x");
    act(&mut view, &world, &[Action::Up]);
    assert_eq!(bar(&view), "floyd");
    act(&mut view, &world, &[Action::Down]);
    assert_eq!(bar(&view), "rush x");
}

#[test]
fn down_from_the_newest_clears_the_filter_with_nothing_typed() {
    // At start-up, with nothing typed.
    let (world, mut view) = with_history(&["floyd", "rush"]);
    act(
        &mut view,
        &world,
        &[Action::SwitchFocus, Action::Up, Action::Down],
    );
    assert_eq!(bar(&view), "");

    // After a new filter, which is now the newest: `↑` goes on to the one before it.
    let (world, mut view) = with_history(&["floyd", "rush"]);
    type_filter(&mut view, &world, "who");
    act(
        &mut view,
        &world,
        &[Action::Submit, Action::SwitchFocus, Action::Up],
    );
    assert_eq!(bar(&view), "floyd");
    act(&mut view, &world, &[Action::Down]);
    assert_eq!(bar(&view), "who");
    act(&mut view, &world, &[Action::Down]);
    assert_eq!(bar(&view), "");

    // Text kept aside by `↑` is dropped when the bar is left.
    let (world, mut view) = with_history(&["floyd"]);
    type_filter(&mut view, &world, "who");
    act(&mut view, &world, &[Action::Up, Action::SwitchFocus]);
    act(&mut view, &world, &[Action::SwitchFocus, Action::Down]);
    assert_eq!(bar(&view), "");
}

#[test]
fn a_stray_arrow_while_typing_loses_nothing() {
    let (world, mut view) = with_history(&["floyd", "rush"]);
    type_filter(&mut view, &world, "genre=ro");
    act(&mut view, &world, &[Action::Down]);
    assert_eq!(bar(&view), "genre=ro", "↓ does nothing");
    act(&mut view, &world, &[Action::Up]);
    assert_eq!(bar(&view), "floyd");
    act(&mut view, &world, &[Action::Down]);
    assert_eq!(bar(&view), "genre=ro", "↓ from the newest brings it back");
    type_filter(&mut view, &world, "ck");
    assert_eq!(bar(&view), "genre=rock", "and typing carries on");
}

#[test]
fn leaving_and_coming_back_keeps_the_place_in_the_history() {
    let (world, mut view) = with_history(&["floyd", "rush", "who"]);
    act(
        &mut view,
        &world,
        &[Action::SwitchFocus, Action::Up, Action::Up],
    );
    assert_eq!(bar(&view), "rush");
    assert_eq!(
        act(&mut view, &world, &[Action::SwitchFocus]),
        Handled::Consumed,
        "nothing to save"
    );
    act(&mut view, &world, &[Action::SwitchFocus, Action::Up]);
    assert_eq!(bar(&view), "who", "the next older, not `rush` again");
    act(&mut view, &world, &[Action::Down, Action::Down]);
    assert_eq!(bar(&view), "floyd");
}

#[test]
fn a_remembered_filter_is_recalled_at_once() {
    let (mut world, mut view) = with_history(&["floyd"]);
    type_filter(&mut view, &world, "rush");
    act(
        &mut view,
        &world,
        &[Action::Submit, Action::SwitchFocus, Action::ClearLine],
    );
    world.library.history.clear();
    act(&mut view, &world, &[Action::Up]);
    assert_eq!(bar(&view), "rush", "kept by the view, not read again");
    act(&mut view, &world, &[Action::Up]);
    assert_eq!(bar(&view), "floyd");
}

/// Opens quick-find in the focused pane and types `query`.
fn find(view: &mut LibraryView, world: &World, query: &str) {
    act(view, world, &[Action::QuickFind]);
    for c in query.chars() {
        assert_eq!(view.key(KeyChord::char(c), &world.ctx()), Handled::Consumed);
    }
}

/// The names the focused artists pane shows, the *All* entry as `*`.
fn shown_artists(view: &LibraryView) -> Vec<String> {
    let names = |entry: usize| {
        entry.checked_sub(1).map_or("*".to_owned(), |index| {
            view.artists.rows()[index].name.clone()
        })
    };
    match view.artists.find.matches() {
        Some(matches) => matches.iter().map(|&entry| names(entry)).collect(),
        None => (0..view.artists.len()).map(names).collect(),
    }
}

#[test]
fn quick_find_narrows_the_focused_pane_and_the_others_follow() {
    let world = world();
    let mut view = LibraryView::default();
    view.refresh(LibraryPane::Tracks, &world.ctx());
    act(&mut view, &world, &[Action::QuickFind]);
    assert_eq!(view.context(), KeyContext::QuickFindInput);
    assert_eq!(
        shown_artists(&view).len(),
        6,
        "an empty query shows everything"
    );
    find(&mut view, &world, "rh");
    assert_eq!(
        shown_artists(&view),
        ["Rush"],
        "the *All* entry never matches"
    );
    assert_eq!(artist(&view), Some("Rush"));
    view.refresh(LibraryPane::Tracks, &world.ctx());
    assert_eq!(
        album(&view),
        Some("Moving Pictures"),
        "the Albums pane follows"
    );
    assert_eq!(view.artists.position(), "1 of 5");

    // `⏎` keeps the narrowing; keys work as usual on what's shown.
    act(&mut view, &world, &[Action::Submit]);
    assert_eq!(view.context(), KeyContext::LibraryArtists);
    let Handled::Intent(Intent::Play { tracks, .. }) = act(&mut view, &world, &[Action::Activate])
    else {
        panic!("⏎ plays");
    };
    let rush = view.artists.selected().unwrap().id;
    assert_eq!(
        tracks.set,
        TrackSet::AllAlbums(ArtistScope::AlbumArtist(rush))
    );

    // `Esc` shows every artist again, still on Rush.
    act(&mut view, &world, &[Action::Back]);
    assert_eq!(shown_artists(&view).len(), 6);
    assert_eq!(artist(&view), Some("Rush"));
    assert_eq!(view.artists.position(), "4/5");
}

#[test]
fn moving_through_the_matches_moves_the_panes_to_the_right() {
    let world = world();
    let mut view = LibraryView::default();
    find(&mut view, &world, "e");
    let shown = shown_artists(&view);
    assert!(shown.len() > 1, "{shown:?}");
    act(&mut view, &world, &[Action::Down]);
    assert_eq!(artist(&view), Some(shown[1].as_str()));
    view.refresh(LibraryPane::Tracks, &world.ctx());
    let expected = world
        .library
        .albums(
            ArtistScope::AlbumArtist(view.artists.selected().unwrap().id),
            &Browse::default(),
        )
        .unwrap()[0]
        .title
        .clone();
    assert_eq!(album(&view), Some(expected.as_str()));
}

#[test]
fn a_pane_whose_contents_change_drops_its_quick_find() {
    let world = world();
    let mut view = LibraryView::default();
    select(&mut view, &world, ("Pink Floyd", None, None));
    act(&mut view, &world, &[Action::FocusRight]);
    find(&mut view, &world, "wish");
    act(&mut view, &world, &[Action::Submit]);
    assert!(view.albums.find.is_open());
    act(&mut view, &world, &[Action::FocusLeft, Action::Down]);
    assert!(!view.albums.find.is_open(), "another artist's albums");
}

#[test]
fn quick_find_over_all_albums_matches_track_titles() {
    let world = world();
    let mut view = LibraryView::default();
    select(&mut view, &world, ("Pink Floyd", None, None));
    view.focus = LibraryPane::Tracks;
    find(&mut view, &world, "echoes");
    assert_eq!(track(&view), Some("Echoes"));
    assert_eq!(view.tracks.position(), "1 of 11");
    act(&mut view, &world, &[Action::Submit]);
    let Handled::Intent(Intent::Enqueue { tracks, .. }) = act(&mut view, &world, &[Action::Append])
    else {
        panic!("a adds");
    };
    let echoes = view.tracks.selected().unwrap().id;
    assert_eq!(tracks.set, TrackSet::Tracks(vec![echoes]));
}

#[test]
fn the_filter_reads_a_narrowed_pane_again_keeping_its_query() {
    let world = world();
    let mut view = LibraryView::default();
    find(&mut view, &world, "i");
    act(&mut view, &world, &[Action::Submit]);
    let before = shown_artists(&view);
    type_filter(&mut view, &world, "floyd");
    act(&mut view, &world, &[Action::Submit]);
    view.refresh(LibraryPane::Tracks, &world.ctx());
    assert!(before.len() > 1, "{before:?}");
    assert_eq!(shown_artists(&view), ["Pink Floyd"]);
    assert_eq!(view.artists.find.label().as_deref(), Some("/i"));
}

#[test]
fn snapshot_quick_find_in_the_library() {
    let mut out = String::new();
    for borders in [Borders::Full, Borders::Minimal] {
        let mut world = world();
        world.ui.borders = borders;
        let mut view = LibraryView::default();
        view.set_style(LibraryPane::Artists, EntryStyle::Text);
        find(&mut view, &world, "pi");
        let _ = writeln!(out, "{borders:?}\n{}", draw(&mut view, &world, 80, 9));
    }
    insta::assert_snapshot!(out);
}

#[test]
fn a_pane_key_while_typing_keeps_the_narrowing_and_changes_pane() {
    let world = world();
    let mut view = LibraryView::default();
    find(&mut view, &world, "ru");
    assert_eq!(
        view.key(KeyChord::new(Key::Right), &world.ctx()),
        Handled::Consumed
    );
    assert_eq!(view.focus(), LibraryPane::Albums);
    assert!(
        view.artists.find.is_open() && !view.artists.find.is_typing(),
        "kept"
    );
    assert_eq!(shown_artists(&view), ["Rush"]);
    view.refresh(LibraryPane::Tracks, &world.ctx());
    assert_eq!(album(&view), Some("Moving Pictures"));

    // `←` from the Albums pane's query goes back to the Artists pane, still narrowed.
    find(&mut view, &world, "mov");
    view.key(KeyChord::new(Key::Left), &world.ctx());
    assert_eq!(view.focus(), LibraryPane::Artists);
    assert!(view.albums.find.is_open());
    assert_eq!(view.context(), KeyContext::LibraryArtists);
}

#[test]
fn what_the_library_remembers_comes_back() {
    let world = world();
    let mut view = LibraryView::default();
    select(
        &mut view,
        &world,
        (
            "Led Zeppelin",
            Some("Physical Graffiti"),
            Some("Custard Pie"),
        ),
    );
    view.set_style(LibraryPane::Albums, EntryStyle::Text);
    view.focus = LibraryPane::Tracks;
    view.show_filter("year>=1970".to_owned());
    let mut memory = ViewMemory::default();
    view.remember(&mut memory);
    assert_eq!(memory.library.filter.as_deref(), Some("year>=1970"));
    assert_eq!(memory.library.focus, Some(LibraryPane::Tracks));

    let mut back = LibraryView::default();
    back.recall(&memory);
    draw(&mut back, &world, 100, 20);
    assert_eq!(artist(&back), Some("Led Zeppelin"));
    assert_eq!(album(&back), Some("Physical Graffiti"));
    assert_eq!(track(&back), Some("Custard Pie"));
    assert_eq!(back.style(LibraryPane::Albums), EntryStyle::Text);
    assert_eq!(back.style(LibraryPane::Artists), EntryStyle::Artwork);
    assert_eq!(back.focus(), LibraryPane::Tracks);
    assert_eq!(back.filter.value(), "year>=1970");
}

#[test]
fn the_all_entries_are_remembered_and_what_is_gone_starts_at_the_first() {
    let world = world();
    let mut memory = ViewMemory::default();
    memory.library.artist = Some(Pick::All);
    memory.library.track = Some(TrackId(9_999));
    let mut view = LibraryView::default();
    view.recall(&memory);
    draw(&mut view, &world, 100, 20);
    assert_eq!(artist(&view), None, "All artists");
    assert_eq!(view.artists.list.cursor(), 0);

    memory.library.artist = Some(Pick::Row(ArtistId(9_999)));
    let mut view = LibraryView::default();
    view.recall(&memory);
    draw(&mut view, &world, 100, 20);
    assert_eq!(artist(&view), Some("Daft Punk"), "gone: the first artist");
    assert_eq!(
        track(&view),
        Some("Give Life Back to Music"),
        "and the first track"
    );
}

#[test]
fn a_library_not_drawn_since_it_was_recalled_remembers_the_same() {
    let mut memory = ViewMemory::default();
    memory.library.artist = Some(Pick::Row(ArtistId(4)));
    memory.library.album = Some(Pick::All);
    memory.library.track = Some(TrackId(7));
    let mut view = LibraryView::default();
    view.recall(&memory);
    let mut again = ViewMemory::default();
    view.remember(&mut again);
    assert_eq!(
        (
            again.library.artist,
            again.library.album,
            again.library.track
        ),
        (
            Some(Pick::Row(ArtistId(4))),
            Some(Pick::All),
            Some(TrackId(7))
        )
    );
}

/// Where `needle` was drawn, its first cell.
fn find_text(lines: &[String], needle: &str) -> Position {
    lines
        .iter()
        .enumerate()
        .find_map(|(y, line)| {
            let at = line.find(needle)?;
            let x = line[..at].chars().count();
            Some(Position::new(
                u16::try_from(x).unwrap(),
                u16::try_from(y).unwrap(),
            ))
        })
        .unwrap_or_else(|| panic!("{needle} isn't drawn"))
}

fn mouse(view: &mut LibraryView, world: &World, kind: MouseKind, at: Position) -> Handled {
    view.mouse(Mouse::new(kind, at.x, at.y), &world.ctx())
}

#[test]
fn a_click_focuses_its_pane_and_selects_its_row() {
    let world = world();
    let mut view = LibraryView::default();
    let lines = text(&mut view, &world, 100, 20);
    let zeppelin = find_text(&lines, "Led Zeppelin");
    assert_eq!(
        mouse(&mut view, &world, MouseKind::Press, zeppelin),
        Handled::Consumed
    );
    assert_eq!(artist(&view), Some("Led Zeppelin"));
    // The panes to the right follow, as for a key.
    let lines = text(&mut view, &world, 100, 20);
    assert_eq!(album(&view), Some("Led Zeppelin IV"));
    let graffiti = find_text(&lines, "Physical Graffiti");
    mouse(&mut view, &world, MouseKind::Press, graffiti);
    assert_eq!(view.focus(), LibraryPane::Albums);
    assert_eq!(album(&view), Some("Physical Graffiti"));
    let lines = text(&mut view, &world, 100, 20);
    // Anywhere on a row: its second line, and the gutter.
    let custard = find_text(&lines, "Custard Pie");
    let kashmir = find_text(&lines, "Kashmir");
    // `▸ 8  Kashmir`: the gutter.
    mouse(
        &mut view,
        &world,
        MouseKind::Press,
        Position::new(kashmir.x - 5, kashmir.y),
    );
    assert_eq!(view.focus(), LibraryPane::Tracks);
    assert_eq!(track(&view), Some("Kashmir"));
    mouse(&mut view, &world, MouseKind::Press, custard);
    assert_eq!(track(&view), Some("Custard Pie"));
    let second_line = Position::new(zeppelin.x, zeppelin.y + 1);
    mouse(&mut view, &world, MouseKind::Press, second_line);
    assert_eq!(view.focus(), LibraryPane::Artists);
    assert_eq!(artist(&view), Some("Led Zeppelin"));
    // A drag or a release does nothing.
    let pink = find_text(&text(&mut view, &world, 100, 20), "Pink Floyd");
    for kind in [MouseKind::Drag, MouseKind::Release] {
        assert_eq!(mouse(&mut view, &world, kind, pink), Handled::Ignored);
    }
    assert_eq!(artist(&view), Some("Led Zeppelin"));
}

#[test]
fn a_double_click_is_enter() {
    let world = world();
    let mut view = LibraryView::default();
    let lines = text(&mut view, &world, 100, 20);
    let at = find_text(&lines, "Give Life Back to Music");
    let handled = mouse(&mut view, &world, MouseKind::DoubleClick, at);
    view.focus = LibraryPane::Tracks;
    assert_eq!(handled, view.handle(Action::Activate, &world.ctx()));
    assert!(matches!(handled, Handled::Intent(Intent::Play { .. })));
    // Not on a row: nothing to play.
    let below = Position::new(at.x, at.y + 6);
    assert_eq!(
        mouse(&mut view, &world, MouseKind::DoubleClick, below),
        Handled::Consumed
    );
}

#[test]
fn the_wheel_moves_the_cursor_of_the_pane_under_it_without_wrapping() {
    let world = world();
    let mut view = LibraryView::default();
    let lines = text(&mut view, &world, 100, 20);
    let albums = find_text(&lines, "Random Access Memories");
    mouse(&mut view, &world, MouseKind::ScrollUp, albums);
    assert_eq!(view.focus(), LibraryPane::Albums);
    assert_eq!(album(&view), None, "*All albums*");
    mouse(&mut view, &world, MouseKind::ScrollUp, albums);
    assert_eq!(album(&view), None, "no wrapping to the last");
    mouse(&mut view, &world, MouseKind::ScrollDown, albums);
    assert_eq!(album(&view), Some("Random Access Memories"));
    // The tracks follow the album the wheel stops on.
    text(&mut view, &world, 100, 20);
    assert_eq!(track(&view), Some("Give Life Back to Music"));
    let artists = find_text(&lines, "The Who");
    for _ in 0..10 {
        mouse(&mut view, &world, MouseKind::ScrollDown, artists);
    }
    assert_eq!(view.focus(), LibraryPane::Artists);
    let last = view.artists.rows().last().unwrap().name.clone();
    assert_eq!(
        artist(&view),
        Some(last.as_str()),
        "no wrapping to *All artists*"
    );
}

#[test]
fn a_click_on_the_filter_bar_focuses_it_and_one_on_a_pane_leaves_it() {
    let world = world();
    let mut view = LibraryView::default();
    text(&mut view, &world, 100, 20);
    mouse(&mut view, &world, MouseKind::Press, Position::new(30, 0));
    assert!(view.is_filtering());
    type_filter(&mut view, &world, "zeppelin");
    view.apply_filter();
    let lines_now = text(&mut view, &world, 100, 20);
    let at = find_text(&lines_now, "Led Zeppelin IV");
    mouse(&mut view, &world, MouseKind::Press, at);
    assert!(!view.is_filtering());
    assert_eq!(view.focus(), LibraryPane::Albums);
    assert_eq!(album(&view), Some("Led Zeppelin IV"));
    // The wheel over the filter bar does nothing.
    let before = view.focus();
    mouse(
        &mut view,
        &world,
        MouseKind::ScrollDown,
        Position::new(30, 0),
    );
    assert!(!view.is_filtering());
    assert_eq!(view.focus(), before);
}

#[test]
fn only_what_was_drawn_can_be_clicked() {
    let world = world();
    let mut view = LibraryView::default();
    let wide = text(&mut view, &world, 100, 20);
    let album_at = find_text(&wide, "Random Access Memories");
    // Narrow, only the focused pane is drawn: the albums aren't where they were.
    text(&mut view, &world, 40, 20);
    mouse(&mut view, &world, MouseKind::Press, album_at);
    assert_eq!(view.focus(), LibraryPane::Artists);
    // An empty library draws no panes.
    let mut empty = World::new();
    empty.library = FakeLibrary::default();
    let mut view = LibraryView::default();
    text(&mut view, &empty, 100, 20);
    assert_eq!(
        mouse(&mut view, &empty, MouseKind::Press, album_at),
        Handled::Ignored
    );
}

/// The second line of the track whose details hold `marker`, at each width from 60 to 220
/// columns: each distinct line, narrowest first.
fn details_by_width(view: &mut LibraryView, world: &World, marker: &str) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for width in 60..=220 {
        let lines = text(view, world, width, 30);
        let Some(line) = lines.iter().find(|line| line.contains(marker)) else {
            continue;
        };
        let start = line.find(marker).unwrap();
        let details = line[start..]
            .split(['│', '┃'])
            .next()
            .unwrap()
            .trim_end()
            .to_owned();
        if !details.ends_with('…') && seen.last() != Some(&details) {
            seen.push(details);
        }
    }
    seen
}

#[test]
fn track_details_leave_out_the_genre_then_the_year_then_the_format() {
    let world = world();
    let mut view = LibraryView::default();
    select(
        &mut view,
        &world,
        ("Pink Floyd", Some("Wish You Were Here"), None),
    );
    assert_eq!(
        details_by_width(&mut view, &world, "5:34 ·"),
        [
            "5:34 · +1 copy",
            "5:34 · FLAC/16·44.1k · +1 copy",
            "5:34 · 1975 · FLAC/16·44.1k · +1 copy",
            "5:34 · 1975 · Progressive Rock · FLAC/16·44.1k · +1 copy",
        ]
    );
}

#[test]
fn several_genres_are_cut_to_one_before_the_genre_is_left_out() {
    let mut world = world();
    world.library.set_genres(
        "Wish You Were Here",
        &["Progressive Rock", "Art Rock", "Psychedelic Rock"],
    );
    world
        .library
        .set_artist("Wish You Were Here", "Pink Floyd; Stéphane Grappelli");
    let mut view = LibraryView::default();
    select(
        &mut view,
        &world,
        ("Pink Floyd", Some("Wish You Were Here"), None),
    );
    assert_eq!(
        details_by_width(&mut view, &world, "5:34 ·"),
        [
            "5:34 · +1 copy",
            "5:34 · FLAC/16·44.1k · +1 copy",
            "5:34 · 1975 · FLAC/16·44.1k · +1 copy",
            "5:34 · 1975 · Progressive Rock +2 · FLAC/16·44.1k · +1 copy",
            "5:34 · 1975 · Progressive Rock / Art Rock +1 · FLAC/16·44.1k · +1 copy",
        ]
    );

    // Several credited artists, with a slash too.
    let lines = text(&mut view, &world, 200, 30);
    assert!(
        lines
            .iter()
            .any(|line| line.contains("Wish You Were Here — Pink Floyd / Stéphane Grappelli")),
        "{lines:#?}"
    );
}

#[test]
fn under_all_albums_the_album_has_the_year_and_the_genre_goes_before_the_format() {
    let world = world();
    let mut view = LibraryView::default();
    select(&mut view, &world, ("Pink Floyd", None, None));
    assert_eq!(
        details_by_width(&mut view, &world, "Wish You Were Here (1975) · 5:34"),
        [
            "Wish You Were Here (1975) · 5:34 · +1 copy",
            "Wish You Were Here (1975) · 5:34 · FLAC/16·44.1k · +1 copy",
            "Wish You Were Here (1975) · 5:34 · Progressive Rock · FLAC/16·44.1k · +1 copy",
        ]
    );
}

#[test]
fn a_track_shows_its_own_year_and_under_all_albums_only_when_it_is_another() {
    let mut world = world();
    world.library.set_year("Have a Cigar", 1974);
    let mut view = LibraryView::default();
    select(
        &mut view,
        &world,
        ("Pink Floyd", Some("Wish You Were Here"), None),
    );
    let lines = text(&mut view, &world, 200, 30);
    let find = |lines: &[String], marker: &str| lines.iter().any(|line| line.contains(marker));
    assert!(find(&lines, "5:08 · 1974 ·"), "{lines:#?}");
    assert!(find(&lines, "5:34 · 1975 ·"), "{lines:#?}");

    // Wide enough for every field.
    select(&mut view, &world, ("Pink Floyd", None, None));
    let lines = text(&mut view, &world, 300, 30);
    assert!(
        find(
            &lines,
            "Wish You Were Here (1975) · 5:08 · 1974 · Progressive Rock"
        ),
        "{lines:#?}"
    );
    assert!(
        find(
            &lines,
            "Wish You Were Here (1975) · 5:34 · Progressive Rock"
        ),
        "{lines:#?}"
    );
}

/// The mockup library filtered by `filter`, with the §3.8 dialog's playlists: *Seventies Rock*, a
/// filter playlist of four filters, and *Seventies*, an M3U, which a new filter playlist may
/// share a name with.
fn saving(filter: &str) -> (LibraryView, World) {
    use sap_core::model::{PlaylistId, PlaylistInfo, PlaylistKind};
    let mut world = world();
    let playlist = |id: i64, name: &str, kind: PlaylistKind| {
        let extension = match kind {
            PlaylistKind::M3u => "m3u8",
            PlaylistKind::Filter => "flt",
        };
        PlaylistInfo {
            id: PlaylistId(id),
            kind,
            name: name.to_owned(),
            file: Some(format!("/home/u/Music/Playlists/{name}.{extension}").into()),
            elsewhere: false,
            filters: if kind == PlaylistKind::Filter { 4 } else { 0 },
            tracks: 1_242,
            missing: 0,
            duration: Duration::ZERO,
            modified: None,
            problem: None,
            unsaved: false,
            undoable: false,
        }
    };
    world.playlists.playlists = vec![
        (playlist(1, "Seventies", PlaylistKind::M3u), Vec::new()),
        (
            playlist(2, "Seventies Rock", PlaylistKind::Filter),
            Vec::new(),
        ),
    ];
    let mut view = LibraryView::new(LibraryOptions::default());
    view.command(ViewCommand::Filter(filter.to_owned()));
    (view, world)
}

fn type_name(view: &mut LibraryView, world: &World, text: &str) {
    for c in text.chars() {
        assert_eq!(view.key(KeyChord::char(c), &world.ctx()), Handled::Consumed);
    }
}

#[test]
fn snapshot_save_filter_dialogs() {
    let (mut view, world) = saving("genre=rock year=1970..1979");
    act(&mut view, &world, &[Action::SaveFilter]);
    assert_eq!(view.context(), KeyContext::SavePlaylist);
    type_name(&mut view, &world, "Seventies");
    let named = draw(&mut view, &world, 80, 16);
    act(&mut view, &world, &[Action::Down, Action::Submit]);
    assert_eq!(view.context(), KeyContext::UpdatePlaylist);
    let update = draw(&mut view, &world, 80, 16);
    insta::assert_snapshot!(format!("named\n{named}\nupdating\n{update}"));
}

#[test]
fn w_saves_the_filter_as_typed_to_a_new_filter_playlist() {
    let (mut view, world) = saving("  genre=rock year=1970..1979 ");
    act(&mut view, &world, &[Action::SaveFilter]);
    assert_eq!(
        view.save_dialog().as_deref(),
        Some("Save filter as playlist")
    );
    type_name(&mut view, &world, "Seventies");
    assert_eq!(
        act(&mut view, &world, &[Action::Submit]),
        Handled::Intent(Intent::SaveFilter {
            filter: "genre=rock year=1970..1979".to_owned(),
            to: SaveTo::New("Seventies".to_owned()),
        }),
        "the M3U called Seventies doesn't stand in the way"
    );
    assert_eq!(view.save_dialog(), None);

    act(&mut view, &world, &[Action::SaveFilter, Action::Back]);
    assert_eq!(view.save_dialog(), None, "Esc cancels");
    assert_eq!(view.context(), KeyContext::LibraryArtists);
}

#[test]
fn picking_a_filter_playlist_replaces_or_appends_to_it() {
    let (mut view, world) = saving("artist=Rush");
    for (answer, append) in [(Action::Replace, false), (Action::Append, true)] {
        act(
            &mut view,
            &world,
            &[Action::SaveFilter, Action::Down, Action::Submit],
        );
        assert_eq!(
            act(&mut view, &world, &[answer]),
            Handled::Intent(Intent::SaveFilter {
                filter: "artist=Rush".to_owned(),
                to: SaveTo::Update {
                    into: SaveInto::Playlist(sap_core::model::PlaylistId(2)),
                    append,
                },
            })
        );
    }
}

#[test]
fn a_flt_by_the_name_that_isnt_listed_is_asked_about() {
    let (mut view, mut world) = saving("artist=Rush");
    let path = PathBuf::from("/home/u/Music/Playlists/Rush.flt");
    world.playlists.unlisted = vec![
        ("Rush".to_owned(), path.clone()),
        ("Yes".to_owned(), "/home/u/Music/Playlists/Yes.m3u8".into()),
    ];
    act(&mut view, &world, &[Action::SaveFilter]);
    type_name(&mut view, &world, "Rush");
    act(&mut view, &world, &[Action::Submit]);
    assert_eq!(view.save_dialog().as_deref(), Some("Update \"Rush.flt\"?"));
    assert_eq!(
        act(&mut view, &world, &[Action::Append]),
        Handled::Intent(Intent::SaveFilter {
            filter: "artist=Rush".to_owned(),
            to: SaveTo::Update {
                into: SaveInto::File(path),
                append: true,
            },
        })
    );
    act(&mut view, &world, &[Action::SaveFilter]);
    type_name(&mut view, &world, "Yes");
    assert_eq!(
        act(&mut view, &world, &[Action::Submit]),
        Handled::Intent(Intent::SaveFilter {
            filter: "artist=Rush".to_owned(),
            to: SaveTo::New("Yes".to_owned()),
        }),
        "an M3U by the name isn't"
    );
}

#[test]
fn w_with_no_filter_or_one_that_doesnt_parse_says_why() {
    let (mut view, world) = saving("   ");
    assert_eq!(
        act(&mut view, &world, &[Action::SaveFilter]),
        Handled::Intent(Intent::Notify(
            "No filter to save: Tab to the filter bar and type one".to_owned()
        ))
    );
    let (mut view, world) = saving("yeer>1970");
    assert_eq!(
        act(&mut view, &world, &[Action::SaveFilter]),
        Handled::Intent(Intent::Notify(
            "Can't save a filter that doesn't parse: unknown field 'yeer' — did you mean 'year'?"
                .to_owned()
        ))
    );
    assert_eq!(view.save_dialog(), None);
}

/// The first of *Seventies Rock*'s four filters, on its file's second line.
fn seventies_line(number: usize, text: &str) -> LineEdit {
    LineEdit {
        playlist: sap_core::model::PlaylistId(2),
        name: "Seventies Rock".to_owned(),
        number,
        count: 4,
        line: number + 1,
        text: text.to_owned(),
    }
}

/// The view just after `e` on the first line, the filter bar focused, and its world.
fn start_editing() -> (LibraryView, World) {
    let (mut view, world) = saving("");
    view.command(ViewCommand::EditLine(seventies_line(
        1,
        "genre=rock year=1970..1979",
    )));
    (view, world)
}

/// The view editing the first line, back in the panes (`⏎`), and its world.
fn editing() -> (LibraryView, World) {
    let (mut view, world) = start_editing();
    act(&mut view, &world, &[Action::Submit]);
    (view, world)
}

fn help_labels(view: &LibraryView, world: &World) -> Vec<&'static str> {
    view.help(&world.ctx())
        .into_iter()
        .map(|item| item.label)
        .collect()
}

#[test]
fn snapshot_editing_a_line() {
    let (mut view, world) = start_editing();
    let bar = draw(&mut view, &world, 100, 2);
    act(&mut view, &world, &[Action::Submit]);
    view.filter = TextField::with_value("genre=rock year=1970..1989".to_owned());
    act(&mut view, &world, &[Action::SaveFilter]);
    let dialog = draw(&mut view, &world, 80, 16);
    act(&mut view, &world, &[Action::Back, Action::Back]);
    let stopping = draw(&mut view, &world, 80, 12);
    insta::assert_snapshot!(format!(
        "the filter bar\n{bar}\nsaving\n{dialog}\nstopping\n{stopping}"
    ));
}

#[test]
fn editing_a_line_puts_it_in_the_bar_and_says_so() {
    let (mut view, world) = start_editing();
    assert_eq!(view.filter.value(), "genre=rock year=1970..1979");
    assert_eq!(
        view.context(),
        KeyContext::Filter,
        "the filter bar has focus"
    );
    let mut terminal = draw_with(&mut view, &world.ctx(), 100, 3);
    let bar: String = (0..100)
        .map(|x| terminal.backend().buffer()[(x, 0)].symbol())
        .collect();
    assert!(bar.starts_with(" Editing ▏genre=rock"), "{bar}");
    assert!(
        bar.trim_end().ends_with("line 1 of 4 · Seventies Rock"),
        "{bar}"
    );
    let cursor = terminal.get_cursor_position().unwrap();
    assert_eq!(
        (cursor.x, cursor.y),
        (10 + 26, 0),
        "at the end of the line, after ` Editing ▏`"
    );
    act(&mut view, &world, &[Action::Submit]);
    assert_eq!(
        help_labels(&view, &world)[..2],
        ["save line", "stop editing"],
        "back in the panes"
    );
    assert!(!help_labels(&view, &world).contains(&"save"));
    view.command(ViewCommand::LineSaved);
    assert!(view.editing.is_none(), "saved: done");
    assert!(text(&mut view, &world, 100, 3)[0].starts_with(" Filter ▏"));
    assert!(help_labels(&view, &world).contains(&"save"));
}

#[test]
fn w_while_editing_saves_over_the_line_or_to_a_new_playlist() {
    let (mut view, world) = editing();
    view.filter = TextField::with_value("genre=rock year=1970..1989".to_owned());
    act(&mut view, &world, &[Action::SaveFilter]);
    assert_eq!(
        act(&mut view, &world, &[Action::Submit]),
        Handled::Intent(Intent::SaveFilter {
            filter: "genre=rock year=1970..1989".to_owned(),
            to: SaveTo::Line(seventies_line(1, "genre=rock year=1970..1979")),
        }),
        "the first row, picked"
    );
    act(&mut view, &world, &[Action::SaveFilter]);
    type_name(&mut view, &world, "Eighties");
    assert_eq!(
        act(&mut view, &world, &[Action::Submit]),
        Handled::Intent(Intent::SaveFilter {
            filter: "genre=rock year=1970..1989".to_owned(),
            to: SaveTo::New("Eighties".to_owned()),
        }),
        "a name typed picks the new playlist"
    );
    assert!(
        view.editing.is_some(),
        "the editing goes on until it's saved"
    );
}

#[test]
fn esc_stops_editing_asking_first_when_the_line_changed() {
    let (mut view, world) = editing();
    act(&mut view, &world, &[Action::Back]);
    assert!(view.editing.is_none(), "unchanged: stops at once");
    assert_eq!(view.filter.value(), "genre=rock year=1970..1979", "kept");

    let (mut view, world) = editing();
    view.filter = TextField::with_value("artist=Rush".to_owned());
    act(&mut view, &world, &[Action::Back]);
    assert_eq!(view.context(), KeyContext::StopEditing);
    act(&mut view, &world, &[Action::Cancel]);
    assert!(view.editing.is_some(), "Esc keeps editing");
    act(&mut view, &world, &[Action::Back, Action::Discard]);
    assert!(view.editing.is_none());
    assert_eq!(
        view.filter.value(),
        "artist=Rush",
        "the filter stays in the bar"
    );
}

#[test]
fn editing_another_line_asks_first_when_this_one_changed() {
    let (mut view, world) = editing();
    let second = seventies_line(2, "artist==\"Pink Floyd\"");
    view.command(ViewCommand::EditLine(second.clone()));
    assert_eq!(view.editing.as_ref(), Some(&second), "unchanged: switches");

    view.filter = TextField::with_value("artist=Rush".to_owned());
    view.command(ViewCommand::EditLine(seventies_line(
        3,
        "album=\"dark side\"",
    )));
    assert_eq!(view.context(), KeyContext::StopEditing);
    let asking = text(&mut view, &world, 80, 12).join("\n");
    assert!(
        asking.contains("Discard the change and edit line 3 "),
        "{asking}"
    );
    act(&mut view, &world, &[Action::Discard]);
    assert_eq!(view.editing.as_ref().map(|line| line.number), Some(3));
    assert_eq!(view.filter.value(), "album=\"dark side\"");
}

#[test]
fn deleting_a_line_renumbers_the_one_being_edited_or_ends_its_editing() {
    let (mut view, _world) = saving("");
    view.command(ViewCommand::EditLine(seventies_line(
        3,
        "album=\"dark side\"",
    )));
    let other = sap_core::model::PlaylistId(9);
    view.command(ViewCommand::LineDeleted {
        playlist: other,
        number: 1,
        line: 2,
    });
    assert_eq!(
        view.editing.as_ref().map(|line| line.number),
        Some(3),
        "another playlist"
    );
    view.command(ViewCommand::LineDeleted {
        playlist: sap_core::model::PlaylistId(2),
        number: 1,
        line: 2,
    });
    let editing = view.editing.clone().unwrap();
    assert_eq!(
        (editing.number, editing.count, editing.line),
        (2, 3, 3),
        "after the line deleted"
    );
    assert_eq!(editing.label(), "line 2 of 3 · Seventies Rock");
    view.command(ViewCommand::LineDeleted {
        playlist: sap_core::model::PlaylistId(2),
        number: 3,
        line: 4,
    });
    assert_eq!(
        view.editing.as_ref().map(|line| line.number),
        Some(2),
        "before it"
    );
    view.command(ViewCommand::LineDeleted {
        playlist: sap_core::model::PlaylistId(2),
        number: 2,
        line: 3,
    });
    assert!(view.editing.is_none(), "the line itself");
    assert_eq!(
        view.filter.value(),
        "album=\"dark side\"",
        "its filter stays"
    );
}

/// The Library on Pink Floyd's *Wish You Were Here*, its title track (which has a second copy)
/// highlighted in the Tracks pane.
fn on_wish(world: &World) -> LibraryView {
    let mut view = LibraryView::default().with_home(PathBuf::from("/music"));
    select(
        &mut view,
        world,
        (
            "Pink Floyd",
            Some("Wish You Were Here"),
            Some("Wish You Were Here"),
        ),
    );
    view.focus = LibraryPane::Tracks;
    view
}

#[test]
fn the_genre_field_joins_genres_with_a_slash_unless_one_has_a_slash() {
    let shown = |genres: &[&str]| {
        let mut world = world();
        world.library.set_genres("Wish You Were Here", genres);
        let mut view = on_wish(&world);
        act(&mut view, &world, &[Action::EditTags]);
        text(&mut view, &world, 100, 30)
            .into_iter()
            .find_map(|line| {
                let (_, value) = line.split_once("Genre         ▏")?;
                Some(
                    value
                        .split('┃')
                        .next()
                        .unwrap_or_default()
                        .trim_end()
                        .to_owned(),
                )
            })
            .unwrap()
    };
    assert_eq!(
        shown(&["Progressive Rock", "Art Rock"]),
        "Progressive Rock / Art Rock"
    );
    assert_eq!(shown(&["Hip-Hop/Rap", "Soul"]), "Hip-Hop/Rap; Soul");
}

#[test]
fn e_on_a_track_opens_edit_track_and_saving_sends_the_edits() {
    let world = world();
    let mut view = on_wish(&world);
    assert_eq!(
        act(&mut view, &world, &[Action::EditTags]),
        Handled::Consumed
    );
    assert_eq!(view.tag_dialog(), Some("Edit track"));
    assert_eq!(view.context(), KeyContext::TagForm);
    let shown = text(&mut view, &world, 100, 30).join("\n");
    for expected in [
        "~/Pink Floyd/Wish You Were Here/Wish You Were Here.flac",
        "Title         ▏Wish You Were Here",
        "Genre         ▏Progressive Rock",
        "No changes",
    ] {
        assert!(shown.contains(expected), "{expected}\n{shown}");
    }
    assert!(
        !shown.contains("Artists       ▏"),
        "credits as Artist: no row\n{shown}"
    );

    for c in " (Live)".chars() {
        view.key(KeyChord::char(c), &world.ctx());
    }
    let shown = text(&mut view, &world, 100, 30).join("\n");
    assert!(
        shown.contains("1 change · writes 2 files (1 copy)"),
        "{shown}"
    );
    let id = view.tracks.selected().unwrap().id;
    assert_eq!(
        act(&mut view, &world, &[Action::Submit]),
        Handled::Intent(Intent::EditTags {
            tracks: vec![id],
            edits: vec![TagEdit::set(TagField::Title, ["Wish You Were Here (Live)"])],
        })
    );
    assert_eq!(view.tag_dialog(), None);
    assert_eq!(view.context(), KeyContext::LibraryTracks);
}

#[test]
fn a_track_whose_source_cant_write_tags_isnt_edited() {
    let mut world = world();
    let view = on_wish(&world);
    world
        .library
        .read_only
        .push(view.tracks.selected().unwrap().id);
    let mut view = on_wish(&world);
    let Handled::Intent(Intent::Notify(message)) = act(&mut view, &world, &[Action::EditTags])
    else {
        panic!("no notice");
    };
    assert!(message.contains("can't write"), "{message}");
    assert_eq!(view.tag_dialog(), None);
}

#[test]
fn e_on_all_albums_does_nothing_and_an_album_with_a_read_only_track_isnt_edited() {
    let mut world = world();
    let mut view = LibraryView::default();
    select(&mut view, &world, ("Pink Floyd", None, None));
    view.focus = LibraryPane::Albums;
    assert_eq!(
        act(&mut view, &world, &[Action::EditTags]),
        Handled::Ignored
    );
    assert_eq!(view.tag_dialog(), None);

    select(&mut view, &world, ("Pink Floyd", Some("Animals"), None));
    assert_eq!(
        act(&mut view, &world, &[Action::EditTags]),
        Handled::Consumed
    );
    assert_eq!(view.tag_dialog(), Some("Edit album"));

    let track = view.tracks.rows().last().unwrap().id;
    world.library.read_only.push(track);
    let mut view = LibraryView::default();
    select(&mut view, &world, ("Pink Floyd", Some("Animals"), None));
    view.focus = LibraryPane::Albums;
    let Handled::Intent(Intent::Notify(message)) = act(&mut view, &world, &[Action::EditTags])
    else {
        panic!("no notice");
    };
    assert_eq!(
        message,
        "Can't edit this album's tags: a source of its tracks can't write them"
    );
}

/// The view with Pink Floyd highlighted in the Artists pane.
fn on_pink_floyd(world: &World) -> LibraryView {
    let mut view = LibraryView::default();
    select(&mut view, world, ("Pink Floyd", None, None));
    view.focus = LibraryPane::Artists;
    view
}

fn typed(view: &mut LibraryView, world: &World, text: &str) {
    for c in text.chars() {
        view.key(KeyChord::char(c), &world.ctx());
    }
}

#[test]
fn e_on_an_artist_renames_it_saying_what_changes_and_what_merges() {
    let world = world();
    let mut view = on_pink_floyd(&world);
    assert_eq!(
        act(&mut view, &world, &[Action::EditTags]),
        Handled::Consumed
    );
    assert_eq!(view.tag_dialog(), Some("Rename artist"));
    assert_eq!(view.context(), KeyContext::RenameArtist);
    let shown = text(&mut view, &world, 100, 30).join("\n");
    assert!(shown.contains("Name ▏Pink Floyd"), "{shown}");
    assert!(shown.contains("Changes 11 tracks (12 files)."), "{shown}");
    assert!(!shown.contains("merge"), "its own name\n{shown}");

    act(&mut view, &world, &[Action::ClearLine]);
    typed(&mut view, &world, "led zeppelin");
    let shown = text(&mut view, &world, 100, 30).join("\n");
    // Wrapped as the mockup is.
    assert!(
        shown.contains("Changes 11 tracks (12 files). Led Zeppelin is already an"),
        "{shown}"
    );
    assert!(
        shown.contains("artist with 2 albums, so the two merge."),
        "{shown}"
    );

    // An empty name is refused; the name typed is sent, trimmed.
    act(&mut view, &world, &[Action::ClearLine]);
    act(&mut view, &world, &[Action::Submit]);
    let shown = text(&mut view, &world, 100, 30).join("\n");
    assert!(shown.contains("The name can't be empty"), "{shown}");
    typed(&mut view, &world, " Pink Floyd (UK) ");
    let artist = view.artists.selected().unwrap().id;
    assert_eq!(
        act(&mut view, &world, &[Action::Submit]),
        Handled::Intent(Intent::RenameArtist {
            artist,
            name: "Pink Floyd (UK)".to_owned(),
        })
    );
    assert_eq!(view.tag_dialog(), None);
}

#[test]
fn an_artist_no_tag_names_is_only_shown_and_all_artists_does_nothing() {
    let mut world = world();
    let mut view = LibraryView::default();
    select(&mut view, &world, ("Pink Floyd", None, None));
    view.artists.list.select(0, view.artists.len());
    view.focus = LibraryPane::Artists;
    assert_eq!(
        act(&mut view, &world, &[Action::EditTags]),
        Handled::Ignored,
        "All artists"
    );

    let floyd = on_pink_floyd(&world).artists.selected().unwrap().id;
    world.library.made_up.push(floyd);
    let mut view = on_pink_floyd(&world);
    act(&mut view, &world, &[Action::EditTags]);
    typed(&mut view, &world, "x");
    let shown = text(&mut view, &world, 100, 30).join("\n");
    assert!(
        shown.contains("Name ▏Pink Floyd "),
        "typing does nothing\n{shown}"
    );
    assert!(
        shown.contains("No tag holds this name, so it can't be renamed."),
        "{shown}"
    );
    assert!(shown.contains("Esc close"), "{shown}");
    assert_eq!(
        act(&mut view, &world, &[Action::Submit]),
        Handled::Consumed,
        "⏎ only closes"
    );
    assert_eq!(view.tag_dialog(), None);
}

#[test]
fn an_artist_whose_tracks_cant_be_written_isnt_renamed() {
    let mut world = world();
    let view = on_wish(&world);
    world
        .library
        .read_only
        .push(view.tracks.selected().unwrap().id);
    let mut view = on_pink_floyd(&world);
    let Handled::Intent(Intent::Notify(message)) = act(&mut view, &world, &[Action::EditTags])
    else {
        panic!("no notice");
    };
    assert!(message.contains("can't write tags"), "{message}");
    assert_eq!(view.tag_dialog(), None);
}

#[test]
fn ctrl_t_shows_and_runs_only_where_a_command_applies() {
    let mut world = world();
    // Only an album command: Edit track runs nothing.
    world.album_command = "rsgain custom -a -s i \"$@\"".to_owned();
    let mut view = on_wish(&world);
    act(&mut view, &world, &[Action::EditTags]);
    let shown = text(&mut view, &world, 100, 30).join("\n");
    assert!(!shown.contains("^T"), "{shown}");
    assert!(!help_labels(&view, &world).contains(&"run"));
    assert_eq!(
        act(&mut view, &world, &[Action::RunCommand]),
        Handled::Consumed
    );
    assert_eq!(view.tag_dialog(), Some("Edit track"), "still open");

    // A track command: shown, and run on the track.
    world.track_command = "/usr/local/bin/tag \"$path\"".to_owned();
    let mut view = on_wish(&world);
    act(&mut view, &world, &[Action::EditTags]);
    let shown = text(&mut view, &world, 100, 30).join("\n");
    assert!(shown.contains("^O original   ^T run tag"), "{shown}");
    assert!(help_labels(&view, &world).contains(&"run"));
    let id = view.tracks.selected().unwrap().id;
    assert_eq!(
        act(&mut view, &world, &[Action::RunCommand]),
        Handled::Intent(Intent::RunCommand(CommandTarget::Track(id)))
    );
    assert_eq!(view.tag_dialog(), None, "closed");

    // Edit album: the album command.
    let mut view = LibraryView::default();
    select(&mut view, &world, ("Pink Floyd", Some("Animals"), None));
    view.focus = LibraryPane::Albums;
    act(&mut view, &world, &[Action::EditTags]);
    let shown = text(&mut view, &world, 100, 30).join("\n");
    assert!(shown.contains("^T run rsgain"), "{shown}");
    let album = view.albums.selected().unwrap().id;
    assert_eq!(
        act(&mut view, &world, &[Action::RunCommand]),
        Handled::Intent(Intent::RunCommand(CommandTarget::Album(album)))
    );
}

#[test]
fn ctrl_t_is_refused_while_the_dialog_has_changes() {
    let mut world = world();
    world.track_command = "tag \"$path\"".to_owned();
    let mut view = on_wish(&world);
    act(&mut view, &world, &[Action::EditTags]);
    typed(&mut view, &world, "!");
    assert_eq!(
        act(&mut view, &world, &[Action::RunCommand]),
        Handled::Consumed
    );
    let shown = text(&mut view, &world, 100, 30).join("\n");
    assert!(
        shown.contains("Save or discard the changes first"),
        "{shown}"
    );
    assert_eq!(view.tag_dialog(), Some("Edit track"));

    let mut view = on_pink_floyd(&world);
    act(&mut view, &world, &[Action::EditTags]);
    typed(&mut view, &world, "!");
    assert_eq!(
        act(&mut view, &world, &[Action::RunCommand]),
        Handled::Consumed
    );
    let shown = text(&mut view, &world, 100, 30).join("\n");
    assert!(
        shown.contains("Save or discard the changes first"),
        "{shown}"
    );
    assert_eq!(view.tag_dialog(), Some("Rename artist"));
}

#[test]
fn rename_artist_runs_on_the_artist_as_listed_even_one_no_tag_names() {
    let mut world = world();
    world.track_command = "tag \"$path\"".to_owned();
    let floyd = on_pink_floyd(&world).artists.selected().unwrap().id;
    world.library.made_up.push(floyd);
    let mut view = on_pink_floyd(&world);
    act(&mut view, &world, &[Action::EditTags]);
    let shown = text(&mut view, &world, 100, 30).join("\n");
    assert!(shown.contains("Esc close      ^T run tag"), "{shown}");
    assert!(help_labels(&view, &world).contains(&"run"));
    assert_eq!(
        act(&mut view, &world, &[Action::RunCommand]),
        Handled::Intent(Intent::RunCommand(CommandTarget::Artist(
            ArtistScope::AlbumArtist(floyd)
        )))
    );
}

#[test]
fn more_than_one_run_is_asked_about_first() {
    let world = world();
    let mut view = LibraryView::default();
    let question = "Run rsgain on 26 tracks (52 files, 2 folders)?";
    view.command(ViewCommand::ConfirmCommand(question.to_owned()));
    assert_eq!(view.tag_dialog(), Some("Run command?"));
    assert_eq!(view.context(), KeyContext::Confirm);
    let shown = text(&mut view, &world, 100, 30).join("\n");
    assert!(shown.contains(question), "{shown}");
    assert!(shown.contains("y run"), "{shown}");
    assert_eq!(
        act(&mut view, &world, &[Action::Confirm]),
        Handled::Intent(Intent::ConfirmCommand(true))
    );
    assert_eq!(view.tag_dialog(), None);
    view.command(ViewCommand::ConfirmCommand(question.to_owned()));
    assert_eq!(
        act(&mut view, &world, &[Action::Cancel]),
        Handled::Intent(Intent::ConfirmCommand(false))
    );
    assert_eq!(view.tag_dialog(), None);
}

#[test]
fn the_tag_dialogs_edit_the_edition_after_the_album() {
    let mut world = world();
    let fotd = world.library.add(
        "Iron Maiden",
        "Fear of the Dark",
        1992,
        &[
            (1, "Be Quick or Be Dead", 204),
            (2, "From Here to Eternity", 218),
        ],
    );
    world.library.set_edition(fotd, "2015 Remaster");
    let mut view = LibraryView::default().with_home(PathBuf::from("/music"));
    select(
        &mut view,
        &world,
        (
            "Iron Maiden",
            Some("Fear of the Dark"),
            Some("Be Quick or Be Dead"),
        ),
    );
    view.focus = LibraryPane::Tracks;
    act(&mut view, &world, &[Action::EditTags]);
    let shown = text(&mut view, &world, 100, 30);
    let row = |label: &str| {
        shown
            .iter()
            .position(|line| line.contains(&format!("{label:<14}▏")))
            .unwrap_or_else(|| panic!("{label}\n{}", shown.join("\n")))
    };
    assert_eq!(row("Edition"), row("Album") + 1, "{}", shown.join("\n"));
    assert!(
        shown[row("Edition")].contains("▏2015 Remaster"),
        "{}",
        shown.join("\n")
    );
    // Title, Artist, Album artist, Album, then Edition.
    for _ in 0..4 {
        act(&mut view, &world, &[Action::Down]);
    }
    act(&mut view, &world, &[Action::ClearLine]);
    typed(&mut view, &world, "Expanded Edition");
    let id = view.tracks.selected().unwrap().id;
    assert_eq!(
        act(&mut view, &world, &[Action::Submit]),
        Handled::Intent(Intent::EditTags {
            tracks: vec![id],
            edits: vec![TagEdit::set(TagField::Edition, ["Expanded Edition"])],
        })
    );

    // Edit album: Album, then Edition; emptied, it's removed from every track.
    view.focus = LibraryPane::Albums;
    act(&mut view, &world, &[Action::EditTags]);
    assert_eq!(view.tag_dialog(), Some("Edit album"));
    let shown = text(&mut view, &world, 100, 30).join("\n");
    assert!(shown.contains("Edition       ▏2015 Remaster"), "{shown}");
    act(&mut view, &world, &[Action::Down]);
    act(&mut view, &world, &[Action::ClearLine]);
    let tracks: Vec<TrackId> = view.tracks.rows().iter().map(|row| row.id).collect();
    assert_eq!(
        act(&mut view, &world, &[Action::Submit]),
        Handled::Intent(Intent::EditTags {
            tracks,
            edits: vec![TagEdit::remove(TagField::Edition)],
        })
    );
}

/// The mockups' library with Iron Maiden: *Piece of Mind* (1983, Deluxe Edition), and *Fear of
/// the Dark* (1992) twice, the original and the 2015 Remaster.
fn maiden() -> World {
    let mut world = world();
    let piece = world.library.add(
        "Iron Maiden",
        "Piece of Mind",
        1983,
        &[(1, "Where Eagles Dare", 368)],
    );
    world.library.set_edition(piece, "Deluxe Edition");
    world.library.add(
        "Iron Maiden",
        "Fear of the Dark",
        1992,
        &[(1, "Be Quick or Be Dead", 204)],
    );
    let remaster = world.library.add(
        "Iron Maiden",
        "Fear of the Dark",
        1992,
        &[(1, "Be Quick or Be Dead", 204)],
    );
    world.library.set_edition(remaster, "2015 Remaster");
    world
}

/// The album titles the Albums pane shows, after *All albums*.
fn album_titles(view: &LibraryView) -> Vec<String> {
    view.albums
        .rows()
        .iter()
        .map(|album| album.title.clone())
        .collect()
}

#[test]
fn an_edition_shows_to_tell_albums_apart_or_always_when_set() {
    let mut world = maiden();
    let mut view = LibraryView::default();
    select(&mut view, &world, ("Iron Maiden", None, None));
    assert_eq!(
        album_titles(&view),
        [
            "Piece of Mind",
            "Fear of the Dark",
            "Fear of the Dark (2015 Remaster)"
        ],
        "only where two albums share a title"
    );
    let shown = text(&mut view, &world, 120, 30).join("\n");
    assert!(
        shown.contains("Fear of the Dark (2015 Remaster)"),
        "{shown}"
    );

    // Set: every edition, read again at once.
    world.ui.show_editions = true;
    view.refresh(LibraryPane::Tracks, &world.ctx());
    assert_eq!(
        album_titles(&view),
        [
            "Piece of Mind (Deluxe Edition)",
            "Fear of the Dark",
            "Fear of the Dark (2015 Remaster)"
        ]
    );
    // Under *All albums*, a track's album is shown the same way.
    let albums: Vec<String> = view
        .tracks
        .rows()
        .iter()
        .map(|row| row.album.clone())
        .collect();
    assert_eq!(
        albums,
        [
            "Piece of Mind (Deluxe Edition)",
            "Fear of the Dark",
            "Fear of the Dark (2015 Remaster)"
        ]
    );

    world.ui.show_editions = false;
    view.refresh(LibraryPane::Tracks, &world.ctx());
    assert_eq!(album_titles(&view)[0], "Piece of Mind", "and back");
}

#[test]
fn quick_find_and_the_breadcrumb_go_by_the_title_shown() {
    let world = maiden();
    let mut view = LibraryView::default();
    select(&mut view, &world, ("Iron Maiden", None, None));
    view.focus = LibraryPane::Albums;
    find(&mut view, &world, "remaster");
    assert_eq!(
        view.albums.selected().map(|album| album.title.as_str()),
        Some("Fear of the Dark (2015 Remaster)")
    );
    view.focus = LibraryPane::Tracks;
    let shown = text(&mut view, &world, 50, 30).join("\n");
    assert!(
        shown.contains("Iron Maiden › Fear of the Dark (2015"),
        "the narrow layout's breadcrumb\n{shown}"
    );
}
