// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::Position;
use sap_core::model::{Locator, PlaylistId};
use sap_core::queue::{QueueOp, SortKey};
use sap_core::status::PlayState;

use super::rows::{ALBUM_MIN_WIDTH, TABLE_MIN_WIDTH, YEAR_MIN_WIDTH};
use super::*;
use crate::intent::{QueueSort, SaveInto, SaveTo};
use crate::keymap::LabelStyle;
use crate::mouse::{Mouse, MouseKind};
use crate::snapshot;
use crate::testing::{World, row_cell};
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

/// The mockup's queue, and the §3.7 save dialog's playlists: two in the playlist directory and
/// one elsewhere called *Road Trip*, which a new playlist may share a name with.
fn with_playlists() -> World {
    let mut world = mockup();
    let playlist = |id: i64, name: &str, tracks: usize, elsewhere: bool| {
        let folder = if elsewhere {
            "/home/u/Downloads"
        } else {
            "/home/u/Music/Playlists"
        };
        sap_core::model::PlaylistInfo {
            id: PlaylistId(id),
            kind: sap_core::model::PlaylistKind::M3u,
            name: name.to_owned(),
            file: Some(format!("{folder}/{name}.m3u8").into()),
            elsewhere,
            filters: 0,
            tracks,
            missing: 0,
            duration: Duration::ZERO,
            modified: None,
            problem: None,
            unsaved: false,
            undoable: false,
        }
    };
    let mut lost = playlist(4, "Road Trip Lost", 0, false);
    lost.problem = Some("not found".to_owned());
    let mut filters = playlist(6, "Road Trip Rock", 0, false);
    filters.kind = sap_core::model::PlaylistKind::Filter;
    filters.file = Some("/home/u/Music/Playlists/Road Trip Rock.flt".into());
    filters.filters = 2;
    world.playlists.playlists = vec![
        (playlist(1, "Road Trip Classics", 38, false), Vec::new()),
        (playlist(2, "Road Trip 2019", 22, false), Vec::new()),
        (playlist(3, "Road Trip", 5, true), Vec::new()),
        (playlist(5, "Running", 61, false), Vec::new()),
        (lost, Vec::new()),
        (filters, Vec::new()),
    ];
    world
}

fn type_name(view: &mut QueueView, world: &World, text: &str) {
    for c in text.chars() {
        assert_eq!(view.key(KeyChord::char(c), &world.ctx()), Handled::Consumed);
    }
}

#[test]
fn snapshot_save_dialogs() {
    let world = with_playlists();
    let mut view = QueueView::new();
    act(&mut view, &world, Action::SaveQueue);
    let empty = draw(&mut view, &world, 80, 18);
    type_name(&mut view, &world, "Road Trip");
    let named = draw(&mut view, &world, 80, 18);
    act(&mut view, &world, Action::Down);
    act(&mut view, &world, Action::Submit);
    let update = draw(&mut view, &world, 80, 18);
    insta::assert_snapshot!(format!(
        "opened\n{empty}\nnamed\n{named}\nupdating\n{update}"
    ));
}

#[test]
fn w_saves_the_queue_as_a_new_playlist() {
    let world = with_playlists();
    let mut view = QueueView::new();
    act(&mut view, &world, Action::SaveQueue);
    assert_eq!(
        view.save_dialog().as_deref(),
        Some("Save queue as playlist")
    );
    assert_eq!(view.context(), KeyContext::SavePlaylist);
    type_name(&mut view, &world, " Summer ");
    assert_eq!(
        act(&mut view, &world, Action::Submit),
        Handled::Intent(Intent::SaveQueue(SaveTo::New("Summer".to_owned())))
    );
    assert_eq!(view.save_dialog(), None, "saving closes it");

    act(&mut view, &world, Action::SaveQueue);
    act(&mut view, &world, Action::Back);
    assert_eq!(view.save_dialog(), None, "Esc cancels");
}

#[test]
fn the_save_dialog_offers_no_filter_playlists() {
    let world = with_playlists();
    let mut view = QueueView::new();
    act(&mut view, &world, Action::SaveQueue);
    let opened = draw(&mut view, &world, 80, 30);
    assert!(opened.contains("Road Trip Classics"), "{opened}");
    assert!(!opened.contains("Road Trip Rock"), "{opened}");
}

#[test]
fn a_name_that_cannot_be_a_file_keeps_the_dialog_open() {
    let world = with_playlists();
    let mut view = QueueView::new();
    act(&mut view, &world, Action::SaveQueue);
    assert_eq!(act(&mut view, &world, Action::Submit), Handled::Consumed);
    assert!(view.save_dialog().is_some(), "no name yet");
    type_name(&mut view, &world, "AC/DC");
    assert_eq!(act(&mut view, &world, Action::Submit), Handled::Consumed);
    let refused = draw(&mut view, &world, 80, 14);
    assert!(
        refused.contains("\"AC/DC\" can't be a playlist name"),
        "{refused}"
    );
    act(&mut view, &world, Action::ClearLine);
    type_name(&mut view, &world, "Road Trip");
    assert_eq!(
        act(&mut view, &world, Action::Submit),
        Handled::Intent(Intent::SaveQueue(SaveTo::New("Road Trip".to_owned()))),
        "the Road Trip listed is elsewhere: the playlist directory has none"
    );
}

#[test]
fn a_new_name_already_in_the_playlist_directory_asks_before_saving_over_it() {
    let mut world = with_playlists();
    let old = PathBuf::from("/home/u/Music/Playlists/Old.m3u");
    world.playlists.unlisted = vec![("Old".to_owned(), old.clone())];
    let mut view = QueueView::new();
    act(&mut view, &world, Action::SaveQueue);
    type_name(&mut view, &world, "Running");
    assert_eq!(act(&mut view, &world, Action::Submit), Handled::Consumed);
    assert_eq!(
        view.save_dialog().as_deref(),
        Some("Update \"Running\"?"),
        "a listed playlist's name: it's that playlist"
    );
    assert_eq!(
        act(&mut view, &world, Action::Append),
        Handled::Intent(Intent::SaveQueue(SaveTo::Update {
            into: SaveInto::Playlist(PlaylistId(5)),
            append: true,
        }))
    );

    act(&mut view, &world, Action::SaveQueue);
    type_name(&mut view, &world, "Old");
    act(&mut view, &world, Action::Submit);
    assert_eq!(
        view.save_dialog().as_deref(),
        Some("Update \"Old.m3u\"?"),
        "a file that isn't listed"
    );
    let question = draw(&mut view, &world, 80, 14);
    assert_eq!(
        act(&mut view, &world, Action::Replace),
        Handled::Intent(Intent::SaveQueue(SaveTo::Update {
            into: SaveInto::File(old),
            append: false,
        }))
    );
    insta::assert_snapshot!(question);
}

#[test]
fn picking_a_playlist_asks_to_replace_or_append() {
    let world = with_playlists();
    let mut view = QueueView::new();
    act(&mut view, &world, Action::SaveQueue);
    type_name(&mut view, &world, "trip 20");
    act(&mut view, &world, Action::Down);
    assert_eq!(act(&mut view, &world, Action::Submit), Handled::Consumed);
    assert_eq!(
        view.save_dialog().as_deref(),
        Some("Update \"Road Trip 2019\"?")
    );
    assert_eq!(view.context(), KeyContext::UpdatePlaylist);
    act(&mut view, &world, Action::Cancel);
    assert_eq!(
        view.save_dialog().as_deref(),
        Some("Save queue as playlist"),
        "Esc goes back to the names"
    );
    act(&mut view, &world, Action::Submit);
    assert_eq!(
        act(&mut view, &world, Action::Replace),
        Handled::Intent(Intent::SaveQueue(SaveTo::Update {
            into: SaveInto::Playlist(PlaylistId(2)),
            append: false,
        }))
    );
    act(&mut view, &world, Action::SaveQueue);
    act(&mut view, &world, Action::Up);
    act(&mut view, &world, Action::Submit);
    assert_eq!(
        act(&mut view, &world, Action::Append),
        Handled::Intent(Intent::SaveQueue(SaveTo::Update {
            into: SaveInto::Playlist(PlaylistId(5)),
            append: true,
        })),
        "↑ wraps to the last; one that's not found isn't offered"
    );
}

#[test]
fn an_empty_queue_has_nothing_to_save() {
    let world = World::new();
    let mut view = QueueView::new();
    assert_eq!(act(&mut view, &world, Action::SaveQueue), Handled::Ignored);
    assert_eq!(view.save_dialog(), None);
}

#[test]
fn the_row_style_is_remembered() {
    let mut view = QueueView::new();
    view.style = QueueStyle::TwoLine;
    let mut memory = ViewMemory::default();
    view.remember(&mut memory);
    assert_eq!(memory.queue.style, Some(QueueStyle::TwoLine));
    let mut back = QueueView::new();
    back.recall(&memory);
    assert_eq!(back.style(), QueueStyle::TwoLine);
    // Nothing remembered leaves it as it starts.
    let mut fresh = QueueView::new();
    fresh.recall(&ViewMemory::default());
    assert_eq!(fresh.style(), QueueStyle::OneLine);
}

fn mouse(view: &mut QueueView, world: &World, kind: MouseKind, at: Position) -> Handled {
    view.mouse(Mouse::new(kind, at.x, at.y), &world.ctx())
}

#[test]
fn a_click_moves_the_queue_cursor_and_a_double_click_plays() {
    let mut world = mockup();
    let mut view = QueueView::new();
    draw(&mut view, &world, 80, 20);
    let seven = row_cell(&view.list, 7);
    assert_eq!(mouse(&mut view, &world, MouseKind::Press, seven), to(7));
    world.queue.set_cursor(7);
    let entry = world.queue.entries()[7].id;
    assert_eq!(
        mouse(&mut view, &world, MouseKind::DoubleClick, seven),
        Handled::Intent(Intent::PlayEntry(entry))
    );
    // Off the rows and off the list.
    assert_eq!(
        mouse(&mut view, &world, MouseKind::Press, Position::new(10, 18)),
        Handled::Consumed
    );
    assert_eq!(
        mouse(&mut view, &world, MouseKind::Press, Position::new(10, 0)),
        Handled::Ignored
    );
    assert_eq!(
        mouse(&mut view, &world, MouseKind::Drag, seven),
        Handled::Ignored
    );
}

#[test]
fn the_wheel_moves_the_queue_cursor_without_wrapping() {
    let mut world = mockup();
    let mut view = QueueView::new();
    draw(&mut view, &world, 80, 20);
    let at = row_cell(&view.list, 0);
    // From the cursor, on *YYZ*.
    assert_eq!(mouse(&mut view, &world, MouseKind::ScrollDown, at), to(7));
    assert_eq!(mouse(&mut view, &world, MouseKind::ScrollUp, at), to(5));
    world.queue.set_cursor(0);
    assert_eq!(
        mouse(&mut view, &world, MouseKind::ScrollUp, at),
        Handled::Consumed
    );
    world.queue.set_cursor(11);
    assert_eq!(
        mouse(&mut view, &world, MouseKind::ScrollDown, at),
        Handled::Consumed
    );
}

#[test]
fn narrowed_a_click_picks_a_match() {
    let mut world = mockup();
    let mut view = QueueView::new();
    act(&mut view, &world, Action::QuickFind);
    let Handled::Intent(Intent::QueueSelect(QueueSelect::To(best))) =
        type_in(&mut view, &world, "the")
    else {
        panic!("no match");
    };
    world.queue.set_cursor(best);
    draw(&mut view, &world, 80, 20);
    let matches = view.find().matches().unwrap().to_vec();
    // The list shows only the matches: its third row is the third match.
    let third = row_cell(&view.list, 2);
    assert_eq!(
        mouse(&mut view, &world, MouseKind::Press, third),
        to(matches[2])
    );
    assert_eq!(view.context(), KeyContext::Queue, "the query is kept");
    world.queue.set_cursor(matches[2]);
    assert_eq!(
        mouse(&mut view, &world, MouseKind::ScrollDown, third),
        to(matches[3])
    );
    world.queue.set_cursor(matches[3]);
    assert_eq!(
        mouse(&mut view, &world, MouseKind::ScrollDown, third),
        Handled::Consumed,
        "the last match"
    );
    let first = world.queue.entries()[matches[0]].id;
    let top = row_cell(&view.list, 0);
    assert_eq!(
        mouse(&mut view, &world, MouseKind::DoubleClick, top),
        Handled::Intent(Intent::PlayEntry(first))
    );
}

#[test]
fn the_sort_menu_and_dialogs_take_no_clicks() {
    let world = mockup();
    let mut view = QueueView::new();
    draw(&mut view, &world, 80, 20);
    let at = row_cell(&view.list, 7);
    act(&mut view, &world, Action::Sort);
    assert_eq!(
        mouse(&mut view, &world, MouseKind::Press, at),
        Handled::Consumed
    );
    assert!(view.menu.is_some());
}

#[test]
fn an_empty_queue_has_no_rows_to_click() {
    let world = World::new();
    let mut view = QueueView::new();
    draw(&mut view, &world, 80, 20);
    assert_eq!(
        mouse(&mut view, &world, MouseKind::Press, Position::new(10, 3)),
        Handled::Ignored
    );
}

#[test]
fn several_genres_and_artists_are_shown_with_slashes() {
    use sap_core::model::{AudioProperties, Codec, Track};

    let mut world = World::new();
    let mut track = Track::untagged(
        Locator::File("/music/EWF/I Am/03 Boogie Wonderland.flac".into()),
        AudioProperties::new(Codec::Flac),
    );
    track.title = Some("Boogie Wonderland".into());
    track.artist = Some("Earth, Wind & Fire; The Emotions".into());
    track.album = Some("I Am".into());
    track.year = Some(1979);
    track.genres = ["Disco", "Funk", "Soul", "R&B/Soul"]
        .map(Into::into)
        .to_vec();
    track.duration = Some(Duration::from_secs(288));
    world.queue.apply(QueueOp::Append(vec![Arc::new(track)]));
    let mut view = QueueView::new();
    view.style = QueueStyle::TwoLine;
    let text = draw(&mut view, &world, 120, 6);
    assert!(
        text.contains("Earth, Wind & Fire / The Emotions — I Am · 1979 · Disco / Funk +2 · FLAC"),
        "{text}"
    );
    view.style = QueueStyle::OneLine;
    let text = draw(&mut view, &world, 200, 6);
    assert!(
        text.contains("Earth, Wind & Fire / The Emotions "),
        "{text}"
    );
}

#[test]
fn a_queued_tracks_album_shows_its_edition_in_both_styles() {
    let mut world = World::new();
    let mut track = sap_core::model::Track::untagged(
        Locator::File("/music/Iron Maiden/Fear of the Dark/01.flac".into()),
        sap_core::model::AudioProperties::new(sap_core::model::Codec::Flac),
    );
    track.title = Some("Be Quick or Be Dead".into());
    track.artist = Some("Iron Maiden".into());
    track.album = Some("Fear of the Dark".into());
    track.edition = Some("2015 Remaster".into());
    world.queue.apply(QueueOp::Append(vec![Arc::new(track)]));
    for style in [QueueStyle::OneLine, QueueStyle::TwoLine] {
        let mut view = QueueView::new();
        view.style = style;
        world.ui.show_editions = false;
        let drawn = draw(&mut view, &world, 140, 8);
        assert!(drawn.contains("Fear of the Dark"), "{style:?}\n{drawn}");
        assert!(!drawn.contains("Remaster"), "{style:?}\n{drawn}");
        world.ui.show_editions = true;
        let drawn = draw(&mut view, &world, 140, 8);
        assert!(
            drawn.contains("Fear of the Dark (2015 Remaster)"),
            "{style:?}\n{drawn}"
        );
    }
}
