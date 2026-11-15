// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The list behind every pane (DESIGN.md §3.1, §3.6): rows of any height, drawn only where
//! they're in view, with a gutter that marks the selection.
//!
//! - `↑`/`↓` wrap around; `PgUp`/`PgDn` move by the rows in view; `Home`/`End` jump.
//! - A pinned first row (*All artists*, *All albums*) stays at the top while the rest scrolls.
//! - The selected row has a `▌` gutter mark and `list.selected` in the focused pane, `▸` and
//!   `list.selected.blur` otherwise, so color is never the only cue. Marked rows (the queue's
//!   block selection) get the `▌` mark and `list.marked`.

use std::ops::Range;

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::widgets::StatefulWidget;

use sap_core::model::ArtKey;

use crate::graphics::ArtPainter;
use crate::mouse::{Mouse, MouseKind};
use crate::theme::{Icons, StyleKey, Theme};

#[cfg(test)]
mod tests;

/// What a row needs to draw itself.
#[derive(Debug, Clone, Copy)]
pub struct RowContext<'a> {
    /// The theme.
    pub theme: &'a Theme,
    /// The icons.
    pub icons: &'a Icons,
    /// Quick-find's matched character positions in [`ListRow::search_text`], to highlight.
    pub highlights: &'a [u32],
    /// Artwork, while drawing a frame that has it.
    pub art: Option<&'a ArtPainter<'a>>,
    /// The part of the row that shows when it's cut off at the bottom of the list: it's drawn
    /// whole into a buffer of its own and copied there, so artwork draws with
    /// [`ArtPainter::draw_cut_off`].
    pub cut_off: Option<Rect>,
}

impl RowContext<'_> {
    /// Draws `art` into `area`, if the frame has artwork.
    pub fn draw_art(&self, area: Rect, buf: &mut Buffer, art: &ArtKey) {
        if let Some(painter) = self.art {
            match self.cut_off {
                Some(clip) => painter.draw_cut_off(area, buf, art, clip),
                None => painter.draw(area, buf, art),
            }
        }
    }
}

/// One entry in a [`RichList`].
pub trait ListRow {
    /// How many lines the entry takes (at least 1).
    fn height(&self) -> u16;

    /// Draws the entry into `area`, which is [`ListRow::height`] lines tall and starts after the
    /// gutter. The list adds the selection style afterwards.
    fn render(&self, area: Rect, buf: &mut Buffer, context: &RowContext<'_>);

    /// Lines at the top of the entry that aren't part of it when it's selected or marked: a
    /// group's heading drawn above its first entry, which the cursor can't land on.
    fn heading(&self) -> u16 {
        0
    }

    /// Columns at the start of the entry that keep their own style when it's selected or
    /// marked: its artwork, whose colors are the picture.
    fn art_width(&self) -> u16 {
        0
    }

    /// The text quick-find matches, usually the first line's.
    #[expect(
        clippy::unnecessary_literal_bound,
        reason = "rows return text they own; the default has none"
    )]
    fn search_text(&self) -> &str {
        ""
    }
}

/// Where a list is: the cursor, the first row scrolled into view, how many rows the last draw
/// had room for, and where it put them, for the mouse.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListState {
    cursor: usize,
    offset: usize,
    page: usize,
    /// The area the last draw filled, and its rows; nothing once it's no longer shown.
    drawn: Option<(Rect, Vec<Placed>)>,
}

impl ListState {
    /// The cursor's row.
    #[must_use]
    pub const fn cursor(&self) -> usize {
        self.cursor
    }

    /// The first scrolled row in view.
    #[must_use]
    pub const fn offset(&self) -> usize {
        self.offset
    }

    /// Puts the cursor on `index` (kept inside a list of `len`).
    pub fn select(&mut self, index: usize, len: usize) {
        self.cursor = index.min(len.saturating_sub(1));
    }

    /// Up one row, from the first to the last.
    pub const fn up(&mut self, len: usize) {
        if len > 0 {
            self.cursor = if self.cursor == 0 {
                len - 1
            } else {
                self.cursor - 1
            };
        }
    }

    /// Down one row, from the last to the first.
    pub const fn down(&mut self, len: usize) {
        if len > 0 {
            self.cursor = if self.cursor + 1 >= len {
                0
            } else {
                self.cursor + 1
            };
        }
    }

    /// Up by the rows the last draw showed, stopping at the first.
    pub const fn page_up(&mut self) {
        self.cursor = self.cursor.saturating_sub(self.page_size());
    }

    /// Down by the rows the last draw showed, stopping at the last.
    pub fn page_down(&mut self, len: usize) {
        self.cursor = (self.cursor + self.page_size()).min(len.saturating_sub(1));
    }

    /// The first row (the pinned one, if any).
    pub const fn home(&mut self) {
        self.cursor = 0;
    }

    /// The last row.
    pub const fn end(&mut self, len: usize) {
        self.cursor = len.saturating_sub(1);
    }

    const fn page_size(&self) -> usize {
        if self.page == 0 { 1 } else { self.page }
    }

    /// One row up or down for the mouse's wheel, stopping at the ends rather than wrapping:
    /// whether it moved.
    pub const fn wheel(&mut self, down: bool, len: usize) -> bool {
        if down && self.cursor + 1 < len {
            self.cursor += 1;
            true
        } else if !down && self.cursor > 0 && len > 0 {
            self.cursor -= 1;
            true
        } else {
            false
        }
    }

    /// Whether the last draw put the list at `at`, rows or not.
    #[must_use]
    pub fn contains(&self, at: Position) -> bool {
        self.drawn
            .as_ref()
            .is_some_and(|(area, _)| area.contains(at))
    }

    /// The row the last draw put at `at`, its gutter included.
    #[must_use]
    pub fn row_at(&self, at: Position) -> Option<usize> {
        let (area, rows) = self.drawn.as_ref()?;
        if !area.contains(at) {
            return None;
        }
        let line = at.y - area.y;
        rows.iter()
            .find(|row| (row.y..row.y.saturating_add(row.height)).contains(&line))
            .map(|row| row.index)
    }

    /// The mouse on a plain list of `len` rows: a click puts the cursor on the row there, a
    /// double click too and then asks for `⏎`, and the wheel moves the cursor.
    pub fn mouse(&mut self, mouse: Mouse, len: usize) -> ListClick {
        if !self.contains(mouse.at) {
            return ListClick::Missed;
        }
        match mouse.kind {
            MouseKind::ScrollUp | MouseKind::ScrollDown => {
                self.wheel(mouse.kind == MouseKind::ScrollDown, len);
                ListClick::Taken
            }
            MouseKind::Press | MouseKind::DoubleClick => match self.row_at(mouse.at) {
                Some(row) => {
                    self.select(row, len);
                    if mouse.kind == MouseKind::DoubleClick {
                        ListClick::Activate
                    } else {
                        ListClick::Taken
                    }
                }
                None => ListClick::Taken,
            },
            MouseKind::Drag | MouseKind::Release => ListClick::Missed,
        }
    }

    /// The list isn't shown any more: the mouse no longer finds it where it was.
    pub fn hide(&mut self) {
        self.drawn = None;
    }
}

/// What [`ListState::mouse`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListClick {
    /// Nothing: it wasn't over the list, or isn't something a list takes.
    Missed,
    /// It moved the cursor, or had nothing to move it to.
    Taken,
    /// A double click on a row, now under the cursor: `⏎`.
    Activate,
}

/// A row placed in the list's area: its index, its top line and its full height (it may run
/// past the bottom, and is then clipped).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Placed {
    pub(crate) index: usize,
    pub(crate) y: u16,
    pub(crate) height: u16,
}

/// Scrolls `state` so the cursor row is wholly in view (unless it's taller than the area), and
/// places the rows in view. Row 0 stays at the top when `pinned`.
pub(crate) fn layout(
    state: &mut ListState,
    len: usize,
    pinned: bool,
    area_height: u16,
    height: impl Fn(usize) -> u16,
) -> Vec<Placed> {
    let height = |index| height(index).max(1);
    if len == 0 || area_height == 0 {
        state.cursor = 0;
        state.offset = 0;
        state.page = 0;
        return Vec::new();
    }
    state.cursor = state.cursor.min(len - 1);
    let mut placed = Vec::new();
    let mut top = 0;
    let first = usize::from(pinned && len > 1);
    if first == 1 {
        let pin = height(0).min(area_height);
        placed.push(Placed {
            index: 0,
            y: 0,
            height: pin,
        });
        top = pin;
    }
    let room = area_height - top;
    // Pinned row 0 doesn't scroll; the rest do, from `first`.
    let mut offset = state.offset.clamp(first, len - 1);
    if room > 0 {
        if state.cursor >= first {
            if state.cursor < offset {
                offset = state.cursor;
            }
            let span = |from: usize, to: usize| -> u32 {
                (from..=to).map(|index| u32::from(height(index))).sum()
            };
            while offset < state.cursor && span(offset, state.cursor) > u32::from(room) {
                offset += 1;
            }
        }
        // Don't leave room at the bottom while rows above are scrolled out of view.
        let room = u32::from(room);
        let mut below = 0;
        for index in offset..len {
            below += u32::from(height(index));
            if below >= room {
                break;
            }
        }
        while offset > first && below + u32::from(height(offset - 1)) <= room {
            offset -= 1;
            below += u32::from(height(offset));
        }
    }
    state.offset = offset;
    let mut y = top;
    let mut whole = 0;
    let mut index = offset;
    while y < area_height && index < len && room > 0 {
        let h = height(index);
        placed.push(Placed {
            index,
            y,
            height: h,
        });
        if y + h <= area_height {
            whole += 1;
        }
        y = y.saturating_add(h);
        index += 1;
    }
    state.page = whole.max(1);
    placed
}

/// The list widget: draws `rows` with a [`ListState`].
pub struct RichList<'a, T> {
    rows: &'a [T],
    theme: &'a Theme,
    icons: &'a Icons,
    focused: bool,
    pinned: bool,
    marked: Range<usize>,
    view: Option<&'a [usize]>,
    highlights: Option<&'a dyn Fn(usize) -> Vec<u32>>,
    art: Option<&'a ArtPainter<'a>>,
}

impl<'a, T: ListRow> RichList<'a, T> {
    /// A list of `rows`.
    #[must_use]
    pub const fn new(rows: &'a [T], theme: &'a Theme, icons: &'a Icons) -> Self {
        Self {
            rows,
            theme,
            icons,
            focused: false,
            pinned: false,
            marked: 0..0,
            view: None,
            highlights: None,
            art: None,
        }
    }

    /// In the focused pane.
    #[must_use]
    pub const fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// With row 0 pinned at the top.
    #[must_use]
    pub const fn pinned(mut self, pinned: bool) -> Self {
        self.pinned = pinned;
        self
    }

    /// With `rows` marked (a block selection).
    #[must_use]
    pub const fn marked(mut self, rows: Range<usize>) -> Self {
        self.marked = rows;
        self
    }

    /// Showing only these rows, in this order (quick-find's matches). The [`ListState`] and
    /// [`RichList::marked`] then count shown rows.
    #[must_use]
    pub const fn view(mut self, rows: &'a [usize]) -> Self {
        self.view = Some(rows);
        self
    }

    /// The row shown at `position`.
    fn shown(&self, position: usize) -> usize {
        self.view.map_or(position, |view| view[position])
    }

    /// How many rows are shown.
    fn len(&self) -> usize {
        self.view.map_or(self.rows.len(), <[usize]>::len)
    }

    /// With artwork drawn by `art`, for rows that show it.
    #[must_use]
    pub const fn art(mut self, art: Option<&'a ArtPainter<'a>>) -> Self {
        self.art = art;
        self
    }

    /// With matched positions to highlight, by index into the rows.
    #[must_use]
    pub const fn highlights(mut self, highlights: &'a dyn Fn(usize) -> Vec<u32>) -> Self {
        self.highlights = Some(highlights);
        self
    }

    fn draw_row(&self, row: &T, area: Rect, clip: Rect, buf: &mut Buffer, highlights: &[u32]) {
        let mut context = RowContext {
            theme: self.theme,
            icons: self.icons,
            highlights,
            art: self.art,
            cut_off: None,
        };
        if area == clip {
            row.render(area, buf, &context);
            return;
        }
        // Cut off at the bottom: draw it whole elsewhere and copy the part that shows. What's
        // there already (the theme's background) goes under it, as under a row drawn in place.
        let mut scratch = Buffer::empty(Rect { x: 0, y: 0, ..area });
        for dy in 0..clip.height {
            for dx in 0..clip.width {
                scratch[(dx, dy)] = buf[(clip.x + dx, clip.y + dy)].clone();
            }
        }
        context.cut_off = Some(clip);
        row.render(scratch.area, &mut scratch, &context);
        for dy in 0..clip.height {
            for dx in 0..clip.width {
                buf[(clip.x + dx, clip.y + dy)] = scratch[(dx, dy)].clone();
            }
        }
    }
}

/// `style` as drawn over a row. A reversed style takes dim off: terminals dim a cell's text
/// before reversing it, so a dim word would show on a darker background than the rest of the row
/// in some terminals and not in others.
fn over_row(style: Style) -> Style {
    if style.add_modifier.contains(Modifier::REVERSED) {
        style.remove_modifier(Modifier::DIM)
    } else {
        style
    }
}

impl<T: ListRow> StatefulWidget for RichList<'_, T> {
    type State = ListState;

    fn render(self, area: Rect, buf: &mut Buffer, state: &mut ListState) {
        let rows = self.rows;
        let placed = layout(state, self.len(), self.pinned, area.height, |position| {
            rows[self.shown(position)].height()
        });
        state.drawn = Some((area, placed.clone()));
        if area.width < 2 {
            return;
        }
        let gutter = self.theme.style(StyleKey::ListGutter);
        for Placed { index, y, height } in placed {
            let row = &rows[self.shown(index)];
            let full = Rect::new(area.x + 1, area.y + y, area.width - 1, height);
            let clip = full.intersection(area);
            let highlights = self
                .highlights
                .map(|find| find(self.shown(index)))
                .unwrap_or_default();
            self.draw_row(row, full, clip, buf, &highlights);
            let selected = index == state.cursor;
            let marked = self.marked.contains(&index);
            let (mark, style) = match (selected, self.focused) {
                (true, true) => (self.icons.selected, Some(StyleKey::ListSelected)),
                (true, false) => (self.icons.selected_blur, Some(StyleKey::ListSelectedBlur)),
                (false, _) if marked => (self.icons.selected, Some(StyleKey::ListMarked)),
                (false, _) => ("", None),
            };
            let heading = row.heading().min(full.height);
            let clip = Rect {
                y: full.y + heading,
                height: full.height - heading,
                ..full
            }
            .intersection(area);
            if let Some(key) = style {
                let art = row.art_width().min(clip.width);
                let text = Rect {
                    x: clip.x + art,
                    width: clip.width - art,
                    ..clip
                };
                buf.set_style(text, over_row(self.theme.style(key)));
            }
            if style.is_none() {
                continue;
            }
            for line in clip.top()..clip.bottom() {
                // `▸` marks the row's first line; `▌` runs down all of them.
                if mark == self.icons.selected_blur && line != clip.top() {
                    continue;
                }
                let cell = &mut buf[(area.x, line)];
                cell.set_symbol(mark);
                cell.set_style(gutter.remove_modifier(Modifier::REVERSED));
            }
        }
    }
}
