// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::fmt::Write as _;

use proptest::prelude::*;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::StatefulWidget;

use super::*;
use crate::mouse::{Mouse, MouseKind};
use crate::snapshot;

/// A row of `height` lines: the name, then dim detail lines.
struct Entry {
    name: String,
    height: u16,
}

impl ListRow for Entry {
    fn height(&self) -> u16 {
        self.height
    }

    fn render(&self, area: Rect, buf: &mut Buffer, context: &RowContext<'_>) {
        let text = context.theme.style(StyleKey::Text);
        let dim = context.theme.style(StyleKey::ListSecondary);
        buf.set_stringn(area.x, area.y, &self.name, usize::from(area.width), text);
        for line in 1..area.height {
            let detail = format!("detail {line}");
            buf.set_stringn(area.x, area.y + line, detail, usize::from(area.width), dim);
        }
    }

    fn search_text(&self) -> &str {
        &self.name
    }
}

fn entries(heights: &[u16]) -> Vec<Entry> {
    heights
        .iter()
        .enumerate()
        .map(|(index, &height)| Entry {
            name: format!("Entry {index}"),
            height,
        })
        .collect()
}

/// The rows placed, as (index, y, height).
fn placed(
    state: &mut ListState,
    heights: &[u16],
    pinned: bool,
    area: u16,
) -> Vec<(usize, u16, u16)> {
    layout(state, heights.len(), pinned, area, |index| heights[index])
        .into_iter()
        .map(|placed| (placed.index, placed.y, placed.height))
        .collect()
}

#[test]
fn moving_wraps_around_and_pages_stop_at_the_ends() {
    let mut state = ListState::default();
    state.up(5);
    assert_eq!(state.cursor(), 4, "up from the first wraps to the last");
    state.down(5);
    assert_eq!(state.cursor(), 0, "down from the last wraps to the first");
    state.down(0);
    state.up(0);
    assert_eq!(state.cursor(), 0, "an empty list doesn't move");

    let heights = [1; 20];
    placed(&mut state, &heights, false, 6);
    state.page_down(20);
    assert_eq!(state.cursor(), 6, "a page is the rows in view");
    state.page_down(20);
    state.page_down(20);
    state.page_down(20);
    assert_eq!(state.cursor(), 19, "and stops at the last");
    state.page_up();
    assert_eq!(state.cursor(), 13);
    state.home();
    assert_eq!(state.cursor(), 0);
    state.end(20);
    assert_eq!(state.cursor(), 19);
    state.select(50, 20);
    assert_eq!(state.cursor(), 19);
    state.select(3, 0);
    assert_eq!(state.cursor(), 0);
}

#[test]
fn scrolling_keeps_rows_of_mixed_heights_in_view() {
    let heights = [1, 3, 1, 2, 1, 1, 3, 1];
    let mut state = ListState::default();
    assert_eq!(
        placed(&mut state, &heights, false, 5),
        [(0, 0, 1), (1, 1, 3), (2, 4, 1)]
    );
    // Down to row 3 (2 lines): rows 1–3 take 6 lines, so the view scrolls to row 2.
    state.select(3, heights.len());
    assert_eq!(
        placed(&mut state, &heights, false, 5),
        [(2, 0, 1), (3, 1, 2), (4, 3, 1), (5, 4, 1)]
    );
    // Row 6 (3 lines) with rows 4 and 5 above it just fits.
    state.select(6, heights.len());
    assert_eq!(
        placed(&mut state, &heights, false, 5),
        [(4, 0, 1), (5, 1, 1), (6, 2, 3)]
    );
    // Back up: the view follows the cursor up.
    state.select(1, heights.len());
    assert_eq!(placed(&mut state, &heights, false, 5)[0], (1, 0, 3));
    // A row cut off at the bottom is still placed, to be drawn clipped.
    state.select(0, heights.len());
    let rows = placed(&mut state, &heights, false, 3);
    assert_eq!(rows, [(0, 0, 1), (1, 1, 3)]);
    assert_eq!(state.page, 1, "only whole rows count for paging");
}

#[test]
fn growing_the_area_scrolls_back_to_fill_it() {
    let heights = [1; 10];
    let mut state = ListState::default();
    state.end(10);
    placed(&mut state, &heights, false, 3);
    assert_eq!(state.offset(), 7);
    placed(&mut state, &heights, false, 8);
    assert_eq!(
        state.offset(),
        2,
        "no empty lines while rows are scrolled out"
    );
    placed(&mut state, &heights, false, 20);
    assert_eq!(state.offset(), 0);
}

#[test]
fn the_pinned_row_stays_at_the_top() {
    let heights = [3; 12];
    let mut state = ListState::default();
    state.end(12);
    let rows = placed(&mut state, &heights, true, 10);
    assert_eq!(rows, [(0, 0, 3), (10, 3, 3), (11, 6, 3)]);
    state.home();
    let rows = placed(&mut state, &heights, true, 10);
    assert_eq!(
        rows[0],
        (0, 0, 3),
        "Home reaches it without scrolling the rest"
    );
    assert_eq!(rows[1].0, 10);
    state.down(12);
    state.down(12);
    assert_eq!(placed(&mut state, &heights, true, 10)[1], (2, 3, 3));
    // Only the pinned row: nothing to scroll.
    let mut alone = ListState::default();
    assert_eq!(placed(&mut alone, &[2], true, 10), [(0, 0, 2)]);
    // No room below the pinned row.
    let mut cramped = ListState::default();
    cramped.end(12);
    assert_eq!(placed(&mut cramped, &heights, true, 2), [(0, 0, 2)]);
}

#[derive(Debug, Clone)]
enum Move {
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Resize(u16),
}

fn moves() -> impl Strategy<Value = Move> {
    prop_oneof![
        Just(Move::Up),
        Just(Move::Down),
        Just(Move::PageUp),
        Just(Move::PageDown),
        Just(Move::Home),
        Just(Move::End),
        (1_u16..16).prop_map(Move::Resize),
    ]
}

proptest! {
    #[test]
    fn the_cursor_row_is_always_in_view(
        heights in prop::collection::vec(1_u16..5, 1..40),
        pinned: bool,
        start in 1_u16..16,
        moves in prop::collection::vec(moves(), 0..40),
    ) {
        let len = heights.len();
        let mut state = ListState::default();
        let mut area = start;
        placed(&mut state, &heights, pinned, area);
        for step in moves {
            match step {
                Move::Up => state.up(len),
                Move::Down => state.down(len),
                Move::PageUp => state.page_up(),
                Move::PageDown => state.page_down(len),
                Move::Home => state.home(),
                Move::End => state.end(len),
                Move::Resize(height) => area = height,
            }
            let rows = placed(&mut state, &heights, pinned, area);
            let cursor = state.cursor();
            prop_assert!(cursor < len);
            let pin = if pinned && len > 1 { heights[0].min(area) } else { 0 };
            let room = area - pin;
            let row = rows.iter().find(|(index, ..)| *index == cursor);
            if cursor == 0 && pin > 0 {
                prop_assert_eq!(rows[0], (0, 0, pin));
            } else if heights[cursor] <= room {
                let &(_, y, h) = row.expect("the cursor row is placed");
                prop_assert!(y + h <= area, "cut off: {rows:?}, cursor {cursor}");
            } else if room > 0 {
                prop_assert_eq!(row.map(|r| r.1), Some(pin), "a too-tall row starts at the top");
            }
            // Rows are placed in order, without gaps.
            for pair in rows.windows(2).skip(usize::from(pin > 0)) {
                prop_assert_eq!(pair[0].1 + pair[0].2, pair[1].1);
                prop_assert_eq!(pair[0].0 + 1, pair[1].0);
            }
        }
    }
}

fn render(list: RichList<'_, Entry>, state: &mut ListState, width: u16, height: u16) -> String {
    let mut buffer = Buffer::empty(Rect::new(0, 0, width, height));
    list.render(buffer.area, &mut buffer, state);
    snapshot::describe(&buffer)
}

#[test]
fn lists() {
    let icons = Icons::default();
    let mut out = String::new();
    for name in ["default", "mono"] {
        let theme = Theme::builtin(name).unwrap();
        let three = entries(&[3; 8]);
        let mut state = ListState::default();
        state.select(2, three.len());
        let _ = writeln!(out, "{name}: focused, 3-line rows");
        out.push_str(&render(
            RichList::new(&three, &theme, &icons).focused(true),
            &mut state,
            16,
            7,
        ));
        let _ = writeln!(out, "{name}: unfocused");
        out.push_str(&render(
            RichList::new(&three, &theme, &icons),
            &mut state,
            16,
            7,
        ));
        let one = entries(&[1; 10]);
        let mut state = ListState::default();
        state.select(4, one.len());
        let _ = writeln!(out, "{name}: marked rows 3–5, cursor on 4");
        out.push_str(&render(
            RichList::new(&one, &theme, &icons)
                .focused(true)
                .marked(3..6),
            &mut state,
            16,
            6,
        ));
    }
    let theme = Theme::default();
    let three = entries(&[3; 8]);
    let mut state = ListState::default();
    state.end(three.len());
    let _ = writeln!(out, "pinned, scrolled to the end");
    out.push_str(&render(
        RichList::new(&three, &theme, &icons)
            .focused(true)
            .pinned(true),
        &mut state,
        16,
        8,
    ));
    let mut state = ListState::default();
    let _ = writeln!(out, "the last row cut off");
    out.push_str(&render(
        RichList::new(&three, &theme, &icons).focused(true),
        &mut state,
        16,
        5,
    ));
    let _ = writeln!(out, "narrow");
    out.push_str(&render(
        RichList::new(&three, &theme, &icons).focused(true),
        &mut state,
        4,
        3,
    ));
    let _ = writeln!(out, "empty");
    out.push_str(&render(
        RichList::new(&[], &theme, &icons),
        &mut ListState::default(),
        8,
        2,
    ));
    insta::assert_snapshot!(out);
}

/// A row whose first two columns are artwork.
struct Pictured;

impl ListRow for Pictured {
    fn height(&self) -> u16 {
        1
    }

    fn render(&self, area: Rect, buf: &mut Buffer, _: &RowContext<'_>) {
        let picture = Style::new().fg(Color::Red).bg(Color::Blue);
        buf.set_string(area.x, area.y, "▀▀", picture);
        buf.set_string(area.x + 2, area.y, " name", Style::new());
    }

    fn art_width(&self) -> u16 {
        2
    }
}

#[test]
fn the_selection_leaves_artwork_alone() {
    let theme = Theme::default();
    let icons = Icons::default();
    let rows = [Pictured];
    let area = Rect::new(0, 0, 10, 1);
    let mut buf = Buffer::empty(area);
    let mut state = ListState::default();
    RichList::new(&rows, &theme, &icons)
        .focused(true)
        .render(area, &mut buf, &mut state);
    let look = |x: u16| {
        let cell = &buf[(x, 0)];
        (cell.fg, cell.bg, cell.modifier)
    };
    for x in [1, 2] {
        assert_eq!(look(x), (Color::Red, Color::Blue, Modifier::empty()));
    }
    let selected = theme.style(StyleKey::ListSelected);
    assert!(look(4).2.contains(selected.add_modifier), "{:?}", look(4));
}

/// Terminals brighten bold text and darken dim text before reversing it, so on a reversed row
/// those words would show on another shade: no built-in reverses a dim line.
#[test]
fn a_selected_row_is_one_shade() {
    let icons = Icons::default();
    let rows = entries(&[3]);
    let area = Rect::new(0, 0, 12, 3);
    for name in crate::theme::builtin_names() {
        let theme = Theme::builtin(name).unwrap();
        let mut buf = Buffer::empty(area);
        RichList::new(&rows, &theme, &icons).focused(true).render(
            area,
            &mut buf,
            &mut ListState::default(),
        );
        for y in 0..3 {
            for x in 1..12 {
                let modifier = buf[(x, y)].modifier;
                assert!(
                    !modifier.contains(Modifier::REVERSED) || !modifier.contains(Modifier::DIM),
                    "{name}: ({x}, {y}) is {modifier:?}"
                );
            }
        }
    }
}

#[test]
fn the_mouse_finds_the_rows_where_they_were_drawn() {
    let theme = Theme::default();
    let icons = Icons::default();
    let rows = entries(&[3, 1, 2, 3, 3]);
    let area = Rect::new(4, 2, 20, 6);
    let mut buf = Buffer::empty(Rect::new(0, 0, 30, 10));
    let mut state = ListState::default();
    state.select(2, rows.len());
    RichList::new(&rows, &theme, &icons)
        .focused(true)
        .render(area, &mut buf, &mut state);
    // Rows 0 (3 lines), 1 (1), 2 (2): the cursor's row is in view.
    let at = |x, y| state.row_at(Position::new(x, y));
    assert_eq!(at(4, 2), Some(0), "the gutter");
    assert_eq!(at(23, 4), Some(0), "the right edge, the third line");
    assert_eq!(at(10, 5), Some(1));
    assert_eq!(at(10, 6), Some(2));
    assert_eq!(at(10, 7), Some(2));
    assert_eq!(at(10, 8), None, "below the area");
    assert_eq!(at(3, 2), None, "left of it");
    assert!(state.contains(Position::new(10, 7)));
    let press = |x, y| Mouse::new(MouseKind::Press, x, y);
    assert_eq!(state.mouse(press(10, 5), rows.len()), ListClick::Taken);
    assert_eq!(state.cursor(), 1);
    assert_eq!(
        state.mouse(Mouse::new(MouseKind::DoubleClick, 10, 2), rows.len()),
        ListClick::Activate
    );
    assert_eq!(state.cursor(), 0);
    assert_eq!(
        state.mouse(Mouse::new(MouseKind::ScrollUp, 10, 2), rows.len()),
        ListClick::Taken
    );
    assert_eq!(state.cursor(), 0, "the wheel doesn't wrap");
    assert_eq!(state.mouse(press(29, 9), rows.len()), ListClick::Missed);
    assert_eq!(
        state.mouse(Mouse::new(MouseKind::Drag, 10, 5), rows.len()),
        ListClick::Missed
    );
    state.hide();
    assert_eq!(state.mouse(press(10, 5), rows.len()), ListClick::Missed);
}

#[test]
fn the_wheel_stops_at_the_ends() {
    let mut state = ListState::default();
    assert!(!state.wheel(true, 0));
    assert!(!state.wheel(false, 3));
    assert!(state.wheel(true, 3));
    assert!(state.wheel(true, 3));
    assert!(!state.wheel(true, 3));
    assert_eq!(state.cursor(), 2);
    assert!(state.wheel(false, 3));
    assert_eq!(state.cursor(), 1);
}

#[test]
fn a_row_cut_off_at_the_bottom_keeps_what_was_under_it() {
    use ratatui::style::{Color, Style};
    // Its rows set no background of their own.
    let theme = Theme::builtin("default").unwrap();
    let icons = Icons::default();
    let rows = entries(&[2, 2, 3]);
    let mut state = ListState::default();
    // Room for the first two rows and one line of the third.
    let area = Rect::new(0, 0, 20, 5);
    let mut buffer = Buffer::empty(area);
    let under = Style::new().bg(Color::Rgb(1, 2, 3));
    buffer.set_style(area, under);
    RichList::new(&rows, &theme, &icons).render(area, &mut buffer, &mut state);
    let last = buffer.content()[usize::from(4 * area.width)..].to_vec();
    assert!(
        last.iter().any(|cell| cell.symbol() == "E"),
        "the third row's first line shows"
    );
    assert!(
        last.iter().all(|cell| cell.bg == Color::Rgb(1, 2, 3)),
        "{last:?}"
    );
}
