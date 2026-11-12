// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::fmt::Write as _;
use std::time::Duration;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use sap_core::model::SourceId;

use super::*;
use crate::keymap::KeyChord;
use crate::mouse::{Mouse, MouseKind};
use crate::snapshot;
use crate::testing::{World, row_cell};

const DAY: Duration = Duration::from_hours(24);

fn places() -> Places {
    Places {
        home: PathBuf::from("/home/u"),
        music: Some(PathBuf::from("/home/u/Music")),
    }
}

/// A source called `name` at `location`, scanned `days` ago, with `tracks`.
fn source(id: i64, name: &str, location: &str, days: u32, tracks: u64, world: &World) -> SourceRow {
    SourceRow {
        id: SourceId(id),
        kind: "folder".to_owned(),
        name: name.to_owned(),
        location: location.to_owned(),
        artist_count: tracks / 30,
        album_count: tracks / 12,
        track_count: tracks,
        hidden_count: 0,
        size: tracks * 28_000_000,
        last_scan: Some(world.wall - DAY * days),
        status: SourceStatus::Ok,
    }
}

/// The §3.9 mockup's four sources, the second being scanned.
fn mockup() -> World {
    let mut world = World::new();
    let mut nas = source(
        2,
        "NAS Classical",
        "/mnt/nas/music/Classical/Labels/Deutsche Grammophon Complete Edition",
        9,
        0,
        &world,
    );
    nas.status = SourceStatus::Scanning;
    let mut phone = source(3, "Phone copies", "/home/u/Phone/Music", 0, 1_204, &world);
    phone.hidden_count = 1_150;
    phone.last_scan = Some(world.wall - Duration::from_hours(3));
    let mut bandcamp = source(
        4,
        "/home/u/Downloads/Bandcamp",
        "/home/u/Downloads/Bandcamp",
        30,
        412,
        &world,
    );
    bandcamp.status = SourceStatus::Missing;
    world.library.sources = vec![
        source(1, "/home/u/Music", "/home/u/Music", 2, 6_321, &world),
        nas,
        phone,
        bandcamp,
    ];
    world.scans = vec![Scan {
        source: SourceId(2),
        name: "NAS Classical".to_owned(),
        read: 1_840,
        total: 4_800,
    }];
    world
}

fn draw(view: &mut SourcesView, world: &World, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| view.render(frame, frame.area(), &world.ctx()))
        .unwrap();
    snapshot::describe(terminal.backend().buffer())
}

fn act(view: &mut SourcesView, world: &World, action: Action) -> Handled {
    view.handle(action, &world.ctx())
}

#[test]
fn snapshot_sources() {
    let world = mockup();
    let mut view = SourcesView::new(places());
    let sources = draw(&mut view, &world, 96, 12);
    let mut empty = World::new();
    empty.library.sources.clear();
    let mut first_run = SourcesView::new(places());
    let first = draw(&mut first_run, &empty, 96, 7);
    insta::assert_snapshot!(format!("sources\n{sources}\nfirst run\n{first}"));
}

#[test]
fn first_run_offers_the_music_folder_only_if_there_is_one() {
    let world = World::new();
    let mut view = SourcesView::new(Places {
        music: None,
        ..places()
    });
    view.refresh(&world.ctx());
    assert_eq!(view.entries(), [Entry::Add]);
    let mut view = SourcesView::new(places());
    view.refresh(&world.ctx());
    assert_eq!(
        view.entries(),
        [Entry::Add, Entry::AddMusic(PathBuf::from("/home/u/Music"))]
    );
    // The music folder is offered only while there are no sources.
    let world = mockup();
    let mut view = SourcesView::new(places());
    view.refresh(&world.ctx());
    assert_eq!(view.entries().last(), Some(&Entry::Add));
}

#[test]
fn enter_browses_a_source_or_adds_one() {
    let world = mockup();
    let mut view = SourcesView::new(places());
    assert_eq!(
        act(&mut view, &world, Action::Activate),
        Handled::Intent(Intent::Browse("source=\"/home/u/Music\"".to_owned()))
    );
    act(&mut view, &world, Action::Bottom);
    let add = Handled::Intent(Intent::OpenPicker(PickerRequest {
        purpose: PickerPurpose::AddSource,
        start: None,
    }));
    assert_eq!(
        act(&mut view, &world, Action::Activate),
        add,
        "+ Add source…"
    );
    act(&mut view, &world, Action::Top);
    assert_eq!(act(&mut view, &world, Action::AddSource), add, "a anywhere");

    let first_run = World::new();
    let mut view = SourcesView::new(places());
    act(&mut view, &first_run, Action::Down);
    assert_eq!(
        act(&mut view, &first_run, Action::Activate),
        Handled::Intent(Intent::Picked {
            purpose: PickerPurpose::AddSource,
            path: PathBuf::from("/home/u/Music"),
        }),
        "+ Add ~/Music adds it at once"
    );
}

#[test]
fn rescan_keys_take_the_highlighted_source() {
    let world = mockup();
    let mut view = SourcesView::new(places());
    act(&mut view, &world, Action::Down);
    let rescan = |source, full| {
        Handled::Intent(Intent::Rescan {
            source: Some(SourceId(source)),
            full,
        })
    };
    assert_eq!(act(&mut view, &world, Action::Rescan), rescan(2, false));
    assert_eq!(act(&mut view, &world, Action::FullRescan), rescan(2, true));
    assert_eq!(
        act(&mut view, &world, Action::RescanAll),
        Handled::Intent(Intent::Rescan {
            source: None,
            full: false
        })
    );
    assert_eq!(
        act(&mut view, &world, Action::CancelScan),
        Handled::Intent(Intent::CancelScan)
    );
    act(&mut view, &world, Action::Bottom);
    assert_eq!(
        act(&mut view, &world, Action::Rescan),
        Handled::Consumed,
        "+ Add source… has nothing to rescan"
    );
}

#[test]
fn the_cursor_stays_on_its_source_when_the_list_changes() {
    let mut world = mockup();
    let mut view = SourcesView::new(places());
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::Down);
    assert_eq!(view.selected_source(), Some(SourceId(3)));
    world.library.sources.swap(0, 2);
    world.library_version += 1;
    view.refresh(&world.ctx());
    assert_eq!(view.selected_source(), Some(SourceId(3)));
    assert_eq!(view.list.cursor(), 0);
}

#[test]
fn the_cursor_goes_to_a_source_just_added() {
    let mut world = mockup();
    let mut view = SourcesView::new(places());
    act(&mut view, &world, Action::Down);
    let added = source(5, "/home/u/Live", "/home/u/Live", 0, 31, &world);
    // Told before the library's change is seen: the cursor goes there once it's listed.
    view.command(ViewCommand::SourceAdded(added.id));
    view.refresh(&world.ctx());
    assert_eq!(view.selected_source(), Some(SourceId(2)), "not listed yet");
    world.library.sources.push(added);
    world.library_version += 1;
    view.refresh(&world.ctx());
    assert_eq!(view.selected_source(), Some(SourceId(5)));
    assert_eq!(view.list.cursor(), 4);
    // Told after: it's read again.
    act(&mut view, &world, Action::Up);
    let merged = source(6, "/home/u", "/home/u", 0, 31, &world);
    world.library.sources.insert(0, merged);
    world.library_version += 1;
    view.refresh(&world.ctx());
    assert_eq!(
        view.selected_source(),
        Some(SourceId(4)),
        "stays on its source"
    );
    view.command(ViewCommand::SourceAdded(SourceId(6)));
    view.refresh(&world.ctx());
    assert_eq!(view.selected_source(), Some(SourceId(6)));
    // Then the cursor's free again.
    act(&mut view, &world, Action::Down);
    world.library_version += 1;
    view.refresh(&world.ctx());
    assert_eq!(view.selected_source(), Some(SourceId(1)));
}

#[test]
fn the_tab_bar_says_how_many_tracks_from_how_many_sources() {
    let world = mockup();
    let mut view = SourcesView::new(places());
    view.refresh(&world.ctx());
    assert_eq!(
        view.status(&world.ctx()).as_deref(),
        Some("6,787 tracks from 4 sources"),
        "hidden copies aren't counted twice"
    );
    let mut empty = SourcesView::new(places());
    empty.refresh(&World::new().ctx());
    assert_eq!(empty.status(&World::new().ctx()), None);
}

#[test]
fn d_asks_before_removing_and_only_y_removes() {
    let world = mockup();
    let mut view = SourcesView::new(places());
    act(&mut view, &world, Action::Bottom);
    act(&mut view, &world, Action::Delete);
    assert_eq!(view.dialog(), None, "+ Add source… isn't a source");
    act(&mut view, &world, Action::Up);
    act(&mut view, &world, Action::Delete);
    assert_eq!(view.dialog(), Some("Remove source?"));
    assert_eq!(view.context(), KeyContext::Confirm);
    assert_eq!(act(&mut view, &world, Action::Activate), Handled::Consumed);
    assert_eq!(view.dialog(), Some("Remove source?"), "⏎ does nothing");
    act(&mut view, &world, Action::Cancel);
    assert_eq!(view.dialog(), None);
    act(&mut view, &world, Action::Delete);
    assert_eq!(
        act(&mut view, &world, Action::Confirm),
        Handled::Intent(Intent::RemoveSource(SourceId(4)))
    );
    assert_eq!(view.dialog(), None);
}

#[test]
fn n_renames_the_source() {
    let world = mockup();
    let mut view = SourcesView::new(places());
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::Rename);
    assert_eq!(view.context(), KeyContext::Prompt);
    act(&mut view, &world, Action::ClearLine);
    for c in "Classical".chars() {
        view.key(KeyChord::char(c), &world.ctx());
    }
    assert_eq!(
        act(&mut view, &world, Action::Submit),
        Handled::Intent(Intent::RenameSource(SourceId(2), "Classical".to_owned()))
    );
    act(&mut view, &world, Action::Rename);
    act(&mut view, &world, Action::Back);
    assert_eq!(view.dialog(), None, "Esc cancels");
}

#[test]
fn priority_moves_the_source_and_the_cursor_with_it() {
    let world = mockup();
    let mut view = SourcesView::new(places());
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::Down);
    assert_eq!(
        act(&mut view, &world, Action::MoveUp),
        Handled::Intent(Intent::ReorderSources([1, 3, 2, 4].map(SourceId).to_vec()))
    );
    assert_eq!(view.selected_source(), Some(SourceId(3)));
    assert_eq!(view.list.cursor(), 1);
    act(&mut view, &world, Action::MoveUp);
    assert_eq!(
        act(&mut view, &world, Action::MoveUp),
        Handled::Consumed,
        "already first"
    );
    act(&mut view, &world, Action::Bottom);
    act(&mut view, &world, Action::Up);
    assert_eq!(
        act(&mut view, &world, Action::MoveDown),
        Handled::Consumed,
        "already last"
    );
}

fn refused(merge: Option<usize>) -> ViewCommand {
    ViewCommand::AddRefused {
        path: PathBuf::from("/home/u/Music"),
        reason: "it's already a source".to_owned(),
        merge,
    }
}

#[test]
fn a_folder_holding_sources_asks_to_merge_them() {
    let world = mockup();
    let mut view = SourcesView::new(places());
    view.command(refused(Some(2)));
    assert_eq!(view.dialog(), Some("Merge sources?"));
    assert_eq!(
        act(&mut view, &world, Action::Confirm),
        Handled::Intent(Intent::AddSource {
            path: PathBuf::from("/home/u/Music"),
            merge: true,
        })
    );
}

#[test]
fn other_refusals_show_until_the_next_key() {
    let world = mockup();
    let mut view = SourcesView::new(places());
    view.command(refused(None));
    assert_eq!(
        view.notice(),
        Some("Can't add ~/Music: it's already a source")
    );
    assert!(draw(&mut view, &world, 96, 12).contains("Can't add ~/Music"));
    act(&mut view, &world, Action::Down);
    assert_eq!(view.notice(), None);
}

#[test]
fn snapshot_the_dialogs() {
    let world = mockup();
    let mut out = String::new();
    let mut view = SourcesView::new(places());
    act(&mut view, &world, Action::Bottom);
    act(&mut view, &world, Action::Up);
    act(&mut view, &world, Action::Delete);
    let _ = write!(out, "remove\n{}\n", draw(&mut view, &world, 96, 12));
    act(&mut view, &world, Action::Cancel);
    act(&mut view, &world, Action::Top);
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::Rename);
    let _ = write!(out, "rename\n{}\n", draw(&mut view, &world, 96, 12));
    act(&mut view, &world, Action::Back);
    view.command(refused(Some(2)));
    let _ = write!(out, "merge\n{}\n", draw(&mut view, &world, 96, 12));
    act(&mut view, &world, Action::Cancel);
    view.command(refused(None));
    let _ = write!(out, "refused\n{}", draw(&mut view, &world, 96, 12));
    insta::assert_snapshot!(out);
}

#[test]
fn the_source_selected_is_remembered_and_found_again() {
    let world = mockup();
    let mut view = SourcesView::new(places());
    view.refresh(&world.ctx());
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::Down);
    let mut memory = ViewMemory::default();
    view.remember(&mut memory);
    assert_eq!(memory.sources.source, Some(SourceId(3)));

    let mut back = SourcesView::new(places());
    back.recall(&memory);
    let mut again = ViewMemory::default();
    back.remember(&mut again);
    assert_eq!(again, memory, "not read yet: what it was recalled to");
    back.refresh(&world.ctx());
    assert_eq!(back.selected_source(), Some(SourceId(3)));

    // One that's gone: the first, and it's forgotten.
    memory.sources.source = Some(SourceId(99));
    let mut gone = SourcesView::new(places());
    gone.recall(&memory);
    gone.refresh(&world.ctx());
    assert_eq!(gone.list.cursor(), 0);
    assert_eq!(gone.recalled, None);
}

#[test]
fn a_click_selects_a_source_and_a_double_click_browses_it() {
    let world = mockup();
    let mut view = SourcesView::new(places());
    draw(&mut view, &world, 100, 24);
    let ctx = world.ctx();
    let last = view.entries().len() - 1;
    let add = row_cell(&view.list, last);
    let click = |kind| Mouse::new(kind, add.x, add.y);
    assert_eq!(view.mouse(click(MouseKind::Press), &ctx), Handled::Consumed);
    assert_eq!(view.list.cursor(), last);
    assert_eq!(
        view.mouse(click(MouseKind::DoubleClick), &ctx),
        Handled::Intent(Intent::OpenPicker(PickerRequest {
            purpose: PickerPurpose::AddSource,
            start: None,
        })),
        "+ Add source…"
    );
    assert_eq!(
        view.mouse(click(MouseKind::ScrollDown), &ctx),
        Handled::Consumed
    );
    assert_eq!(view.list.cursor(), last, "no wrapping");
    view.mouse(click(MouseKind::ScrollUp), &ctx);
    assert_eq!(view.list.cursor(), last - 1);
    // Off the list, and under a dialog.
    let off = Mouse::new(MouseKind::Press, 50, 0);
    assert_eq!(view.mouse(off, &ctx), Handled::Ignored);
    act(&mut view, &world, Action::Top);
    act(&mut view, &world, Action::Delete);
    assert!(view.dialog().is_some());
    assert_eq!(view.mouse(click(MouseKind::Press), &ctx), Handled::Consumed);
    assert_eq!(view.list.cursor(), 0);
}
