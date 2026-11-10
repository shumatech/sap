// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use sap_core::model::Locator;
use sap_core::queue::{QueueOp, SortKey};
use sap_core::status::PlayState;

use super::rows::{ALBUM_MIN_WIDTH, TABLE_MIN_WIDTH, YEAR_MIN_WIDTH};
use super::*;
use crate::intent::QueueSort;
use crate::keymap::LabelStyle;
use crate::snapshot;
use crate::testing::World;
use crate::widgets::Borders;

/// The §3.7 mockup: *On the Run* playing a minute in, *Tom Sawyer* to *YYZ* selected with the
/// cursor on *YYZ*, and *The Song Remains the Same* missing.
fn mockup() -> World {
    let mut world = World::queued();
    world.play(2, Duration::from_secs(65));
    let missing = world.queue.entries()[10].id;
    world.queue.set_available(missing, false);
    world.queue.set_cursor(4);
    world.queue.extend_selection(2);
    world
}

fn draw(view: &mut QueueView, world: &World, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| view.render(frame, frame.area(), &world.ctx()))
        .unwrap();
    snapshot::describe(terminal.backend().buffer())
}

fn act(view: &mut QueueView, world: &World, action: Action) -> Handled {
    view.handle(action, &world.ctx())
}

fn to(index: usize) -> Handled {
    Handled::Intent(Intent::QueueSelect(QueueSelect::To(index)))
}

#[test]
fn snapshot_queue_views() {
    let mut out = String::new();
    let mut case = |name: &str, world: &World, style: QueueStyle, width: u16, height: u16| {
        let mut view = QueueView::new();
        view.style = style;
        let _ = writeln!(
            out,
            "{name} ({width}x{height})\n{}",
            draw(&mut view, world, width, height)
        );
    };
    let one = QueueStyle::OneLine;
    let two = QueueStyle::TwoLine;
    for borders in [Borders::Full, Borders::Minimal] {
        let mut world = mockup();
        world.ui.borders = borders;
        case(&format!("{borders:?}: the mockup"), &world, one, 96, 16);
        case(&format!("{borders:?}: two lines"), &world, two, 96, 10);
        world.queue = sap_core::queue::PlayQueue::new();
        case(&format!("{borders:?}: empty"), &world, one, 60, 4);
    }
    let world = mockup();
    for width in [
        ALBUM_MIN_WIDTH,
        ALBUM_MIN_WIDTH - 1,
        YEAR_MIN_WIDTH,
        YEAR_MIN_WIDTH - 1,
        TABLE_MIN_WIDTH,
        TABLE_MIN_WIDTH - 1,
    ] {
        case("one line", &world, one, width, 9);
    }
    case("two lines, narrow", &world, two, 40, 9);
    insta::assert_snapshot!(out);
}

#[test]
fn the_title_counts_the_queue_and_what_is_left() {
    let mut world = mockup();
    assert_eq!(
        title(&world.queue, &world.status),
        "Queue · 12 tracks · 1h 01m · 56:00 left"
    );
    world.status.state = PlayState::Stopped;
    assert_eq!(
        title(&world.queue, &world.status),
        "Queue · 12 tracks · 1h 01m"
    );
    assert_eq!(status(&world.queue), Line::from("3 selected · 7/12"));
    world.queue.clear_selection();
    assert_eq!(status(&world.queue), Line::from("7/12"));
}

#[test]
fn keys_move_the_cursor_and_the_selection() {
    let mut world = World::queued();
    let mut view = QueueView::new();
    assert_eq!(
        act(&mut view, &world, Action::Up),
        to(11),
        "wraps to the end"
    );
    world.queue.set_cursor(11);
    assert_eq!(
        act(&mut view, &world, Action::Down),
        to(0),
        "wraps to the start"
    );
    assert_eq!(act(&mut view, &world, Action::Top), to(0));
    assert_eq!(act(&mut view, &world, Action::Bottom), to(11));
    world.queue.set_cursor(1);
    // A page is the rows the last draw showed: 4 of them in 7 rows, less the frame and header.
    let _ = draw(&mut view, &world, 96, 7);
    assert_eq!(act(&mut view, &world, Action::PageDown), to(5));
    assert_eq!(act(&mut view, &world, Action::PageUp), to(0));
    let select = |select| Handled::Intent(Intent::QueueSelect(select));
    assert_eq!(
        act(&mut view, &world, Action::ExtendUp),
        select(QueueSelect::Extend(-1))
    );
    assert_eq!(
        act(&mut view, &world, Action::ExtendDown),
        select(QueueSelect::Extend(1))
    );
    assert_eq!(
        act(&mut view, &world, Action::SelectAll),
        select(QueueSelect::All)
    );
    assert_eq!(
        act(&mut view, &world, Action::Back),
        Handled::Ignored,
        "nothing to clear"
    );
    world.queue.extend_selection(2);
    assert_eq!(
        act(&mut view, &world, Action::Back),
        select(QueueSelect::Clear)
    );
}

#[test]
fn reveal_goes_to_the_playing_entry() {
    let mut world = World::queued();
    let mut view = QueueView::new();
    assert_eq!(
        act(&mut view, &world, Action::Reveal),
        Handled::Consumed,
        "nothing playing"
    );
    world.play(8, Duration::ZERO);
    assert_eq!(act(&mut view, &world, Action::Reveal), to(8));
}

#[test]
fn v_toggles_the_row_style() {
    let world = World::queued();
    let mut view = QueueView::new();
    assert_eq!(act(&mut view, &world, Action::CycleView), Handled::Consumed);
    assert_eq!(view.style(), QueueStyle::TwoLine);
    assert_eq!(act(&mut view, &world, Action::CycleView), Handled::Consumed);
    assert_eq!(view.style(), QueueStyle::OneLine);
}

#[test]
fn an_empty_queue_leaves_keys_alone() {
    let world = World::new();
    let mut view = QueueView::new();
    for action in [Action::Up, Action::Down, Action::SelectAll, Action::Reveal] {
        assert_eq!(
            act(&mut view, &world, action),
            Handled::Ignored,
            "{action:?}"
        );
    }
}

#[test]
fn keys_edit_the_queue() {
    let mut world = World::queued();
    world.queue.set_cursor(3);
    let mut view = QueueView::new();
    let edit = |edit| Handled::Intent(Intent::QueueEdit(edit));
    let cases = [
        (Action::MoveUp, edit(QueueEdit::Move(Move::Up))),
        (Action::MoveDown, edit(QueueEdit::Move(Move::Down))),
        (Action::MoveToTop, edit(QueueEdit::Move(Move::Top))),
        (Action::MoveToBottom, edit(QueueEdit::Move(Move::Bottom))),
        (Action::PlayNext, edit(QueueEdit::Move(Move::AfterCurrent))),
        (Action::Delete, edit(QueueEdit::Remove)),
        (Action::ClearQueue, edit(QueueEdit::Clear)),
        (Action::Undo, edit(QueueEdit::Undo)),
        (
            Action::Activate,
            Handled::Intent(Intent::PlayEntry(world.queue.entries()[3].id)),
        ),
    ];
    for (action, handled) in cases {
        assert_eq!(act(&mut view, &world, action), handled, "{action:?}");
    }
    let empty = World::new();
    assert_eq!(
        act(&mut view, &empty, Action::Undo),
        edit(QueueEdit::Undo),
        "a cleared queue can be undone"
    );
    for action in [Action::Delete, Action::ClearQueue, Action::Activate] {
        assert_eq!(
            act(&mut view, &empty, action),
            Handled::Ignored,
            "{action:?}"
        );
    }
}

fn sort(key: SortKey, descending: bool) -> Handled {
    Handled::Intent(Intent::QueueEdit(QueueEdit::Sort(QueueSort::By {
        key,
        descending,
    })))
}

#[test]
fn snapshot_sort_menu() {
    let mut out = String::new();
    for borders in [Borders::Full, Borders::Minimal] {
        let mut world = mockup();
        world.ui.borders = borders;
        let mut view = QueueView::new();
        act(&mut view, &world, Action::Sort);
        let _ = writeln!(
            out,
            "{borders:?}: 3 selected\n{}",
            draw(&mut view, &world, 96, 16)
        );
    }
    let mut world = World::queued();
    world.ui.keys = LabelStyle::Ascii;
    let mut view = QueueView::new();
    act(&mut view, &world, Action::Sort);
    let _ = writeln!(
        out,
        "the whole queue, ASCII keys\n{}",
        draw(&mut view, &world, 40, 12)
    );
    insta::assert_snapshot!(out);
}

#[test]
fn the_sort_menu_sorts_and_closes() {
    let world = mockup();
    let mut view = QueueView::new();
    assert_eq!(act(&mut view, &world, Action::Sort), Handled::Consumed);
    assert_eq!(view.sort_menu(), Some("Sort 3 selected"));
    assert_eq!(view.context(), KeyContext::SortMenu);
    assert_eq!(
        act(&mut view, &world, Action::PlayPause),
        Handled::Ignored,
        "global keys still work"
    );
    assert_eq!(act(&mut view, &world, Action::Cancel), Handled::Consumed);
    assert_eq!(view.sort_menu(), None);
    assert_eq!(view.context(), KeyContext::Queue);
    let cases = [
        (Action::SortArtist, sort(SortKey::Artist, false)),
        (Action::SortAlbum, sort(SortKey::Album, false)),
        (Action::SortTitle, sort(SortKey::Title, false)),
        (Action::SortTrack, sort(SortKey::TrackNumber, false)),
        (Action::SortYear, sort(SortKey::Year, false)),
        (Action::SortGenre, sort(SortKey::Genre, false)),
        (Action::SortArtistDescending, sort(SortKey::Artist, true)),
        (Action::SortAlbumDescending, sort(SortKey::Album, true)),
        (Action::SortTitleDescending, sort(SortKey::Title, true)),
        (
            Action::SortTrackDescending,
            sort(SortKey::TrackNumber, true),
        ),
        (Action::SortYearDescending, sort(SortKey::Year, true)),
        (Action::SortGenreDescending, sort(SortKey::Genre, true)),
        (
            Action::Shuffle,
            Handled::Intent(Intent::QueueEdit(QueueEdit::Sort(QueueSort::Shuffle))),
        ),
    ];
    for (action, handled) in cases {
        act(&mut view, &world, Action::Sort);
        assert_eq!(act(&mut view, &world, action), handled, "{action:?}");
        assert_eq!(view.sort_menu(), None, "{action:?} closes it");
    }
    let world = World::queued();
    act(&mut view, &world, Action::Sort);
    assert_eq!(view.sort_menu(), Some("Sort queue"));
    assert_eq!(
        act(&mut view, &World::new(), Action::Cancel),
        Handled::Consumed
    );
    assert_eq!(
        act(&mut view, &World::new(), Action::Sort),
        Handled::Ignored,
        "nothing to sort"
    );
}

/// Types `text` into the view.
fn type_in(view: &mut QueueView, world: &World, text: &str) -> Handled {
    text.chars().fold(Handled::Consumed, |_, c| {
        view.key(KeyChord::char(c), &world.ctx())
    })
}

#[test]
fn quick_find_takes_the_queue_cursor_to_the_match() {
    let mut world = mockup();
    let mut view = QueueView::new();
    assert_eq!(
        act(&mut view, &world, Action::QuickFind),
        to(6),
        "the block selection goes"
    );
    world.queue.set_cursor(6);
    assert_eq!(view.context(), KeyContext::QuickFindInput);
    assert_eq!(type_in(&mut view, &world, "kash"), to(8));
    world.queue.set_cursor(8);
    assert_eq!(
        act(&mut view, &world, Action::ClearLine),
        to(0),
        "every entry again, from the top"
    );
    world.queue.set_cursor(0);
    assert_eq!(
        type_in(&mut view, &world, "zzz"),
        Handled::Consumed,
        "no match"
    );
    act(&mut view, &world, Action::ClearLine);
    // Fuzzy: Breathe (In the Air), On the Run, The Song Remains the Same, Sirius / Eye in the Sky.
    let Handled::Intent(Intent::QueueSelect(QueueSelect::To(best))) =
        type_in(&mut view, &world, "the")
    else {
        panic!("no match");
    };
    world.queue.set_cursor(best);
    assert_eq!(act(&mut view, &world, Action::Submit), Handled::Consumed);
    assert_eq!(view.context(), KeyContext::Queue, "the narrowing is kept");
    let matches = view.find().matches().unwrap().to_vec();
    assert_eq!(matches.len(), 4);
    assert_eq!(matches[0], best);
    assert_eq!(act(&mut view, &world, Action::Down), to(matches[1]));
    assert_eq!(act(&mut view, &world, Action::Bottom), to(matches[3]));
    assert_eq!(act(&mut view, &world, Action::Top), to(matches[0]));
    act(&mut view, &world, Action::Down);
    world.queue.set_cursor(matches[1]);
    for action in [
        Action::ExtendDown,
        Action::SelectAll,
        Action::MoveUp,
        Action::Delete,
        Action::ClearQueue,
        Action::Undo,
        Action::Sort,
    ] {
        assert_eq!(
            act(&mut view, &world, action),
            Handled::Ignored,
            "{action:?}"
        );
    }
    let found = world.queue.entries()[matches[1]].id;
    assert_eq!(
        act(&mut view, &world, Action::Activate),
        Handled::Intent(Intent::PlayEntry(found))
    );
    assert_eq!(
        act(&mut view, &world, Action::Reveal),
        to(2),
        "On the Run, playing, is a match"
    );
    world.queue.set_cursor(2);
    world.play(5, Duration::ZERO);
    assert_eq!(
        act(&mut view, &world, Action::Reveal),
        Handled::Consumed,
        "Red Barchetta isn't"
    );
    assert_eq!(act(&mut view, &world, Action::Back), to(2));
    assert!(!view.find().is_open());
}

#[test]
fn snapshot_quick_find_in_the_queue() {
    let mut world = mockup();
    let mut view = QueueView::new();
    act(&mut view, &world, Action::QuickFind);
    world.queue.set_cursor(6);
    type_in(&mut view, &world, "ti");
    world.queue.set_cursor(3);
    let mut out = format!("typing\n{}\n", draw(&mut view, &world, 96, 8));
    act(&mut view, &world, Action::Submit);
    world.ui.borders = Borders::Minimal;
    let _ = writeln!(out, "kept, minimal\n{}", draw(&mut view, &world, 96, 8));
    insta::assert_snapshot!(out);
}

#[test]
fn quick_find_finds_untitled_tracks_by_file_name() {
    let mut world = World::queued();
    let mut track = (*world.queue.entries()[2].track).clone();
    track.title = None;
    track.locator = Locator::File("/music/unsorted/mystery jam.ogg".into());
    world.queue.apply(QueueOp::Append(vec![Arc::new(track)]));
    let mut view = QueueView::new();
    act(&mut view, &world, Action::QuickFind);
    assert_eq!(type_in(&mut view, &world, "mystery"), to(12));
}

#[test]
fn quick_find_follows_the_queue_when_it_changes() {
    let mut world = World::queued();
    let mut view = QueueView::new();
    act(&mut view, &world, Action::QuickFind);
    type_in(&mut view, &world, "'yyz");
    world.queue.set_cursor(6);
    act(&mut view, &world, Action::Submit);
    assert_eq!(view.find().matches(), Some(&[6][..]));
    // Tracks added from elsewhere, in front.
    let more = crate::testing::queue_tracks()[..2]
        .iter()
        .cloned()
        .map(Arc::new)
        .collect();
    world.queue.apply(QueueOp::Prepend(more));
    world.queue.set_cursor(8);
    let _ = draw(&mut view, &world, 96, 8);
    assert_eq!(view.find().matches(), Some(&[8][..]), "matched again");
    assert_eq!(
        act(&mut view, &world, Action::Activate),
        Handled::Intent(Intent::PlayEntry(world.queue.entries()[8].id))
    );
    world.queue.apply(QueueOp::Clear);
    let _ = draw(&mut view, &world, 96, 8);
    assert!(!view.find().is_open(), "an empty queue closes it");
}
