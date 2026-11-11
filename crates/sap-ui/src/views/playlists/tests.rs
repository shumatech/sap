// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use sap_core::model::{PlaylistId, TrackId};

use super::*;
use crate::keymap::{Key, KeyChord};
use crate::snapshot;
use crate::testing::World;

const DAY: Duration = Duration::from_hours(24);

fn home() -> PathBuf {
    PathBuf::from("/home/u")
}

/// The road trip's first eight entries, as in the mockup.
const ROAD_TRIP: [(&str, &str); 8] = [
    ("Baba O'Riley", "The Who"),
    ("Go Your Own Way", "Fleetwood Mac"),
    ("Hotel California", "Eagles"),
    ("Tom Sawyer", "Rush"),
    ("Kashmir", "Led Zeppelin"),
    ("Born to Run", "Bruce Springsteen"),
    ("More Than a Feeling", "Boston"),
    ("Running on Empty", "Jackson Browne"),
];

fn entry(title: &str, artist: &str, id: i64) -> PlaylistEntry {
    PlaylistEntry {
        track: Some(TrackId(id)),
        title: title.to_owned(),
        artist: Some(artist.to_owned()),
        duration: Some(Duration::from_secs(240)),
        missing: false,
    }
}

/// `count` entries, the first from `named`, the rest numbered.
fn entries(named: &[(&str, &str)], count: usize) -> Vec<PlaylistEntry> {
    (0..count)
        .map(|index| {
            let id = i64::try_from(index).unwrap() + 1;
            match named.get(index) {
                Some((title, artist)) => entry(title, artist, id),
                None => entry(&format!("Song {id}"), "Various", id),
            }
        })
        .collect()
}

/// A playlist in the directory called `name`, `minutes` long, changed `age` ago.
/// The next playlist's id.
static NEXT_ID: AtomicI64 = AtomicI64::new(1);

fn info(name: &str, tracks: usize, minutes: u64, age: Duration, world: &World) -> PlaylistInfo {
    PlaylistInfo {
        id: PlaylistId(NEXT_ID.fetch_add(1, Ordering::Relaxed)),
        file: Some(PathBuf::from(format!(
            "/home/u/Music/Playlists/{name}.m3u8"
        ))),
        name: name.to_owned(),
        elsewhere: false,
        tracks,
        missing: 0,
        duration: Duration::from_secs(minutes * 60),
        modified: Some(world.wall - age),
        problem: None,
    }
}

/// The §3.8 mockup's four playlists.
fn mockup() -> World {
    let mut world = World::new();
    let mut summer = info("summer-mix", 17, 63, DAY * 5, &world);
    summer.file = Some(PathBuf::from("/home/u/Downloads/summer-mix.m3u"));
    summer.elsewhere = true;
    summer.missing = 2;
    let mut summer_entries = entries(&[], 17);
    for gone in &mut summer_entries[3..5] {
        gone.missing = true;
    }
    world.playlists.playlists = vec![
        (
            info("Late Night Ambient", 24, 102, DAY * 3, &world),
            entries(&[], 24),
        ),
        (
            info("Road Trip Classics", 38, 171, DAY + DAY / 4, &world),
            entries(&ROAD_TRIP, 38),
        ),
        (info("Running", 61, 245, DAY * 14, &world), entries(&[], 61)),
        (summer, summer_entries),
    ];
    world
}

fn draw(view: &mut PlaylistsView, world: &World, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| view.render(frame, frame.area(), &world.ctx()))
        .unwrap();
    snapshot::describe(terminal.backend().buffer())
}

fn act(view: &mut PlaylistsView, world: &World, action: Action) -> Handled {
    view.handle(action, &world.ctx())
}

fn type_in(view: &mut PlaylistsView, world: &World, text: &str) {
    for c in text.chars() {
        assert_eq!(view.key(KeyChord::char(c), &world.ctx()), Handled::Consumed);
    }
}

fn id(world: &World, index: usize) -> PlaylistId {
    world.playlists.playlists[index].0.id
}

#[test]
fn snapshot_playlists() {
    let world = mockup();
    let mut view = PlaylistsView::new(home());
    act(&mut view, &world, Action::Down);
    let wide = draw(&mut view, &world, 100, 14);
    let narrow = draw(&mut view, &world, 50, 10);
    act(&mut view, &world, Action::CycleView);
    let hidden = draw(&mut view, &world, 100, 6);
    insta::assert_snapshot!(format!(
        "wide\n{wide}\nnarrow\n{narrow}\nwithout the preview\n{hidden}"
    ));
}

#[test]
fn snapshot_the_focused_preview() {
    let world = mockup();
    let mut view = PlaylistsView::new(home());
    act(&mut view, &world, Action::Bottom);
    act(&mut view, &world, Action::FocusRight);
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::Down);
    let missing = draw(&mut view, &world, 100, 8);
    let narrow = draw(&mut view, &world, 50, 8);
    insta::assert_snapshot!(format!("external, focused\n{missing}\nnarrow\n{narrow}"));
}

#[test]
fn snapshot_empty_unreadable_and_not_found() {
    let empty = World::new();
    let mut view = PlaylistsView::new(home());
    let none = draw(&mut view, &empty, 80, 6);
    let mut failing = World::new();
    failing.playlists.fail = true;
    let mut view = PlaylistsView::new(home());
    let unreadable = draw(&mut view, &failing, 80, 5);
    let mut gone = World::new();
    let mut lost = info("lost", 0, 0, DAY, &gone);
    lost.file = Some(PathBuf::from("/media/usb/lost.m3u"));
    lost.elsewhere = true;
    lost.modified = None;
    lost.problem = Some("not found".to_owned());
    let blank = info("Blank", 0, 0, DAY, &gone);
    gone.playlists.playlists = vec![(blank, Vec::new()), (lost, Vec::new())];
    let mut view = PlaylistsView::new(home());
    let empty_playlist = draw(&mut view, &gone, 80, 6);
    act(&mut view, &gone, Action::Down);
    let not_found = draw(&mut view, &gone, 80, 6);
    insta::assert_snapshot!(format!(
        "no playlists\n{none}\nunreadable\n{unreadable}\nan empty playlist\n{empty_playlist}\n\
         not found\n{not_found}"
    ));
}

#[test]
fn the_load_keys_ask_for_the_highlighted_playlist() {
    let world = mockup();
    let mut view = PlaylistsView::new(home());
    act(&mut view, &world, Action::Down);
    let road_trip = id(&world, 1);
    assert_eq!(
        act(&mut view, &world, Action::Activate),
        Handled::Intent(Intent::PlayPlaylist {
            playlist: road_trip,
            at: Where::Replace,
            from: None,
        })
    );
    for (action, at) in [
        (Action::Append, Where::End),
        (Action::Prepend, Where::Start),
        (Action::PlayNext, Where::Next),
    ] {
        assert_eq!(
            act(&mut view, &world, action),
            Handled::Intent(Intent::EnqueuePlaylist {
                playlist: road_trip,
                at
            }),
            "{action:?}"
        );
    }
}

#[test]
fn a_playlist_that_cannot_be_read_loads_nothing() {
    let mut world = World::new();
    let mut lost = info("lost", 0, 0, DAY, &world);
    lost.problem = Some("not found".to_owned());
    world.playlists.playlists = vec![(lost, Vec::new())];
    let mut view = PlaylistsView::new(home());
    assert_eq!(act(&mut view, &world, Action::Activate), Handled::Consumed);
    assert_eq!(act(&mut view, &world, Action::Append), Handled::Consumed);
    assert_eq!(
        act(&mut view, &world, Action::FocusRight),
        Handled::Consumed
    );
    assert_eq!(view.focus, Focus::List, "nothing to preview");
    assert_eq!(world.playlists.previews.get(), 0, "its file isn't read");

    let empty = World::new();
    let mut view = PlaylistsView::new(home());
    assert_eq!(act(&mut view, &empty, Action::Activate), Handled::Consumed);
}

#[test]
fn enter_in_the_preview_plays_from_its_entry() {
    let world = mockup();
    let mut view = PlaylistsView::new(home());
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::FocusRight);
    assert_eq!(view.context(), KeyContext::PlaylistPreview);
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::Down);
    assert_eq!(
        act(&mut view, &world, Action::Activate),
        Handled::Intent(Intent::PlayPlaylist {
            playlist: id(&world, 1),
            at: Where::Replace,
            from: Some(2),
        })
    );
    assert_eq!(
        act(&mut view, &world, Action::Append),
        Handled::Ignored,
        "the preview only plays"
    );
    act(&mut view, &world, Action::FocusLeft);
    assert_eq!(view.context(), KeyContext::Playlists);
    act(&mut view, &world, Action::FocusRight);
    assert_eq!(view.preview.selected(), Some(0), "back at the top");
}

#[test]
fn the_preview_follows_the_cursor_and_starts_at_the_top() {
    let world = mockup();
    let mut view = PlaylistsView::new(home());
    draw(&mut view, &world, 100, 10);
    assert_eq!(view.preview.entries().len(), 24);
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::FocusRight);
    act(&mut view, &world, Action::Bottom);
    assert_eq!(view.preview.selected(), Some(37));
    act(&mut view, &world, Action::FocusLeft);
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::FocusRight);
    assert_eq!(view.preview.entries().len(), 61, "Running");
    assert_eq!(view.preview.selected(), Some(0));
    let reads = world.playlists.previews.get();
    draw(&mut view, &world, 100, 10);
    act(&mut view, &world, Action::Down);
    assert_eq!(
        world.playlists.previews.get(),
        reads,
        "a preview is read once"
    );
}

#[test]
fn moving_through_the_list_reads_no_previews_while_hidden() {
    let world = mockup();
    let mut view = PlaylistsView::new(home());
    act(&mut view, &world, Action::CycleView);
    for _ in 0..3 {
        act(&mut view, &world, Action::Down);
        draw(&mut view, &world, 100, 10);
    }
    assert_eq!(world.playlists.previews.get(), 0);
    act(&mut view, &world, Action::FocusRight);
    assert!(view.previewing, "→ shows the preview again");
    assert_eq!(view.focus, Focus::Preview);
}

#[test]
fn a_library_change_reads_the_list_again_keeping_the_cursor() {
    let mut world = mockup();
    let mut view = PlaylistsView::new(home());
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::FocusRight);
    act(&mut view, &world, Action::Down);
    assert_eq!(world.playlists.lists.get(), 1);

    let first = world.playlists.playlists.remove(0);
    world.playlists.playlists.push(first);
    world.playlists.playlists[1]
        .1
        .push(entry("Encore", "Everyone", 99));
    world.library_version += 1;
    act(&mut view, &world, Action::Down);
    assert_eq!(world.playlists.lists.get(), 2);
    assert_eq!(
        view.selected().map(|info| info.name.as_str()),
        Some("Running"),
        "the cursor stays on its playlist"
    );
    assert_eq!(
        view.preview.entries().len(),
        62,
        "the preview is read again"
    );
    assert_eq!(view.preview.selected(), Some(2), "keeping its cursor");

    world.playlists.playlists.clear();
    world.library_version += 1;
    act(&mut view, &world, Action::Down);
    assert_eq!(view.focus, Focus::List, "nothing left to preview");
}

#[test]
fn quick_find_narrows_the_list_and_the_preview() {
    let world = mockup();
    let mut view = PlaylistsView::new(home());
    act(&mut view, &world, Action::QuickFind);
    assert_eq!(view.context(), KeyContext::QuickFindInput);
    type_in(&mut view, &world, "summer");
    assert_eq!(
        view.selected().map(|info| info.name.as_str()),
        Some("summer-mix"),
        "an external playlist is found by its file name"
    );
    // `→` keeps the narrowing and goes into the preview.
    view.key(KeyChord::new(Key::Right), &world.ctx());
    assert_eq!(view.context(), KeyContext::PlaylistPreview);
    assert_eq!(view.find.count().as_deref(), Some("1 of 4"));
    act(&mut view, &world, Action::FocusLeft);

    act(&mut view, &world, Action::Back);
    act(&mut view, &world, Action::Up);
    act(&mut view, &world, Action::Up);
    act(&mut view, &world, Action::FocusRight);
    act(&mut view, &world, Action::QuickFind);
    type_in(&mut view, &world, "eagles");
    act(&mut view, &world, Action::Submit);
    assert_eq!(
        act(&mut view, &world, Action::Activate),
        Handled::Intent(Intent::PlayPlaylist {
            playlist: id(&world, 1),
            at: Where::Replace,
            from: Some(2),
        }),
        "Hotel California, found by its artist"
    );
    let shown = draw(&mut view, &world, 100, 6);
    insta::assert_snapshot!(shown);
    act(&mut view, &world, Action::FocusLeft);
    assert!(
        !view.preview.find.is_open(),
        "leaving the preview ends its quick-find"
    );
}

#[test]
fn the_tab_bar_counts_the_playlists() {
    let world = mockup();
    let mut view = PlaylistsView::new(home());
    draw(&mut view, &world, 100, 10);
    assert_eq!(view.status(&world.ctx()).as_deref(), Some("4 playlists"));
    let empty = World::new();
    let mut view = PlaylistsView::new(home());
    draw(&mut view, &empty, 100, 10);
    assert_eq!(view.status(&empty.ctx()), None);
}
