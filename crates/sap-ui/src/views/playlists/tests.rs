// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::Position;
use sap_core::filter::{ParseError, parse};
use sap_core::model::{FilterEntry, PlaylistId, PlaylistKind, TrackId};
use sap_core::ports::PreviewLine;

use super::*;
use crate::keymap::{Key, KeyChord};
use crate::mouse::{Mouse, MouseKind};
use crate::snapshot;
use crate::testing::{World, row_cell};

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
        kind: PlaylistKind::M3u,
        file: Some(PathBuf::from(format!(
            "/home/u/Music/Playlists/{name}.m3u8"
        ))),
        name: name.to_owned(),
        elsewhere: false,
        filters: 0,
        tracks,
        missing: 0,
        duration: Duration::from_secs(minutes * 60),
        modified: Some(world.wall - age),
        problem: None,
        unsaved: false,
        undoable: false,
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

/// The §3.8 filter playlists mockup: *Running* is now *Seventies Rock*, four filters, the last
/// of which doesn't parse.
fn with_seventies() -> World {
    let mut world = mockup();
    let mut seventies = info("Seventies Rock", 1_242, 4_570, DAY + DAY / 4, &world);
    seventies.kind = PlaylistKind::Filter;
    seventies.file = Some(PathBuf::from("/home/u/Music/Playlists/Seventies Rock.flt"));
    seventies.filters = 4;
    let id = seventies.id;
    world.playlists.playlists[2] = (seventies, Vec::new());
    let filter = |line: usize, text: &str, adds: Result<usize, ParseError>| FilterEntry {
        line,
        text: text.to_owned(),
        adds,
    };
    world.playlists.filters = vec![(
        id,
        vec![
            filter(2, "genre=rock year=1970..1979", Ok(1_204)),
            filter(3, "artist==\"Pink Floyd\"", Ok(38)),
            filter(4, "album=\"dark side\" -t=live", Ok(0)),
            filter(5, "yeer>1970", Err(parse("yeer>1970").unwrap_err())),
        ],
    )];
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
    assert_eq!(view.preview.len(), 24);
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::FocusRight);
    act(&mut view, &world, Action::Bottom);
    assert_eq!(view.preview.selected(), Some(37));
    act(&mut view, &world, Action::FocusLeft);
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::FocusRight);
    assert_eq!(view.preview.len(), 61, "Running");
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
    assert_eq!(view.preview.len(), 62, "the preview is read again");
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

fn notice(view: &PlaylistsView) -> Option<&str> {
    view.notice()
}

#[test]
fn o_opens_the_picker_and_the_cursor_goes_to_what_was_added() {
    let mut world = mockup();
    let mut view = PlaylistsView::new(home());
    draw(&mut view, &world, 100, 10);
    assert_eq!(
        act(&mut view, &world, Action::OpenFile),
        Handled::Intent(Intent::OpenPicker(PickerRequest {
            purpose: PickerPurpose::OpenPlaylist,
            start: None,
        }))
    );
    // The library lists it, then says what it added.
    let mut new = info("new", 3, 10, DAY, &world);
    new.file = Some(PathBuf::from("/home/u/Downloads/new.m3u"));
    new.elsewhere = true;
    let added = new.id;
    world.playlists.playlists.push((new, entries(&[], 3)));
    world.library_version += 1;
    view.command(ViewCommand::PlaylistsAdded {
        from: PathBuf::from("/home/u/Downloads/new.m3u"),
        playlists: vec![added],
        new: 1,
    });
    draw(&mut view, &world, 100, 10);
    assert_eq!(view.selected().map(|info| info.id), Some(added));
    assert_eq!(notice(&view), None, "one new playlist needs no notice");
}

#[test]
fn opening_a_folder_says_how_many_were_added() {
    let world = mockup();
    let mut view = PlaylistsView::new(home());
    let mut added = |found: usize, new: usize| {
        view.command(ViewCommand::PlaylistsAdded {
            from: PathBuf::from("/home/u/Music"),
            playlists: (0..found).map(|index| id(&world, index)).collect(),
            new,
        });
        draw(&mut view, &world, 100, 10);
        (
            view.notice().map(str::to_owned),
            view.selected().map(|info| info.id),
        )
    };
    assert_eq!(
        added(3, 3),
        (
            Some("Added 3 playlists from ~/Music".to_owned()),
            Some(id(&world, 0))
        )
    );
    assert_eq!(
        added(3, 1).0.as_deref(),
        Some("Added 1 playlist from ~/Music (2 already listed)")
    );
    assert_eq!(
        added(2, 0).0.as_deref(),
        Some("No new playlists in ~/Music (2 already listed)")
    );
    assert_eq!(added(1, 0).0.as_deref(), Some("~/Music is already listed"));
    assert_eq!(added(0, 0).0.as_deref(), Some("No playlists in ~/Music"));
}

#[test]
fn n_renames_the_playlist_and_the_cursor_follows_it() {
    let mut world = mockup();
    let mut view = PlaylistsView::new(home());
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::Rename);
    assert_eq!(view.dialog(), Some("Rename playlist"));
    assert_eq!(view.context(), KeyContext::Prompt);
    let prompt = draw(&mut view, &world, 100, 12);
    act(&mut view, &world, Action::ClearLine);
    type_in(&mut view, &world, " Summer ");
    assert_eq!(
        act(&mut view, &world, Action::Submit),
        Handled::Intent(Intent::RenamePlaylist {
            playlist: id(&world, 1),
            name: "Summer".to_owned(),
        })
    );
    assert_eq!(view.dialog(), None);
    // The app renames the file, and the library's row follows it.
    let (info, _) = &mut world.playlists.playlists[1];
    info.name = "Summer".to_owned();
    info.file = Some(PathBuf::from("/home/u/Music/Playlists/Summer.m3u8"));
    let summer = world.playlists.playlists.remove(1);
    world.playlists.playlists.insert(2, summer);
    world.library_version += 1;
    draw(&mut view, &world, 100, 12);
    assert_eq!(
        view.selected().map(|info| info.name.as_str()),
        Some("Summer"),
        "the cursor stays on it, by its id"
    );
    insta::assert_snapshot!(prompt);
}

#[test]
fn a_rename_that_cannot_be_done_says_why() {
    let world = mockup();
    let mut view = PlaylistsView::new(home());
    let rename_to = |view: &mut PlaylistsView, name: &str| {
        act(view, &world, Action::Rename);
        act(view, &world, Action::ClearLine);
        type_in(view, &world, name);
        act(view, &world, Action::Submit)
    };
    act(&mut view, &world, Action::Down);
    assert_eq!(rename_to(&mut view, "AC/DC"), Handled::Consumed);
    assert_eq!(notice(&view), Some("\"AC/DC\" can't be a playlist name"));
    assert_eq!(rename_to(&mut view, "Running"), Handled::Consumed);
    assert_eq!(
        notice(&view),
        Some("There's already a playlist called Running")
    );
    let screen = draw(&mut view, &world, 100, 8);
    act(&mut view, &world, Action::Down);
    assert_eq!(notice(&view), None, "until the next key");
    act(&mut view, &world, Action::Up);
    assert_eq!(
        rename_to(&mut view, "Road Trip Classics"),
        Handled::Consumed,
        "the same name: nothing to do"
    );
    assert_eq!(notice(&view), None);
    assert_eq!(
        rename_to(&mut view, "road trip classics"),
        Handled::Intent(Intent::RenamePlaylist {
            playlist: id(&world, 1),
            name: "road trip classics".to_owned(),
        }),
        "only the case changes"
    );
    act(&mut view, &world, Action::Rename);
    act(&mut view, &world, Action::Back);
    assert_eq!(view.dialog(), None, "Esc cancels");
    insta::assert_snapshot!(screen);
}

#[test]
fn a_playlist_that_is_not_found_cannot_be_renamed() {
    let mut world = World::new();
    let mut lost = info("lost", 0, 0, DAY, &world);
    lost.problem = Some("not found".to_owned());
    world.playlists.playlists = vec![(lost, Vec::new())];
    let mut view = PlaylistsView::new(home());
    act(&mut view, &world, Action::Rename);
    assert_eq!(view.dialog(), None);
    assert_eq!(notice(&view), Some("Can't rename lost: not found"));
}

#[test]
fn d_takes_a_playlist_off_the_list_and_only_y_does() {
    let world = mockup();
    let mut view = PlaylistsView::new(home());
    act(&mut view, &world, Action::Bottom);
    act(&mut view, &world, Action::Delete);
    assert_eq!(view.dialog(), Some("Remove playlist?"));
    assert_eq!(view.context(), KeyContext::Confirm);
    let dialog = draw(&mut view, &world, 100, 14);
    assert_eq!(act(&mut view, &world, Action::Activate), Handled::Consumed);
    assert_eq!(view.dialog(), Some("Remove playlist?"), "⏎ does nothing");
    act(&mut view, &world, Action::Cancel);
    assert_eq!(view.dialog(), None);
    act(&mut view, &world, Action::Delete);
    assert_eq!(
        act(&mut view, &world, Action::Confirm),
        Handled::Intent(Intent::RemovePlaylist(id(&world, 3)))
    );
    insta::assert_snapshot!(dialog);
}

#[test]
fn the_playlist_selected_and_the_preview_are_remembered() {
    let world = mockup();
    let mut view = PlaylistsView::new(home());
    draw(&mut view, &world, 120, 20);
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::CycleView);
    let mut memory = ViewMemory::default();
    view.remember(&mut memory);
    assert_eq!(memory.playlists.preview, Some(false));
    assert_eq!(memory.playlists.playlist, Some(id(&world, 1)));

    let mut back = PlaylistsView::new(home());
    back.recall(&memory);
    draw(&mut back, &world, 120, 20);
    assert_eq!(back.selected().map(|info| info.id), Some(id(&world, 1)));
    assert!(!back.previewing);

    memory.playlists.playlist = Some(PlaylistId(999));
    let mut gone = PlaylistsView::new(home());
    gone.recall(&memory);
    draw(&mut gone, &world, 120, 20);
    assert_eq!(gone.list.cursor(), 0, "gone: the first");
}

fn mouse(view: &mut PlaylistsView, world: &World, kind: MouseKind, at: Position) -> Handled {
    view.mouse(Mouse::new(kind, at.x, at.y), &world.ctx())
}

#[test]
fn a_click_picks_a_playlist_and_a_double_click_plays_it() {
    let world = mockup();
    let mut view = PlaylistsView::new(home());
    draw(&mut view, &world, 100, 20);
    let road_trip = row_cell(&view.list, 1);
    assert_eq!(
        mouse(&mut view, &world, MouseKind::Press, road_trip),
        Handled::Consumed
    );
    assert_eq!(view.selected().map(|info| info.id), Some(id(&world, 1)));
    assert_eq!(
        mouse(&mut view, &world, MouseKind::DoubleClick, road_trip),
        Handled::Intent(Intent::PlayPlaylist {
            playlist: id(&world, 1),
            at: Where::Replace,
            from: None,
        })
    );
    // The wheel stops at the ends.
    for _ in 0..6 {
        mouse(&mut view, &world, MouseKind::ScrollDown, road_trip);
    }
    assert_eq!(view.selected().map(|info| info.id), Some(id(&world, 3)));
    assert_eq!(
        mouse(&mut view, &world, MouseKind::Drag, road_trip),
        Handled::Ignored
    );
}

#[test]
fn a_click_in_the_preview_focuses_it_on_that_entry() {
    let world = mockup();
    let mut view = PlaylistsView::new(home());
    act(&mut view, &world, Action::Down);
    draw(&mut view, &world, 100, 20);
    // Unfocused, the preview lists the entries from the top: the fourth line is *Tom Sawyer*.
    let preview = view.preview_area;
    let tom = Position::new(preview.x + 4, preview.y + 3);
    mouse(&mut view, &world, MouseKind::Press, tom);
    assert_eq!(view.context(), KeyContext::PlaylistPreview);
    assert_eq!(view.preview.selected(), Some(3));
    draw(&mut view, &world, 100, 20);
    let kashmir = row_cell(&view.preview.list, 4);
    mouse(&mut view, &world, MouseKind::Press, kashmir);
    assert_eq!(view.preview.selected(), Some(4));
    assert_eq!(
        mouse(&mut view, &world, MouseKind::DoubleClick, kashmir),
        Handled::Intent(Intent::PlayPlaylist {
            playlist: id(&world, 1),
            at: Where::Replace,
            from: Some(4),
        })
    );
    mouse(&mut view, &world, MouseKind::ScrollUp, kashmir);
    assert_eq!(view.preview.selected(), Some(3));
    // Back to the list: it takes focus, and the preview starts at the top again.
    let list = row_cell(&view.list, 1);
    mouse(&mut view, &world, MouseKind::Press, list);
    assert_eq!(view.context(), KeyContext::Playlists);
    assert_eq!(view.preview.list.cursor(), 0);
}

#[test]
fn a_dialog_takes_no_clicks() {
    let world = mockup();
    let mut view = PlaylistsView::new(home());
    draw(&mut view, &world, 100, 20);
    let at = row_cell(&view.list, 2);
    act(&mut view, &world, Action::Delete);
    assert!(view.dialog.is_some());
    assert_eq!(
        mouse(&mut view, &world, MouseKind::Press, at),
        Handled::Consumed
    );
    assert_eq!(view.selected().map(|info| info.id), Some(id(&world, 0)));
}

#[test]
fn snapshot_a_filter_playlist() {
    let world = with_seventies();
    let mut view = PlaylistsView::new(home());
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::Down);
    let listed = draw(&mut view, &world, 100, 14);
    act(&mut view, &world, Action::FocusRight);
    act(&mut view, &world, Action::Bottom);
    let bad_line = draw(&mut view, &world, 100, 14);
    act(&mut view, &world, Action::Up);
    let good_line = draw(&mut view, &world, 100, 8);
    let narrow = draw(&mut view, &world, 40, 8);
    insta::assert_snapshot!(format!(
        "listed\n{listed}\nfocused on the line that doesn't parse\n{bad_line}\n\
         on a line that does\n{good_line}\nnarrow\n{narrow}"
    ));
}

#[test]
fn a_filter_playlists_keys_load_it_and_play_from_a_line() {
    let world = with_seventies();
    let seventies = id(&world, 2);
    let mut view = PlaylistsView::new(home());
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::Down);
    assert_eq!(
        act(&mut view, &world, Action::Append),
        Handled::Intent(Intent::EnqueuePlaylist {
            playlist: seventies,
            at: Where::End,
        })
    );
    act(&mut view, &world, Action::FocusRight);
    act(&mut view, &world, Action::Down);
    assert_eq!(
        act(&mut view, &world, Action::Activate),
        Handled::Intent(Intent::PlayPlaylist {
            playlist: seventies,
            at: Where::Replace,
            from: Some(1),
        }),
        "from its second line"
    );
}

#[test]
fn quick_find_in_a_filter_playlists_preview_matches_the_filters() {
    let world = with_seventies();
    let mut view = PlaylistsView::new(home());
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::FocusRight);
    act(&mut view, &world, Action::QuickFind);
    type_in(&mut view, &world, "floyd");
    let found = draw(&mut view, &world, 100, 8);
    assert!(found.contains("1 of 4"), "{found}");
    assert_eq!(view.preview.selected(), Some(1));
}

#[test]
fn e_edits_a_filter_playlists_line_in_the_library() {
    let world = with_seventies();
    let seventies = id(&world, 2);
    let mut view = PlaylistsView::new(home());
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::FocusRight);
    let labels = |view: &PlaylistsView| -> Vec<&str> {
        view.help(&world.ctx())
            .into_iter()
            .map(|item| item.label)
            .collect()
    };
    assert!(labels(&view).contains(&"edit"));
    act(&mut view, &world, Action::Down);
    assert_eq!(
        act(&mut view, &world, Action::EditLine),
        Handled::Intent(Intent::EditFilterLine(LineEdit {
            playlist: seventies,
            name: "Seventies Rock".to_owned(),
            number: 2,
            count: 4,
            line: 3,
            text: "artist==\"Pink Floyd\"".to_owned(),
        }))
    );

    act(&mut view, &world, Action::FocusLeft);
    act(&mut view, &world, Action::Up);
    act(&mut view, &world, Action::FocusRight);
    assert_eq!(
        act(&mut view, &world, Action::EditLine),
        Handled::Consumed,
        "an M3U has no lines to edit"
    );
    assert!(!labels(&view).contains(&"edit"));
}

#[test]
fn a_line_saved_shows_in_the_focused_preview() {
    let world = with_seventies();
    let seventies = id(&world, 2);
    let mut view = PlaylistsView::new(home());
    draw(&mut view, &world, 100, 14);
    view.command(ViewCommand::ShowLine {
        playlist: seventies,
        index: 2,
    });
    draw(&mut view, &world, 100, 14);
    assert_eq!(view.selected().map(|info| info.id), Some(seventies));
    assert_eq!(view.context(), KeyContext::PlaylistPreview);
    assert_eq!(view.preview.selected(), Some(2));
}

#[test]
fn d_in_the_preview_deletes_the_line_it_shows() {
    let world = with_seventies();
    let road_trip = id(&world, 1);
    let seventies = id(&world, 2);
    let mut view = PlaylistsView::new(home());
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::FocusRight);
    act(&mut view, &world, Action::Down);
    let labels: Vec<&str> = view
        .help(&world.ctx())
        .into_iter()
        .map(|item| item.label)
        .collect();
    assert!(labels.contains(&"delete"), "{labels:?}");
    assert_eq!(
        act(&mut view, &world, Action::Delete),
        Handled::Intent(Intent::DeleteEntry {
            playlist: road_trip,
            index: 1,
            was: PreviewLine::Track(entry("Go Your Own Way", "Fleetwood Mac", 2)),
        })
    );
    act(&mut view, &world, Action::FocusLeft);
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::FocusRight);
    act(&mut view, &world, Action::Bottom);
    assert_eq!(
        act(&mut view, &world, Action::Delete),
        Handled::Intent(Intent::DeleteEntry {
            playlist: seventies,
            index: 3,
            was: PreviewLine::Filter {
                line: 5,
                text: "yeer>1970".to_owned(),
            },
        }),
        "a line that doesn't parse too"
    );
}

#[test]
fn a_playlist_with_changes_held_is_marked_and_written_when_the_cursor_leaves_it() {
    let mut world = with_seventies();
    world.playlists.playlists[1].0.unsaved = true;
    let road_trip = id(&world, 1);
    let mut view = PlaylistsView::new(home());
    act(&mut view, &world, Action::Down);
    let screen = draw(&mut view, &world, 100, 6);
    assert!(screen.contains("┌ Road Trip Classics ● ─"), "{screen}");
    act(&mut view, &world, Action::FocusRight);
    assert_eq!(
        act(&mut view, &world, Action::Down),
        Handled::Consumed,
        "moving in its preview keeps it"
    );
    act(&mut view, &world, Action::FocusLeft);
    assert_eq!(
        act(&mut view, &world, Action::Down),
        Handled::Intent(Intent::WriteHeld(road_trip))
    );
    assert_eq!(
        act(&mut view, &world, Action::Down),
        Handled::Consumed,
        "Seventies Rock has none"
    );
}

#[test]
fn u_in_the_preview_undoes_a_line_change_when_there_is_one() {
    let mut world = with_seventies();
    let road_trip = id(&world, 1);
    let mut view = PlaylistsView::new(home());
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::FocusRight);
    let labels = |view: &PlaylistsView, world: &World| -> Vec<&'static str> {
        view.help(&world.ctx())
            .into_iter()
            .map(|item| item.label)
            .collect()
    };
    assert!(!labels(&view, &world).contains(&"undo"));
    assert_eq!(
        act(&mut view, &world, Action::Undo),
        Handled::Consumed,
        "nothing to undo"
    );

    world.playlists.playlists[1].0.undoable = true;
    world.library_version += 1;
    draw(&mut view, &world, 100, 6);
    assert_eq!(
        labels(&view, &world),
        ["play from here", "delete", "undo", "playlists", "help"]
    );
    assert_eq!(
        act(&mut view, &world, Action::Undo),
        Handled::Intent(Intent::UndoLineChange(road_trip))
    );
}
