// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Queue mode (DESIGN.md §3.7): one pane listing what will play.
//!
//! The title counts the tracks and their time, and what's left to play; the status is where the
//! cursor is and how many entries are selected. The cursor and the block selection belong to
//! the [`PlayQueue`], since edits move them, so keys that move them come back as
//! [`Intent::QueueSelect`]; edits come back as [`Intent::QueueEdit`], and `⏎` as
//! [`Intent::PlayEntry`]. The view keeps the scroll position and the row style.

mod rows;
#[cfg(test)]
mod tests;

use std::fmt::Write as _;
use std::time::Duration;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Line;
use sap_core::queue::{Move, PlayQueue};
use sap_core::status::{PlayState, PlayerStatus};
use sap_core::text::{count_noun, fmt_duration, fmt_total, width};

pub use self::rows::QueueStyle;
use self::rows::{Columns, Mark, QueueRow};
use crate::component::{Component, Handled, ViewCtx};
use crate::intent::{Intent, QueueEdit, QueueSelect};
use crate::keymap::{Action, KeyContext};
use crate::theme::StyleKey;
use crate::widgets::{ListState, Pane, PaneFrame, RichList};

/// The Queue view.
#[derive(Debug, Clone, Default)]
pub struct QueueView {
    list: ListState,
    style: QueueStyle,
}

impl QueueView {
    /// The view, in one-line style.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Its row style.
    #[must_use]
    pub const fn style(&self) -> QueueStyle {
        self.style
    }

    /// Where `action` puts the cursor, given the list as last drawn.
    fn moved(&self, action: Action, cursor: usize, len: usize) -> Option<usize> {
        let mut list = self.list;
        list.select(cursor, len);
        match action {
            Action::Up => list.up(len),
            Action::Down => list.down(len),
            Action::PageUp => list.page_up(),
            Action::PageDown => list.page_down(len),
            Action::Top => list.home(),
            Action::Bottom => list.end(len),
            _ => return None,
        }
        Some(list.cursor())
    }
}

impl Component for QueueView {
    fn context(&self) -> KeyContext {
        KeyContext::Queue
    }

    fn handle(&mut self, action: Action, ctx: &ViewCtx<'_>) -> Handled {
        let select = |select| Handled::Intent(Intent::QueueSelect(select));
        if action == Action::CycleView {
            self.style = match self.style {
                QueueStyle::OneLine => QueueStyle::TwoLine,
                QueueStyle::TwoLine => QueueStyle::OneLine,
            };
            return Handled::Consumed;
        }
        let edit = |edit| Handled::Intent(Intent::QueueEdit(edit));
        if action == Action::Undo {
            // Even an empty queue: it may have just been cleared.
            return edit(QueueEdit::Undo);
        }
        let queue = ctx.queue;
        let Some(selection) = queue.selection() else {
            return Handled::Ignored;
        };
        if let Some(to) = self.moved(action, selection.cursor, queue.len()) {
            return select(QueueSelect::To(to));
        }
        match action {
            Action::ExtendUp => select(QueueSelect::Extend(-1)),
            Action::ExtendDown => select(QueueSelect::Extend(1)),
            Action::SelectAll => select(QueueSelect::All),
            Action::Back if selection.count() > 1 => select(QueueSelect::Clear),
            Action::MoveUp => edit(QueueEdit::Move(Move::Up)),
            Action::MoveDown => edit(QueueEdit::Move(Move::Down)),
            Action::MoveToTop => edit(QueueEdit::Move(Move::Top)),
            Action::MoveToBottom => edit(QueueEdit::Move(Move::Bottom)),
            Action::PlayNext => edit(QueueEdit::Move(Move::AfterCurrent)),
            Action::Delete => edit(QueueEdit::Remove),
            Action::ClearQueue => edit(QueueEdit::Clear),
            Action::Activate => queue
                .entries()
                .get(selection.cursor)
                .map_or(Handled::Consumed, |entry| {
                    Handled::Intent(Intent::PlayEntry(entry.id))
                }),
            Action::Reveal => playing_index(queue, ctx.status)
                .map_or(Handled::Consumed, |index| select(QueueSelect::To(index))),
            _ => Handled::Ignored,
        }
    }

    fn render(&mut self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        let queue = ctx.queue;
        let title = title(queue, ctx.status);
        let pane = Pane::new(&title).status(status(queue)).focused(true);
        let pane_frame = PaneFrame::new(vec![pane], ctx.ui.borders, ctx.theme);
        frame.render_widget(&pane_frame, area);
        let inner = pane_frame.inner(area)[0];
        if inner.is_empty() {
            return;
        }
        let buf = frame.buffer_mut();
        if queue.is_empty() {
            let library = crate::screen::key_label(ctx, Action::ShowLibrary);
            let hint = format!("Nothing queued. Add tracks from the Library ({library}).");
            buf.set_stringn(
                inner.x + 1,
                inner.y,
                hint,
                usize::from(inner.width.saturating_sub(1)),
                ctx.theme.style(StyleKey::TextDim),
            );
            return;
        }
        // The rows start after the list's gutter, and keep a column clear on the right.
        let row_width = inner.width.saturating_sub(2);
        let time = queue
            .entries()
            .iter()
            .filter_map(|entry| entry.track.duration)
            .map(|duration| width(&fmt_duration(duration)))
            .max()
            .unwrap_or(0);
        let time = u16::try_from(time).unwrap_or(u16::MAX);
        let columns = Columns::new(self.style, area.width, row_width, queue.len(), time);
        let mut list_area = inner;
        if columns.has_header() {
            let header = Rect {
                x: inner.x + 1,
                width: row_width,
                height: 1,
                ..inner
            };
            columns.render_header(header, buf, ctx.theme.style(StyleKey::TextDim));
            list_area.y += 1;
            list_area.height -= 1;
        }
        let selection = queue.selection();
        let block = selection.filter(|selection| selection.count() > 1);
        let playing = playing_index(queue, ctx.status);
        let rows: Vec<QueueRow<'_>> = queue
            .entries()
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                let mark = if Some(index) == playing {
                    Mark::Playing
                } else if !entry.available {
                    Mark::Missing
                } else if block.is_some_and(|block| block.cursor == index) {
                    Mark::Cursor
                } else {
                    Mark::None
                };
                QueueRow {
                    entry,
                    number: index + 1,
                    mark,
                    columns,
                }
            })
            .collect();
        if let Some(selection) = selection {
            self.list.select(selection.cursor, rows.len());
        }
        let marked = block.map_or(0..0, |block| {
            let range = block.range();
            *range.start()..*range.end() + 1
        });
        let list = RichList::new(&rows, ctx.theme, ctx.icons)
            .focused(true)
            .marked(marked);
        frame.render_stateful_widget(list, list_area, &mut self.list);
    }
}

/// Where the entry being played is, if it's in the queue.
fn playing_index(queue: &PlayQueue, status: &PlayerStatus) -> Option<usize> {
    if status.state == PlayState::Stopped {
        return None;
    }
    status.entry.and_then(|id| queue.index_of(id))
}

/// `Queue · 12 tracks · 58:21 · 46:10 left`, the times left out when no entry has a length.
fn title(queue: &PlayQueue, status: &PlayerStatus) -> String {
    if queue.is_empty() {
        return "Queue".to_owned();
    }
    let entries = queue.entries();
    let length = |from: usize| -> Duration {
        entries[from..]
            .iter()
            .filter_map(|entry| entry.track.duration)
            .sum()
    };
    let count = u64::try_from(entries.len()).unwrap_or(u64::MAX);
    let mut title = format!("Queue · {}", count_noun(count, "track", "tracks"));
    let total = length(0);
    // Without lengths there's no time to show.
    if total.is_zero() {
        return title;
    }
    let _ = write!(title, " · {}", fmt_total(total));
    if let Some(index) = playing_index(queue, status) {
        let current = entries[index].track.duration.unwrap_or_default();
        let left = length(index + 1) + current.saturating_sub(status.position);
        let _ = write!(title, " · {} left", fmt_total(left));
    }
    title
}

/// `7/12`, or `3 selected · 7/12`.
fn status(queue: &PlayQueue) -> Line<'static> {
    let Some(selection) = queue.selection() else {
        return Line::default();
    };
    let position = format!("{}/{}", selection.cursor + 1, queue.len());
    if selection.count() > 1 {
        Line::from(format!("{} selected · {position}", selection.count()))
    } else {
        Line::from(position)
    }
}
