// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Queue mode (DESIGN.md §3.7): one pane listing what will play.
//!
//! The title counts the tracks and their time, and what's left to play; the status is where the
//! cursor is and how many entries are selected. The cursor and the block selection belong to
//! the [`PlayQueue`], since edits move them, so keys that move them come back as
//! [`Intent::QueueSelect`]; edits come back as [`Intent::QueueEdit`], and `⏎` as
//! [`Intent::PlayEntry`]. The view keeps the scroll position, the row style, the sort menu and
//! quick-find.
//!
//! Quick-find (`/`) shows the matches best first, so while the queue is narrowed the cursor moves
//! through them (the queue's cursor follows), `⏎` plays, and the keys that select a block or edit
//! the queue do nothing: they need the queue in order. `Esc` shows the whole queue again, the
//! cursor on what was found.

mod rows;
mod sort_menu;
#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Duration;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Line;
use sap_core::queue::{EntryId, Move, PlayQueue};
use sap_core::status::{PlayState, PlayerStatus};
use sap_core::text::{count_noun, fmt_duration, fmt_total, width};

pub use self::rows::QueueStyle;
use self::rows::{Columns, Mark, QueueRow};
use self::sort_menu::SortMenu;
use super::FileInfoDialog;
use super::save_dialog::{SaveAnswer, SaveDialog, Saving};
use crate::component::{Component, Handled, ViewCommand, ViewCtx};
use crate::intent::{Intent, QueueEdit, QueueSelect};
use crate::keymap::{Action, KeyChord, KeyContext};
use crate::memory::ViewMemory;
use crate::mouse::{Mouse, MouseKind};
use crate::theme::StyleKey;
use crate::widgets::{Edit, ListRow, ListState, Pane, PaneFrame, QuickFind, RichList, RowContext};

/// The Queue view.
#[derive(Debug, Default)]
pub struct QueueView {
    /// The list as drawn: while narrowed, its cursor counts the matches shown.
    list: ListState,
    style: QueueStyle,
    menu: Option<SortMenu>,
    /// The save dialog, while it's open.
    save: Option<SaveDialog>,
    /// File info (`I`), while it's open.
    file_info: Option<FileInfoDialog>,
    /// The home directory, shown as `~` (File info's file).
    home: PathBuf,
    find: QuickFind,
    /// The entries quick-find last matched, to notice when the queue changes underneath.
    found: Vec<EntryId>,
}

impl QueueView {
    /// The view, in one-line style.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// With `home` shown as `~` (File info's file).
    #[must_use]
    pub fn with_home(mut self, home: PathBuf) -> Self {
        self.home = home;
        self
    }

    /// Its row style.
    #[must_use]
    pub const fn style(&self) -> QueueStyle {
        self.style
    }

    /// The sort menu's title, while it's open.
    #[must_use]
    pub fn sort_menu(&self) -> Option<&str> {
        self.menu.as_ref().map(SortMenu::title)
    }

    /// The save dialog's title, while it's open.
    #[must_use]
    pub fn save_dialog(&self) -> Option<String> {
        self.save.as_ref().map(SaveDialog::title)
    }

    /// The sort menu, the save dialog or File info, over `area`.
    fn render_overlays(&mut self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        if let Some(menu) = &self.menu {
            menu.render(frame, area, ctx);
        }
        if let Some(dialog) = &mut self.save {
            dialog.render(frame, area, ctx);
        }
        if let Some(dialog) = &mut self.file_info {
            dialog.render(frame, area, ctx);
        }
    }

    /// `I`: File info for the cursor's entry, read from its file.
    fn open_file_info(&mut self, cursor: usize, queue: &PlayQueue) -> Handled {
        let Some(entry) = queue.entries().get(cursor) else {
            return Handled::Consumed;
        };
        let locator = entry.track.locator.clone();
        self.file_info = Some(FileInfoDialog::new(locator.clone(), self.home.clone()));
        Handled::Intent(Intent::Inspect(locator))
    }

    /// A key while the save dialog is open: saving or cancelling closes it.
    fn handle_save(&mut self, action: Action, ctx: &ViewCtx<'_>) -> Handled {
        let Some(dialog) = &mut self.save else {
            return Handled::Ignored;
        };
        match dialog.handle(action, ctx) {
            SaveAnswer::Open => Handled::Consumed,
            SaveAnswer::Cancelled => {
                self.save = None;
                Handled::Consumed
            }
            SaveAnswer::Save(to) => {
                self.save = None;
                Handled::Intent(Intent::SaveQueue(to))
            }
        }
    }

    /// Quick-find, open or closed.
    #[must_use]
    pub const fn find(&self) -> &QuickFind {
        &self.find
    }

    /// Where `action` puts the cursor, given the list as last drawn.
    fn moved(&self, action: Action, cursor: usize, len: usize) -> Option<usize> {
        let mut list = self.list.clone();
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

    /// A key while the sort menu is open: a sort closes it, and so does `Esc`.
    fn handle_menu(&mut self, action: Action) -> Handled {
        if action == Action::Cancel {
            self.menu = None;
            return Handled::Consumed;
        }
        SortMenu::sort(action).map_or(Handled::Ignored, |sort| {
            self.menu = None;
            Handled::Intent(Intent::QueueEdit(QueueEdit::Sort(sort)))
        })
    }

    /// `/` in the whole queue: starts quick-find with the cursor where it is. A block selection
    /// doesn't survive narrowing.
    fn open_find(&mut self, queue: &PlayQueue) -> Handled {
        let Some(selection) = queue.selection() else {
            return Handled::Ignored;
        };
        let rows = findable(queue);
        self.list.select(selection.cursor, rows.len());
        self.find.open(&rows, &mut self.list);
        self.found = ids(queue);
        if selection.count() > 1 {
            select(QueueSelect::To(selection.cursor))
        } else {
            Handled::Consumed
        }
    }

    /// `Esc` in quick-find: the whole queue again, the cursor on the entry it was on.
    fn close_find(&mut self) -> Handled {
        let row = self.find.row_at(&self.list);
        self.find.close(&mut self.list);
        self.found.clear();
        row.map_or(Handled::Consumed, |row| select(QueueSelect::To(row)))
    }

    /// Matches again if the queue changed since quick-find last looked (tracks added from the
    /// Library, say). An emptied queue closes it.
    fn follow_queue(&mut self, queue: &PlayQueue) {
        if !self.find.is_open()
            || queue
                .entries()
                .iter()
                .map(|entry| entry.id)
                .eq(self.found.iter().copied())
        {
            return;
        }
        if queue.is_empty() {
            self.find.close(&mut self.list);
            self.found.clear();
            return;
        }
        let keep = queue.selection().map(|selection| selection.cursor);
        self.find
            .rows_changed(&findable(queue), &mut self.list, keep);
        self.found = ids(queue);
    }

    /// The queue's cursor to the match under the list's cursor.
    fn follow_match(&self) -> Handled {
        self.find
            .row_at(&self.list)
            .filter(|_| {
                self.find
                    .matches()
                    .is_some_and(|matches| !matches.is_empty())
            })
            .map_or(Handled::Consumed, |row| select(QueueSelect::To(row)))
    }

    /// Moves the list's cursor through the matches for `action`, if it's a move.
    fn move_in_matches(&mut self, action: Action) -> Option<Handled> {
        let shown = self.find.matches().map_or(0, <[usize]>::len);
        let to = self.moved(action, self.list.cursor(), shown)?;
        self.list.select(to, shown);
        Some(self.follow_match())
    }

    /// A key while typing the query.
    fn handle_typing(&mut self, action: Action, queue: &PlayQueue) -> Handled {
        match action {
            Action::Submit => {
                self.find.keep();
                Handled::Consumed
            }
            Action::Back => self.close_find(),
            Action::Up | Action::Down => self.move_in_matches(action).unwrap_or(Handled::Consumed),
            Action::ClearLine | Action::DeleteWord => {
                let edit = self.find.apply(action, &findable(queue), &mut self.list);
                self.after_edit(edit)
            }
            _ => Handled::Ignored,
        }
    }

    /// A key while the queue is narrowed and the query kept.
    fn handle_narrowed(&mut self, action: Action, ctx: &ViewCtx<'_>) -> Handled {
        let queue = ctx.queue;
        if let Some(handled) = self.move_in_matches(action) {
            return handled;
        }
        match action {
            Action::QuickFind => {
                self.find.open(&findable(queue), &mut self.list);
                Handled::Consumed
            }
            Action::Back => self.close_find(),
            Action::Activate => self
                .find
                .row_at(&self.list)
                .and_then(|row| queue.entries().get(row))
                .map_or(Handled::Consumed, |entry| {
                    Handled::Intent(Intent::PlayEntry(entry.id))
                }),
            Action::Reveal => {
                let shown = self.find.matches().unwrap_or_default();
                let len = shown.len();
                let at = playing_index(queue, ctx.status)
                    .and_then(|row| shown.iter().position(|&shown| shown == row));
                at.map_or(Handled::Consumed, |at| {
                    self.list.select(at, len);
                    self.follow_match()
                })
            }
            _ => Handled::Ignored,
        }
    }

    fn after_edit(&self, edit: Edit) -> Handled {
        match edit {
            Edit::Changed => self.follow_match(),
            _ => Handled::Consumed,
        }
    }
}

impl Component for QueueView {
    fn remember(&self, memory: &mut ViewMemory) {
        memory.queue.style = Some(self.style);
    }

    fn recall(&mut self, memory: &ViewMemory) {
        if let Some(style) = memory.queue.style {
            self.style = style;
        }
    }

    fn context(&self) -> KeyContext {
        if let Some(dialog) = &self.save {
            dialog.context()
        } else if let Some(dialog) = &self.file_info {
            dialog.context()
        } else if self.menu.is_some() {
            KeyContext::SortMenu
        } else if self.find.is_typing() {
            KeyContext::QuickFindInput
        } else {
            KeyContext::Queue
        }
    }

    fn handle(&mut self, action: Action, ctx: &ViewCtx<'_>) -> Handled {
        if self.save.is_some() {
            return self.handle_save(action, ctx);
        }
        if let Some(dialog) = &mut self.file_info {
            let handled = dialog.handle(action, ctx);
            if dialog.is_closed() {
                self.file_info = None;
            }
            return handled;
        }
        if self.menu.is_some() {
            return self.handle_menu(action);
        }
        self.follow_queue(ctx.queue);
        if self.find.is_typing() {
            return self.handle_typing(action, ctx.queue);
        }
        if action == Action::CycleView {
            self.style = match self.style {
                QueueStyle::OneLine => QueueStyle::TwoLine,
                QueueStyle::TwoLine => QueueStyle::OneLine,
            };
            return Handled::Consumed;
        }
        if self.find.is_open() {
            return self.handle_narrowed(action, ctx);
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
            Action::QuickFind => self.open_find(queue),
            Action::Sort => {
                self.menu = Some(SortMenu::new(selection.count()));
                Handled::Consumed
            }
            Action::SaveQueue => {
                self.save = Some(SaveDialog::new(Saving::Queue(queue.len()), ctx));
                Handled::Consumed
            }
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
            Action::FileInfo => self.open_file_info(selection.cursor, queue),
            _ => Handled::Ignored,
        }
    }

    fn key(&mut self, chord: KeyChord, ctx: &ViewCtx<'_>) -> Handled {
        if let Some(dialog) = &mut self.save {
            dialog.key(chord);
            return Handled::Consumed;
        }
        if self.file_info.is_some() {
            return Handled::Ignored;
        }
        if !self.find.is_typing() {
            return Handled::Ignored;
        }
        self.follow_queue(ctx.queue);
        let edit = self
            .find
            .handle(chord, &findable(ctx.queue), &mut self.list);
        self.after_edit(edit)
    }

    fn command(&mut self, command: ViewCommand) {
        if let Some(dialog) = &mut self.file_info {
            dialog.answer(command);
        }
    }

    /// A click puts the queue's cursor on the entry (or the match) there, a double click plays
    /// it, and the wheel moves the cursor. A dialog or the sort menu takes none of it.
    fn mouse(&mut self, mouse: Mouse, ctx: &ViewCtx<'_>) -> Handled {
        if let Some(dialog) = &mut self.file_info {
            return dialog.mouse(mouse, ctx);
        }
        if self.save.is_some() || self.menu.is_some() {
            return Handled::Consumed;
        }
        let at = mouse.at;
        if !self.list.contains(at) {
            return Handled::Ignored;
        }
        let queue = ctx.queue;
        self.follow_queue(queue);
        let play = |row: usize| {
            queue.entries().get(row).map_or(Handled::Consumed, |entry| {
                Handled::Intent(Intent::PlayEntry(entry.id))
            })
        };
        let down = match mouse.kind {
            MouseKind::ScrollUp => false,
            MouseKind::ScrollDown => true,
            MouseKind::Press | MouseKind::DoubleClick => {
                let Some(position) = self.list.row_at(at) else {
                    return Handled::Consumed;
                };
                if !self.find.is_open() {
                    return if mouse.kind == MouseKind::DoubleClick {
                        play(position)
                    } else {
                        select(QueueSelect::To(position))
                    };
                }
                // Narrowed, the list's cursor counts the matches.
                self.find.keep();
                let shown = self.find.matches().map_or(0, <[usize]>::len);
                self.list.select(position, shown);
                return match self.find.row_at(&self.list) {
                    Some(row) if mouse.kind == MouseKind::DoubleClick => play(row),
                    _ => self.follow_match(),
                };
            }
            MouseKind::Drag | MouseKind::Release => return Handled::Ignored,
        };
        if self.find.is_open() {
            let shown = self.find.matches().map_or(0, <[usize]>::len);
            return if self.list.wheel(down, shown) {
                self.follow_match()
            } else {
                Handled::Consumed
            };
        }
        let Some(selection) = queue.selection() else {
            return Handled::Consumed;
        };
        let mut list = self.list.clone();
        list.select(selection.cursor, queue.len());
        if list.wheel(down, queue.len()) {
            select(QueueSelect::To(list.cursor()))
        } else {
            Handled::Consumed
        }
    }

    fn render(&mut self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        let queue = ctx.queue;
        self.follow_queue(queue);
        self.list.hide();
        let title = title(queue, ctx.status);
        let status = self.find.count().map_or_else(|| status(queue), Line::from);
        let query = self.find.label().unwrap_or_default();
        let pane = Pane::new(&title).status(status).query(&query).focused(true);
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
            // File info stays over the queue emptied under it.
            self.render_overlays(frame, area, ctx);
            return;
        }
        // The rows start after the list's gutter, and keep a column clear on the right.
        let row_width = inner.width.saturating_sub(2);
        // The longest length is the widest (`fmt_duration` never gets narrower), so only it is
        // formatted, not every entry's, on every frame (DESIGN.md §7.7).
        let time = queue
            .entries()
            .iter()
            .filter_map(|entry| entry.track.duration)
            .max()
            .map_or(0, |longest| width(&fmt_duration(longest)));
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
        let shown = self.find.matches();
        let block = selection.filter(|selection| shown.is_none() && selection.count() > 1);
        let cursor = block.map(|block| block.cursor);
        let rows = queue_rows(
            queue,
            columns,
            playing_index(queue, ctx.status),
            cursor,
            ctx,
        );
        // The list's cursor shows the queue's, among the matches while narrowed (if it's one).
        if let Some(selection) = selection {
            match shown {
                Some(shown) => {
                    if let Some(at) = shown.iter().position(|&row| row == selection.cursor) {
                        self.list.select(at, shown.len());
                    }
                }
                None => self.list.select(selection.cursor, rows.len()),
            }
        }
        let marked = block.map_or(0..0, |block| {
            let range = block.range();
            *range.start()..*range.end() + 1
        });
        let find = &self.find;
        let highlights = |row: usize| find.highlights(&rows[row].title);
        let mut list = RichList::new(&rows, ctx.theme, ctx.icons)
            .focused(true)
            .marked(marked);
        if let Some(shown) = shown {
            list = list.view(shown).highlights(&highlights);
        }
        frame.render_stateful_widget(list, list_area, &mut self.list);
        self.render_overlays(frame, area, ctx);
    }
}

/// The queue's rows: the playing entry marked, then a missing one, then the cursor of a block
/// `cursor` is in.
fn queue_rows<'a>(
    queue: &'a PlayQueue,
    columns: Columns,
    playing: Option<usize>,
    cursor: Option<usize>,
    ctx: &ViewCtx<'_>,
) -> Vec<QueueRow<'a>> {
    queue
        .entries()
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let mark = if Some(index) == playing {
                Mark::Playing
            } else if !entry.available {
                Mark::Missing
            } else if cursor == Some(index) {
                Mark::Cursor
            } else {
                Mark::None
            };
            QueueRow {
                entry,
                title: entry.track.display_title(),
                number: index + 1,
                mark,
                columns,
                show_editions: ctx.ui.show_editions,
            }
        })
        .collect()
}

/// A cursor or selection change.
const fn select(select: QueueSelect) -> Handled {
    Handled::Intent(Intent::QueueSelect(select))
}

/// An entry as quick-find sees it: its title, or its file name.
struct Findable<'a>(Cow<'a, str>);

impl ListRow for Findable<'_> {
    fn height(&self) -> u16 {
        1
    }

    fn render(&self, _: Rect, _: &mut ratatui::buffer::Buffer, _: &RowContext<'_>) {}

    fn search_text(&self) -> &str {
        &self.0
    }
}

fn findable(queue: &PlayQueue) -> Vec<Findable<'_>> {
    queue
        .entries()
        .iter()
        .map(|entry| Findable(entry.track.display_title()))
        .collect()
}

fn ids(queue: &PlayQueue) -> Vec<EntryId> {
    queue.entries().iter().map(|entry| entry.id).collect()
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
