// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use sap_core::ports::LibraryRead;
use sap_core::queue::QueueOp;
use sap_core::status::PlayerStatus;

use super::*;
use crate::component::ViewCtx;
use crate::graphics::testing::{FakeArt, blocks_cache, caps};
use crate::graphics::{ArtPainter, Artwork, ArtworkCache, ImageProtocol};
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
fn an_image_entry_cut_off_at_the_bottom_shows_the_placeholder() {
    let mut world = world();
    // Album 1 (Led Zeppelin IV) has an image.
    world.library = FakeLibrary::default();
    world.library.add(
        "Led Zeppelin",
        "Led Zeppelin IV",
        1971,
        &[(1, "Black Dog", 296)],
    );
    // Rows: the filter row, the top border, *All albums* (3 lines), then the album: the
    // album's art starts at y 5 and is whole in 10 lines, cut off in 7.
    let art_x = {
        let whole = sixel_frames(&world, 10);
        (0..whole.area.width)
            .find(|&x| whole[(x, 5)].symbol().starts_with('\x1b'))
            .expect("the image, whole")
    };
    let cut = sixel_frames(&world, 7);
    assert_eq!(cut[(art_x, 5)].symbol(), "░", "the placeholder, cut off");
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
    assert_eq!(act(&mut view, &world, &[Action::Append]), Handled::Ignored);
}

#[test]
fn v_cycles_the_focused_panes_style() {
    let world = world();
    let mut view = LibraryView::default();
    act(&mut view, &world, &[Action::FocusRight, Action::CycleView]);
    assert_eq!(view.style(LibraryPane::Albums), EntryStyle::Text);
    assert_eq!(view.style(LibraryPane::Artists), EntryStyle::Artwork);
    assert_eq!(view.style(LibraryPane::Tracks), EntryStyle::Artwork);
    act(&mut view, &world, &[Action::CycleView]);
    assert_eq!(view.style(LibraryPane::Albums), EntryStyle::Artwork);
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
    // 3 : 3 : 4 of 50 columns: the Artists and Albums panes are 15 wide.
    let lines = text(&mut view, &world, 50, 8);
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
