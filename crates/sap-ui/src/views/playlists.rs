// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Playlists mode (DESIGN.md §3.8): the playlists the library lists, wherever their files are
//! (`↗` for one outside the playlist directory), beside a preview of the highlighted one.
//!
//! ```text
//! ┏ Playlists ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓┌ Road Trip Classics ───────────────────┐
//! ┃ Late Night Ambient                                  ┃│  1  Baba O'Riley — The Who            │
//! ┃     24 tracks · 1h 42m · modified 3 days ago        ┃│  2  Go Your Own Way — Fleetwood Mac   │
//! ┃▌Road Trip Classics                                  ┃│  3  Hotel California — Eagles         │
//! ┃▌    38 tracks · 2h 51m · modified yesterday         ┃│     … 35 more                         │
//! ┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━ 2/4 ━┛└──────────────────────────── 38 tracks ─┘
//! ```
//!
//! The list is read through [`ViewCtx::playlists`] when it's first needed and again when
//! [`ViewCtx::library_version`] changes, the cursor staying on its playlist. The preview reads
//! the highlighted playlist's entries when it's drawn or focused and isn't up to date. Unfocused,
//! it shows the first entries and how many more there are; `→` focuses it, to move through the
//! entries and play from one, and `←` goes back (ending its quick-find, its cursor back at the
//! top). `v` hides it, and `→` shows it again. Below [`PANES_MIN_WIDTH`] only the focused pane shows.
//!
//! A filter playlist's second line counts its filters too, and its preview lists them, each with
//! the tracks it adds after the lines above it (`+1,204`); a filter that doesn't parse is marked
//! and dimmed, and says why at the foot of the focused preview while the cursor is on it.
//!
//! `⏎` replaces the queue with the playlist and plays it, and `a` `A` `i` add it to the end, the
//! start, or after the current track. In the preview `⏎` replaces the queue and plays from the
//! highlighted entry (a filter playlist: from that line's first track).
//!
//! `o` opens a playlist file, or every playlist in a folder, with the picker; once the library
//! has listed them the cursor goes to the first, and a folder's count shows at the foot of the
//! list. `n` renames the highlighted playlist's file, checking the name against the playlists
//! listed from the same folder first. `d` takes the playlist off the list, after asking; its
//! file stays. A rename that can't be done says why at the foot of the list until the next key. Both lists are read again when
//! [`ViewCtx::playlists_version`] changes too.

#[cfg(test)]
mod tests;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Position, Rect};
use ratatui::style::Style;
use ratatui::text::Line;
use sap_core::model::{FilterEntry, PlaylistEntry, PlaylistId, PlaylistInfo, PlaylistKind};
use sap_core::playlist::valid_name;
use sap_core::ports::PreviewLine;
use sap_core::text::{
    count_noun, ellipsize_end, ellipsize_path, fmt_count, fmt_relative_time, fmt_total, width,
};

use super::library::PANES_MIN_WIDTH;
use super::picker::tilde;
use crate::component::{Component, Handled, ViewCommand, ViewCtx};
use crate::intent::{Intent, LineEdit, PickerPurpose, PickerRequest, Where};
use crate::keymap::{Action, HelpItem, KeyChord, KeyContext};
use crate::memory::ViewMemory;
use crate::mouse::{Mouse, MouseKind};
use crate::screen::key_label_in;
use crate::theme::{Icons, StyleKey};
use crate::widgets::{
    Answer, ConfirmDialog, ListRow, ListState, Pane, PaneFrame, PromptDialog, QuickFind, RichList,
    RowContext, put_found,
};

/// How far a playlist's second line is indented.
const INDENT: u16 = 4;

/// The shortest a folder is cut to on the second line of a playlist outside the directory.
const FOLDER_MIN_WIDTH: usize = 12;

/// The list's share of the width, beside the preview's.
const LIST_SHARE: u16 = 6;

/// The preview's share of the width.
const PREVIEW_SHARE: u16 = 5;

/// Which pane has focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Focus {
    /// The playlists.
    #[default]
    List,
    /// The highlighted playlist's entries.
    Preview,
}

/// The library and playlist versions something was read at.
type Stamp = (u64, u64);

fn stamp(ctx: &ViewCtx<'_>) -> Stamp {
    (ctx.library_version, ctx.playlists_version)
}

/// A dialog open over the view.
#[derive(Debug)]
enum Dialog {
    /// The playlist's new name.
    Rename {
        dialog: PromptDialog,
        playlist: PlaylistId,
        file: PathBuf,
    },
    /// Take this playlist off the list?
    Remove {
        dialog: ConfirmDialog,
        playlist: PlaylistId,
    },
}

/// What the preview lists: an M3U's tracks, or a filter playlist's filters.
#[derive(Debug)]
enum Lines {
    Tracks(Vec<PlaylistEntry>),
    Filters(Vec<FilterEntry>),
}

impl Lines {
    fn len(&self) -> usize {
        match self {
            Self::Tracks(entries) => entries.len(),
            Self::Filters(filters) => filters.len(),
        }
    }

    /// Each line as shown and matched: `Baba O'Riley — The Who`, or the filter.
    fn texts(&self) -> Vec<String> {
        match self {
            Self::Tracks(entries) => entries.iter().map(text).collect(),
            Self::Filters(filters) => filters.iter().map(|filter| filter.text.clone()).collect(),
        }
    }
}

/// The preview: one playlist's lines, as last read.
#[derive(Debug)]
struct Preview {
    /// The playlist it was read for, and the versions then.
    read: Option<(PlaylistId, Stamp)>,
    /// The lines, or why they can't be read.
    entries: Result<Lines, String>,
    /// Each line as shown and matched.
    texts: Vec<String>,
    list: ListState,
    find: QuickFind,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            read: None,
            entries: Ok(Lines::Tracks(Vec::new())),
            texts: Vec::new(),
            list: ListState::default(),
            find: QuickFind::new(),
        }
    }
}

impl Preview {
    /// How many lines there are.
    fn len(&self) -> usize {
        self.entries.as_ref().map_or(0, Lines::len)
    }

    /// Lines shown: the matches while narrowed.
    fn shown(&self) -> usize {
        self.find
            .matches()
            .map_or_else(|| self.len(), <[usize]>::len)
    }

    /// The index of the line under the cursor.
    fn selected(&self) -> Option<usize> {
        self.find
            .row_at(&self.list)
            .filter(|&index| index < self.len())
    }

    /// Why the filter under the cursor doesn't parse, if it doesn't.
    fn selected_error(&self) -> Option<String> {
        let Ok(Lines::Filters(filters)) = &self.entries else {
            return None;
        };
        let filter = filters.get(self.selected()?)?;
        filter.adds.as_ref().err().map(ToString::to_string)
    }

    /// Takes `entries`, read for `read`: the cursor stays where it was if it's the same playlist
    /// read again, else goes to the top, quick-find closed.
    fn set(&mut self, entries: Result<Lines, String>, read: Option<(PlaylistId, Stamp)>) {
        let same = matches!((&self.read, &read), (Some((was, _)), Some((now, _))) if was == now);
        let at = self.selected().unwrap_or(0);
        self.texts = entries.as_ref().map(Lines::texts).unwrap_or_default();
        self.entries = entries;
        self.read = read;
        if !same {
            self.list = ListState::default();
            self.find = QuickFind::new();
            return;
        }
        let len = self.texts.len();
        if self.find.is_open() {
            self.find
                .rows_changed(&findable(&self.texts), &mut self.list, Some(at.min(len)));
        } else {
            self.list.select(at, len);
        }
    }
}

/// The Playlists view.
#[derive(Debug)]
pub struct PlaylistsView {
    home: PathBuf,
    rows: Result<Vec<PlaylistInfo>, String>,
    /// Each playlist's name as listed and matched: the file name, outside the directory.
    names: Vec<String>,
    list: ListState,
    find: QuickFind,
    preview: Preview,
    focus: Focus,
    /// Whether the preview pane shows (`v`).
    previewing: bool,
    /// The versions the rows were read at.
    version: Option<Stamp>,
    dialog: Option<Dialog>,
    /// Why the last key did nothing, until the next.
    notice: Option<String>,
    /// A playlist just added, for the cursor to go to once it's listed.
    added: Option<PlaylistId>,
    /// The playlist the last run left selected, for the first read only.
    recalled: Option<PlaylistId>,
    /// Where the last draw put the preview, for the mouse; nothing when it wasn't drawn.
    preview_area: Rect,
    /// A playlist's entry for the preview's cursor to go to once the playlist is read again.
    show_line: Option<(PlaylistId, usize)>,
}

impl PlaylistsView {
    /// The view, showing paths under `home` with `~`.
    #[must_use]
    pub fn new(home: PathBuf) -> Self {
        Self {
            home,
            rows: Ok(Vec::new()),
            names: Vec::new(),
            list: ListState::default(),
            find: QuickFind::new(),
            preview: Preview::default(),
            focus: Focus::List,
            previewing: true,
            version: None,
            dialog: None,
            notice: None,
            added: None,
            recalled: None,
            preview_area: Rect::default(),
            show_line: None,
        }
    }

    /// The dialog's title, while one is open.
    #[must_use]
    pub fn dialog(&self) -> Option<&str> {
        self.dialog.as_ref().map(|dialog| match dialog {
            Dialog::Rename { dialog, .. } => dialog.title(),
            Dialog::Remove { dialog, .. } => dialog.title(),
        })
    }

    /// The notice at the foot of the list, if there is one.
    #[must_use]
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    fn infos(&self) -> &[PlaylistInfo] {
        self.rows.as_deref().unwrap_or_default()
    }

    /// The highlighted playlist.
    fn selected(&self) -> Option<&PlaylistInfo> {
        self.find
            .row_at(&self.list)
            .and_then(|index| self.infos().get(index))
    }

    /// The highlighted playlist, if it can be loaded.
    fn loadable(&self) -> Option<PlaylistId> {
        self.selected()
            .filter(|info| info.problem.is_none())
            .map(|info| info.id)
    }

    /// The playlists, read again if the library or the playlists changed, the cursor staying on
    /// its playlist, or going to the one just opened or renamed.
    fn refresh(&mut self, ctx: &ViewCtx<'_>) {
        if self.version == Some(stamp(ctx)) {
            return;
        }
        self.version = Some(stamp(ctx));
        let selected = self
            .recalled
            .take()
            .or_else(|| self.selected().map(|info| info.id));
        let at = self.list.cursor();
        self.rows = ctx.playlists.list().map_err(|error| error.to_string());
        self.names = self.infos().iter().map(listed_name).collect();
        let infos = self.rows.as_deref().unwrap_or_default();
        let position = |id: PlaylistId| infos.iter().position(|info| info.id == id);
        let added = self.added.and_then(position);
        let cursor = added.or_else(|| selected.and_then(position)).unwrap_or(at);
        if added.is_some() {
            self.added = None;
        }
        if self.find.is_open() {
            self.find
                .rows_changed(&findable(&self.names), &mut self.list, Some(cursor));
        } else {
            self.list.select(cursor, self.names.len());
        }
    }

    /// The highlighted playlist's entries, read again if it's another playlist or the library
    /// changed. A playlist that can't be read shows why.
    fn refresh_preview(&mut self, ctx: &ViewCtx<'_>) {
        let Some(info) = self.selected() else {
            self.preview.set(Ok(Lines::Tracks(Vec::new())), None);
            return;
        };
        let read = (info.id, stamp(ctx));
        if self.preview.read.as_ref() == Some(&read) {
            return;
        }
        let entries = match (&info.problem, info.kind) {
            (Some(problem), _) => Err(problem.clone()),
            (None, PlaylistKind::M3u) => ctx
                .playlists
                .entries(info.id)
                .map(Lines::Tracks)
                .map_err(|error| error.to_string()),
            (None, PlaylistKind::Filter) => ctx
                .playlists
                .filters(info.id)
                .map(Lines::Filters)
                .map_err(|error| error.to_string()),
        };
        self.preview.set(entries, Some(read));
        if let Some((playlist, index)) = self.show_line
            && playlist == read.0
        {
            self.show_line = None;
            let len = self.preview.len();
            self.preview
                .list
                .select(index.min(len.saturating_sub(1)), len);
        }
    }

    /// `d` in the preview: delete the line under the cursor, an M3U's track or a filter. The
    /// file is written once the view is done with the playlist.
    fn delete_line(&self) -> Option<Intent> {
        let info = self.selected()?;
        let index = self.preview.selected()?;
        let was = match self.preview.entries.as_ref().ok()? {
            Lines::Tracks(entries) => PreviewLine::Track(entries.get(index)?.clone()),
            Lines::Filters(filters) => {
                let filter = filters.get(index)?;
                PreviewLine::Filter {
                    line: filter.line,
                    text: filter.text.clone(),
                }
            }
        };
        Some(Intent::DeleteEntry {
            playlist: info.id,
            index,
            was,
        })
    }

    /// `e` in a filter playlist's preview: edit the line under the cursor in the Library.
    fn edit_line(&self) -> Option<Intent> {
        let info = self.selected()?;
        let Ok(Lines::Filters(filters)) = &self.preview.entries else {
            return None;
        };
        let index = self.preview.selected()?;
        let filter = filters.get(index)?;
        Some(Intent::EditFilterLine(LineEdit {
            playlist: info.id,
            name: info.name.clone(),
            number: index + 1,
            count: filters.len(),
            line: filter.line,
            text: filter.text.clone(),
        }))
    }

    /// `→`: the preview, shown if it was hidden, takes focus if there's anything in it.
    fn focus_preview(&mut self, ctx: &ViewCtx<'_>) {
        self.previewing = true;
        self.refresh_preview(ctx);
        if self.preview.len() > 0 {
            self.focus = Focus::Preview;
        }
    }

    /// `←`: back to the list, the preview showing the playlist from its start, where its
    /// cursor is when it's focused again.
    fn leave_preview(&mut self) {
        self.focus = Focus::List;
        self.preview.find = QuickFind::new();
        self.preview.list = ListState::default();
    }

    /// The mouse over the list: the list takes focus, a click moves its cursor and a double
    /// click is `⏎`; `wheel` (down or not) moves the cursor.
    fn mouse_list(
        &mut self,
        at: Position,
        wheel: Option<bool>,
        double: bool,
        ctx: &ViewCtx<'_>,
    ) -> Handled {
        if self.focus == Focus::Preview {
            self.leave_preview();
        }
        if self.find.is_typing() {
            self.find.keep();
        }
        let len = self.find.matches().map_or(self.names.len(), <[usize]>::len);
        if let Some(down) = wheel {
            self.list.wheel(down, len);
            return Handled::Consumed;
        }
        let Some(row) = self.list.row_at(at) else {
            return Handled::Consumed;
        };
        self.list.select(row, len);
        if double {
            return self.handle_list(Action::Activate, ctx);
        }
        Handled::Consumed
    }

    /// The mouse over the preview: it takes focus, as `→` would, with its cursor on the entry
    /// clicked; a double click is `⏎`, and `wheel` (down or not) moves the cursor.
    fn mouse_preview(
        &mut self,
        at: Position,
        wheel: Option<bool>,
        double: bool,
        ctx: &ViewCtx<'_>,
    ) -> Handled {
        let row = if self.focus == Focus::List {
            if self.find.is_typing() {
                self.find.keep();
            }
            self.focus_preview(ctx);
            if self.focus == Focus::List {
                return Handled::Consumed;
            }
            // Unfocused, it shows its entries from the top, one a line.
            Some(usize::from(at.y - self.preview_area.y))
        } else {
            if self.preview.find.is_typing() {
                self.preview.find.keep();
            }
            self.preview.list.row_at(at)
        };
        let preview = &mut self.preview;
        let shown = preview.shown();
        if let Some(down) = wheel {
            preview.list.wheel(down, shown);
            return Handled::Consumed;
        }
        let Some(row) = row else {
            return Handled::Consumed;
        };
        preview.list.select(row, shown);
        if double {
            return self.handle_preview(Action::Activate);
        }
        Handled::Consumed
    }

    fn handle_list(&mut self, action: Action, ctx: &ViewCtx<'_>) -> Handled {
        if self.find.is_typing() {
            let rows = findable(&self.names);
            return find_action(&mut self.find, &mut self.list, &rows, action);
        }
        let len = self.find.matches().map_or(self.names.len(), <[usize]>::len);
        if step(&mut self.list, action, len) {
            return Handled::Consumed;
        }
        let playlist = self.loadable();
        let load = |at| playlist.map(|playlist| Intent::EnqueuePlaylist { playlist, at });
        let intent = match action {
            Action::Activate => playlist.map(|playlist| Intent::PlayPlaylist {
                playlist,
                at: Where::Replace,
                from: None,
            }),
            Action::Append => load(Where::End),
            Action::Prepend => load(Where::Start),
            Action::PlayNext => load(Where::Next),
            Action::FocusRight => {
                self.focus_preview(ctx);
                None
            }
            Action::CycleView => {
                self.previewing = !self.previewing;
                None
            }
            Action::QuickFind => {
                self.find.open(&findable(&self.names), &mut self.list);
                None
            }
            Action::Back if self.find.is_open() => {
                self.find.close(&mut self.list);
                None
            }
            Action::OpenFile => Some(Intent::OpenPicker(PickerRequest {
                purpose: PickerPurpose::OpenPlaylist,
                start: None,
            })),
            Action::Rename => {
                self.ask_rename();
                None
            }
            Action::Delete => {
                self.ask_remove();
                None
            }
            _ => return Handled::Ignored,
        };
        intent.map_or(Handled::Consumed, Handled::Intent)
    }

    /// `n`: prompts for the highlighted playlist's new name.
    fn ask_rename(&mut self) {
        let Some(info) = self.selected() else {
            return;
        };
        if let Some(problem) = &info.problem {
            self.notice = Some(format!("Can't rename {}: {problem}", listed_name(info)));
            return;
        }
        let Some(file) = info.file.clone() else {
            return;
        };
        self.dialog = Some(Dialog::Rename {
            dialog: PromptDialog::new(
                "Rename playlist",
                "Name",
                info.name.clone(),
                "Its file is renamed too, keeping its extension.",
                "rename",
            ),
            playlist: info.id,
            file,
        });
    }

    /// The rename to ask for, if `name` can be one for `playlist`'s file at `path`: a file name
    /// not taken by another playlist of its kind listed from the same folder (`Rock.m3u8` and
    /// `Rock.flt` can both be there). Otherwise the notice says why.
    fn rename(&mut self, playlist: PlaylistId, path: &Path, name: &str) -> Option<Intent> {
        let Some(name) = valid_name(name) else {
            self.notice = Some(format!("\"{}\" can't be a playlist name", name.trim()));
            return None;
        };
        let kind = PlaylistKind::of(path).unwrap_or_default();
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or(kind.extensions()[0]);
        let renamed = path.with_file_name(format!("{name}.{extension}"));
        if renamed == path {
            return None;
        }
        // Only the case changes: the same file on a case-insensitive file system.
        let same_file = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| stem.eq_ignore_ascii_case(name));
        let taken = self.infos().iter().any(|info| {
            info.id != playlist
                && info.kind == kind
                && info.file.as_deref().and_then(Path::parent) == path.parent()
                && info.name == name
        });
        if taken && !same_file {
            self.notice = Some(format!("There's already a playlist called {name}"));
            return None;
        }
        Some(Intent::RenamePlaylist {
            playlist,
            name: name.to_owned(),
        })
    }

    /// `d`: asks before taking the highlighted playlist off the list. Its file stays.
    fn ask_remove(&mut self) {
        let Some(info) = self.selected() else {
            return;
        };
        let mut lines = vec![format!("Remove {} from the list?", listed_name(info))];
        if let Some(file) = &info.file {
            let folder = tilde(file.parent().unwrap_or(Path::new("/")), &self.home);
            lines.push(format!("Its file stays in {folder}."));
        }
        self.dialog = Some(Dialog::Remove {
            dialog: ConfirmDialog::new("Remove playlist?", lines, "remove"),
            playlist: info.id,
        });
    }

    /// A key while a dialog is open: its answer closes it.
    fn handle_dialog(&mut self, action: Action) -> Handled {
        let Some(open) = &mut self.dialog else {
            return Handled::Ignored;
        };
        let answer = match open {
            Dialog::Rename { dialog, .. } => dialog.handle(action),
            Dialog::Remove { dialog, .. } => dialog.handle(action),
        };
        let text = match answer {
            Answer::Open => return Handled::Consumed,
            Answer::No => {
                self.dialog = None;
                return Handled::Consumed;
            }
            Answer::Yes(text) => text,
        };
        let intent = match self.dialog.take() {
            Some(Dialog::Rename { playlist, file, .. }) => self.rename(playlist, &file, &text),
            Some(Dialog::Remove { playlist, .. }) => Some(Intent::RemovePlaylist(playlist)),
            None => None,
        };
        intent.map_or(Handled::Consumed, Handled::Intent)
    }

    fn handle_preview(&mut self, action: Action) -> Handled {
        let preview = &mut self.preview;
        if preview.find.is_typing() {
            let rows = findable(&preview.texts);
            return find_action(&mut preview.find, &mut preview.list, &rows, action);
        }
        let shown = preview.shown();
        if step(&mut preview.list, action, shown) {
            return Handled::Consumed;
        }
        match action {
            Action::Activate => {
                let from = self.preview.selected();
                let intent = self.loadable().map(|playlist| Intent::PlayPlaylist {
                    playlist,
                    at: Where::Replace,
                    from,
                });
                return intent.map_or(Handled::Consumed, Handled::Intent);
            }
            Action::FocusLeft => self.leave_preview(),
            Action::EditLine => {
                return self.edit_line().map_or(Handled::Consumed, Handled::Intent);
            }
            Action::Delete => {
                return self
                    .delete_line()
                    .map_or(Handled::Consumed, Handled::Intent);
            }
            Action::Undo => {
                return self
                    .selected()
                    .filter(|info| info.undoable)
                    .map_or(Handled::Consumed, |info| {
                        Handled::Intent(Intent::UndoLineChange(info.id))
                    });
            }
            Action::QuickFind => {
                let preview = &mut self.preview;
                preview
                    .find
                    .open(&findable(&preview.texts), &mut preview.list);
            }
            Action::Back if self.preview.find.is_open() => {
                let preview = &mut self.preview;
                preview.find.close(&mut preview.list);
            }
            _ => return Handled::Ignored,
        }
        Handled::Consumed
    }

    /// The list pane's status: `2/4`, or quick-find's count.
    fn position(&self) -> String {
        if let Some(count) = self.find.count() {
            return count;
        }
        if self.names.is_empty() {
            return String::new();
        }
        format!("{}/{}", self.list.cursor() + 1, self.names.len())
    }

    fn render_list(&mut self, frame: &mut Frame<'_>, mut area: Rect, ctx: &ViewCtx<'_>) {
        if let Some(notice) = &self.notice
            && area.height > 0
        {
            area.height -= 1;
            let x = area.x.saturating_add(1).min(area.right());
            let at = Rect::new(x, area.bottom(), area.right() - x, 1);
            put(
                frame.buffer_mut(),
                at,
                notice,
                ctx.theme.style(StyleKey::TextError),
            );
        }
        if self.names.is_empty() {
            let save = key_label_in(ctx, KeyContext::Queue, Action::SaveQueue);
            let open = key_label_in(ctx, KeyContext::Playlists, Action::OpenFile);
            let lines = [
                ("No playlists yet.".to_owned(), StyleKey::Text),
                (
                    format!("Save the queue with {save} in Queue, or open one with {open}."),
                    StyleKey::ListSecondary,
                ),
            ];
            render_lines(frame.buffer_mut(), area, &lines, ctx);
            return;
        }
        let home = self.home.as_path();
        let infos = self.rows.as_deref().unwrap_or_default();
        let rows: Vec<PlaylistRow<'_>> = infos
            .iter()
            .zip(&self.names)
            .map(|(info, name)| PlaylistRow {
                info,
                name,
                home,
                wall: ctx.wall,
            })
            .collect();
        let find = &self.find;
        let highlights = |row: usize| find.highlights(rows[row].search_text());
        let mut list = RichList::new(&rows, ctx.theme, ctx.icons)
            .focused(self.focus == Focus::List && self.dialog.is_none());
        if let Some(shown) = find.matches() {
            list = list.view(shown).highlights(&highlights);
        }
        frame.render_stateful_widget(list, area, &mut self.list);
    }

    fn render_preview(&mut self, frame: &mut Frame<'_>, mut area: Rect, ctx: &ViewCtx<'_>) {
        let focused = self.focus == Focus::Preview;
        let preview = &mut self.preview;
        let lines = match &preview.entries {
            Ok(lines) => lines,
            Err(error) => {
                let lines = [(
                    format!("Can't read this playlist: {error}"),
                    StyleKey::TextError,
                )];
                render_lines(frame.buffer_mut(), area, &lines, ctx);
                return;
            }
        };
        if lines.len() == 0 {
            let empty = match lines {
                Lines::Tracks(_) => "This playlist is empty.",
                Lines::Filters(_) => "This playlist has no filters.",
            };
            let lines = [(empty.to_owned(), StyleKey::ListSecondary)];
            render_lines(frame.buffer_mut(), area, &lines, ctx);
            return;
        }
        // The filter under the cursor that doesn't parse says why at the foot, as the filter
        // bar does.
        if focused
            && let Some(error) = preview.selected_error()
            && area.height > 1
        {
            area.height -= 1;
            let x = area.x.saturating_add(1).min(area.right());
            let at = Rect::new(x, area.bottom(), area.right() - x, 1);
            put(
                frame.buffer_mut(),
                at,
                &error,
                ctx.theme.style(StyleKey::TextError),
            );
        }
        let digits = u16::try_from(lines.len().to_string().len()).unwrap_or(u16::MAX);
        match lines {
            Lines::Tracks(entries) => {
                let rows: Vec<EntryRow<'_>> = entries
                    .iter()
                    .zip(&preview.texts)
                    .enumerate()
                    .map(|(index, (entry, text))| EntryRow {
                        number: index + 1,
                        digits,
                        text,
                        missing: entry.missing,
                    })
                    .collect();
                let list = focused.then_some((&preview.find, &mut preview.list));
                render_rows(frame, area, &rows, digits, list, ctx);
            }
            Lines::Filters(filters) => {
                let rows: Vec<FilterRow<'_>> = filters
                    .iter()
                    .zip(&preview.texts)
                    .enumerate()
                    .map(|(index, (filter, text))| FilterRow {
                        number: index + 1,
                        digits,
                        text,
                        adds: filter.adds.as_ref().ok().copied(),
                    })
                    .collect();
                let list = focused.then_some((&preview.find, &mut preview.list));
                render_rows(frame, area, &rows, digits, list, ctx);
            }
        }
    }
}

/// The preview's `rows`: a list to move through with its quick-find and state when focused,
/// else its first rows.
fn render_rows<R: ListRow>(
    frame: &mut Frame<'_>,
    area: Rect,
    rows: &[R],
    digits: u16,
    focused: Option<(&QuickFind, &mut ListState)>,
    ctx: &ViewCtx<'_>,
) {
    let Some((find, state)) = focused else {
        render_first(frame.buffer_mut(), area, rows, digits, ctx);
        return;
    };
    let highlights = |row: usize| find.highlights(rows[row].search_text());
    let mut list = RichList::new(rows, ctx.theme, ctx.icons).focused(true);
    if let Some(shown) = find.matches() {
        list = list.view(shown).highlights(&highlights);
    }
    frame.render_stateful_widget(list, area, state);
}

/// The preview while the list has focus: the first entries from the top, the last line saying
/// how many more there are when they don't all fit.
fn render_first<R: ListRow>(
    buf: &mut Buffer,
    area: Rect,
    rows: &[R],
    digits: u16,
    ctx: &ViewCtx<'_>,
) {
    if area.width < 2 || area.height == 0 {
        return;
    }
    let room = usize::from(area.height);
    let shown = if rows.len() > room {
        room - 1
    } else {
        rows.len()
    };
    let context = RowContext {
        theme: ctx.theme,
        icons: ctx.icons,
        highlights: &[],
        art: None,
        cut_off: None,
    };
    let line = |y: u16| Rect::new(area.x + 1, y, area.width - 1, 1);
    for (row, y) in rows[..shown].iter().zip(area.y..) {
        row.render(line(y), buf, &context);
    }
    if shown < rows.len() {
        let more = format!("… {} more", fmt_count((rows.len() - shown) as u64));
        let at = line(area.bottom() - 1);
        let x = at.x.saturating_add(digits + 2).min(at.right());
        let text = Rect {
            x,
            width: at.right() - x,
            ..at
        };
        put(buf, text, &more, ctx.theme.style(StyleKey::ListSecondary));
    }
}

/// `lines` in `area`, from its second line, indented.
fn render_lines(buf: &mut Buffer, area: Rect, lines: &[(String, StyleKey)], ctx: &ViewCtx<'_>) {
    let x = area.x.saturating_add(2).min(area.right());
    for ((line, style), y) in lines.iter().zip(area.y.saturating_add(1)..area.bottom()) {
        let at = Rect::new(x, y, area.right() - x, 1);
        put(buf, at, line, ctx.theme.style(*style));
    }
}

/// What the foot of the list says when the playlists found at `from` were added: nothing for one
/// new playlist, where the cursor goes; else how many there were, and how many were new.
fn added_notice(from: &str, found: usize, new: usize) -> Option<String> {
    let listed = found - new.min(found);
    let playlists = |count: usize| count_noun(count as u64, "playlist", "playlists");
    match (found, new) {
        (0, _) => Some(format!("No playlists in {from}")),
        (1, 1) => None,
        (1, _) => Some(format!("{from} is already listed")),
        (_, 0) => Some(format!(
            "No new playlists in {from} ({listed} already listed)"
        )),
        _ if listed == 0 => Some(format!("Added {} from {from}", playlists(new))),
        _ => Some(format!(
            "Added {} from {from} ({listed} already listed)",
            playlists(new)
        )),
    }
}

/// A playlist's name as listed: for a file outside the playlist directory its file name, since
/// it's known by its file.
fn listed_name(info: &PlaylistInfo) -> String {
    match &info.file {
        Some(file) if info.elsewhere => file.file_name().map_or_else(
            || info.name.clone(),
            |name| name.to_string_lossy().into_owned(),
        ),
        _ => info.name.clone(),
    }
}

/// An entry as the preview shows it: `Baba O'Riley — The Who`.
fn text(entry: &PlaylistEntry) -> String {
    match &entry.artist {
        Some(artist) => format!("{} — {artist}", entry.title),
        None => entry.title.clone(),
    }
}

/// Moves `list`'s cursor for `action` among `len` rows, if it's a move; whether it was.
fn step(list: &mut ListState, action: Action, len: usize) -> bool {
    match action {
        Action::Up => list.up(len),
        Action::Down => list.down(len),
        Action::PageUp => list.page_up(),
        Action::PageDown => list.page_down(len),
        Action::Top => list.home(),
        Action::Bottom => list.end(len),
        _ => return false,
    }
    true
}

/// A key while typing a quick-find query into `find`, narrowing `list` of `rows`.
fn find_action(
    find: &mut QuickFind,
    list: &mut ListState,
    rows: &[Findable<'_>],
    action: Action,
) -> Handled {
    let shown = find.matches().map_or(rows.len(), <[usize]>::len);
    match action {
        Action::Submit => find.keep(),
        Action::Back => find.close(list),
        Action::Up => list.up(shown),
        Action::Down => list.down(shown),
        Action::ClearLine | Action::DeleteWord => {
            find.apply(action, rows, list);
        }
        _ => return Handled::Ignored,
    }
    Handled::Consumed
}

/// Whether `chord` is bound to `action` in `context`: the pane keys, which keep a quick-find's
/// narrowing and change pane while typing.
fn bound(chord: KeyChord, ctx: &ViewCtx<'_>, context: KeyContext, action: Action) -> bool {
    ctx.keymap
        .binding(context, action)
        .is_some_and(|binding| binding.keys.iter().any(|keys| keys[..] == [chord]))
}

/// A row as quick-find sees it.
struct Findable<'a>(&'a str);

impl ListRow for Findable<'_> {
    fn height(&self) -> u16 {
        1
    }

    fn render(&self, _: Rect, _: &mut Buffer, _: &RowContext<'_>) {}

    fn search_text(&self) -> &str {
        self.0
    }
}

fn findable(texts: &[String]) -> Vec<Findable<'_>> {
    texts.iter().map(|text| Findable(text)).collect()
}

/// A playlist in the list: its name, then what's in it.
struct PlaylistRow<'a> {
    info: &'a PlaylistInfo,
    name: &'a str,
    home: &'a Path,
    wall: SystemTime,
}

impl PlaylistRow<'_> {
    /// The second line, in `room` columns, and whether it's a problem: an outside playlist's
    /// folder, then a filter playlist's filters, its tracks (and how many are missing), length
    /// and when it changed.
    fn details(&self, icons: &Icons, room: usize) -> (String, bool) {
        let info = self.info;
        let (rest, problem) = if let Some(problem) = &info.problem {
            (format!("{} {problem}", icons.missing), true)
        } else {
            let mut tracks = count_noun(info.tracks as u64, "track", "tracks");
            if info.missing > 0 {
                let _ = write!(tracks, " ({} missing)", fmt_count(info.missing as u64));
            }
            let mut parts = Vec::new();
            if info.kind == PlaylistKind::Filter {
                parts.push(count_noun(info.filters as u64, "filter", "filters"));
            }
            parts.push(tracks);
            if !info.duration.is_zero() {
                parts.push(fmt_total(info.duration));
            }
            if let Some(modified) = info.modified {
                parts.push(format!(
                    "modified {}",
                    fmt_relative_time(modified, self.wall)
                ));
            }
            (parts.join(" · "), false)
        };
        let Some(file) = info.file.as_deref().filter(|_| info.elsewhere) else {
            return (rest, problem);
        };
        let folder = tilde(file.parent().unwrap_or(Path::new("/")), self.home);
        let fits = room.saturating_sub(width(&rest) + 3).max(FOLDER_MIN_WIDTH);
        (
            format!("{} · {rest}", ellipsize_path(&folder, fits)),
            problem,
        )
    }
}

impl ListRow for PlaylistRow<'_> {
    fn height(&self) -> u16 {
        2
    }

    fn render(&self, area: Rect, buf: &mut Buffer, context: &RowContext<'_>) {
        let theme = context.theme;
        let text = theme.style(StyleKey::Text);
        let mut x = area.x;
        if self.info.elsewhere {
            let mark = format!("{} ", context.icons.external);
            put(buf, Rect { height: 1, ..area }, &mark, text);
            x = x.saturating_add(text_width(&mark)).min(area.right());
        }
        put_found(
            buf,
            x,
            area.y,
            area.right(),
            self.name,
            text,
            context.highlights,
            theme.style(StyleKey::ListMatch),
        );
        if area.height < 2 {
            return;
        }
        let second = Rect {
            x: area.x.saturating_add(INDENT).min(area.right()),
            y: area.y + 1,
            width: area.width.saturating_sub(INDENT),
            height: 1,
        };
        let (details, problem) = self.details(context.icons, usize::from(second.width));
        let style = if problem {
            theme.style(StyleKey::TextError)
        } else {
            theme.style(StyleKey::ListSecondary)
        };
        put(buf, second, &details, style);
    }

    fn search_text(&self) -> &str {
        self.name
    }
}

/// An entry in the preview: its number, a mark if its file is missing, and its title and artist.
struct EntryRow<'a> {
    number: usize,
    /// The numbers' width.
    digits: u16,
    text: &'a str,
    missing: bool,
}

impl ListRow for EntryRow<'_> {
    fn height(&self) -> u16 {
        1
    }

    fn render(&self, area: Rect, buf: &mut Buffer, context: &RowContext<'_>) {
        let theme = context.theme;
        let secondary = theme.style(StyleKey::ListSecondary);
        let number = format!("{:>width$}", self.number, width = usize::from(self.digits));
        put(buf, area, &number, secondary);
        let mut x = area.x.saturating_add(self.digits + 2).min(area.right());
        let style = if self.missing {
            let mark = Rect {
                x,
                width: area.right() - x,
                ..area
            };
            put(
                buf,
                mark,
                context.icons.missing,
                theme.style(StyleKey::TextError),
            );
            x = x
                .saturating_add(text_width(context.icons.missing) + 1)
                .min(area.right());
            secondary
        } else {
            theme.style(StyleKey::Text)
        };
        put_found(
            buf,
            x,
            area.y,
            area.right(),
            self.text,
            style,
            context.highlights,
            theme.style(StyleKey::ListMatch),
        );
    }

    fn search_text(&self) -> &str {
        self.text
    }
}

/// A filter in the preview: its number, then the filter and the tracks it adds (`+1,204`), or a
/// mark and the filter dimmed when it doesn't parse.
struct FilterRow<'a> {
    number: usize,
    /// The numbers' width.
    digits: u16,
    text: &'a str,
    /// The tracks it adds after the lines above it; `None` when it doesn't parse.
    adds: Option<usize>,
}

impl ListRow for FilterRow<'_> {
    fn height(&self) -> u16 {
        1
    }

    fn render(&self, area: Rect, buf: &mut Buffer, context: &RowContext<'_>) {
        let theme = context.theme;
        let secondary = theme.style(StyleKey::ListSecondary);
        let number = format!("{:>width$}", self.number, width = usize::from(self.digits));
        put(buf, area, &number, secondary);
        let mut x = area.x.saturating_add(self.digits + 2).min(area.right());
        // A column is left after the count, as the pane's status does.
        let mut right = area.right().saturating_sub(1).max(x);
        let style = if let Some(adds) = self.adds {
            let count = format!("+{}", fmt_count(adds as u64));
            let count_width = text_width(&count);
            // The count goes when the filter wouldn't have room beside it.
            if right.saturating_sub(x) > count_width + 1 + text_width(self.text).min(12) {
                right -= count_width;
                put(
                    buf,
                    Rect {
                        x: right,
                        width: count_width,
                        ..area
                    },
                    &count,
                    secondary,
                );
                right -= 1;
            }
            theme.style(StyleKey::Text)
        } else {
            let mark = Rect {
                x,
                width: area.right() - x,
                ..area
            };
            put(
                buf,
                mark,
                context.icons.missing,
                theme.style(StyleKey::TextError),
            );
            x = x
                .saturating_add(text_width(context.icons.missing) + 1)
                .min(area.right());
            secondary
        };
        put_found(
            buf,
            x,
            area.y,
            right,
            self.text,
            style,
            context.highlights,
            theme.style(StyleKey::ListMatch),
        );
    }

    fn search_text(&self) -> &str {
        self.text
    }
}

fn text_width(text: &str) -> u16 {
    u16::try_from(width(text)).unwrap_or(u16::MAX)
}

/// Draws `text` on `area`'s first line, cut with an ellipsis.
fn put(buf: &mut Buffer, area: Rect, text: &str, style: Style) {
    let room = usize::from(area.width);
    if room == 0 || area.height == 0 {
        return;
    }
    buf.set_stringn(area.x, area.y, ellipsize_end(text, room), room, style);
}

impl PlaylistsView {
    /// The highlighted playlist, if it has line changes held.
    fn unsaved(&self) -> Option<PlaylistId> {
        self.selected()
            .filter(|info| info.unsaved)
            .map(|info| info.id)
    }

    /// After a key or the mouse: once the cursor has left a playlist with changes held, they're
    /// written (DESIGN.md §3.8 *When the file is written*).
    fn leaving(&self, before: Option<PlaylistId>, handled: Handled) -> Handled {
        match (before, &handled) {
            (Some(playlist), Handled::Consumed | Handled::Ignored)
                if self.selected().map(|info| info.id) != Some(playlist) =>
            {
                Handled::Intent(Intent::WriteHeld(playlist))
            }
            _ => handled,
        }
    }

    fn handle_action(&mut self, action: Action, ctx: &ViewCtx<'_>) -> Handled {
        self.refresh(ctx);
        self.notice = None;
        if self.dialog.is_some() {
            return self.handle_dialog(action);
        }
        if self.focus == Focus::Preview {
            self.refresh_preview(ctx);
            if self.preview.len() == 0 {
                self.leave_preview();
            }
        }
        match self.focus {
            Focus::List => self.handle_list(action, ctx),
            Focus::Preview => self.handle_preview(action),
        }
    }

    fn handle_key(&mut self, chord: KeyChord, ctx: &ViewCtx<'_>) -> Handled {
        self.refresh(ctx);
        if let Some(Dialog::Rename { dialog, .. }) = &mut self.dialog {
            dialog.key(chord);
            return Handled::Consumed;
        }
        match self.focus {
            Focus::List if self.find.is_typing() => {
                if bound(chord, ctx, KeyContext::Playlists, Action::FocusRight) {
                    self.find.keep();
                    self.focus_preview(ctx);
                } else {
                    let rows = findable(&self.names);
                    self.find.handle(chord, &rows, &mut self.list);
                }
                Handled::Consumed
            }
            Focus::Preview if self.preview.find.is_typing() => {
                if bound(chord, ctx, KeyContext::PlaylistPreview, Action::FocusLeft) {
                    self.leave_preview();
                } else {
                    let preview = &mut self.preview;
                    let rows = findable(&preview.texts);
                    preview.find.handle(chord, &rows, &mut preview.list);
                }
                Handled::Consumed
            }
            Focus::List | Focus::Preview => Handled::Ignored,
        }
    }

    fn handle_mouse(&mut self, mouse: Mouse, ctx: &ViewCtx<'_>) -> Handled {
        if self.dialog.is_some() {
            return Handled::Consumed;
        }
        let wheel = match mouse.kind {
            MouseKind::ScrollUp => Some(false),
            MouseKind::ScrollDown => Some(true),
            MouseKind::Press | MouseKind::DoubleClick => None,
            MouseKind::Drag | MouseKind::Release => return Handled::Ignored,
        };
        let double = mouse.kind == MouseKind::DoubleClick;
        let at = mouse.at;
        self.refresh(ctx);
        self.notice = None;
        if self.list.contains(at) {
            self.mouse_list(at, wheel, double, ctx)
        } else if self.preview_area.contains(at) {
            self.mouse_preview(at, wheel, double, ctx)
        } else {
            Handled::Ignored
        }
    }
}

impl Component for PlaylistsView {
    fn remember(&self, memory: &mut ViewMemory) {
        let playlists = &mut memory.playlists;
        playlists.preview = Some(self.previewing);
        // Not read yet this run: what it was recalled to.
        playlists.playlist = self
            .recalled
            .or_else(|| self.selected().map(|info| info.id));
    }

    fn recall(&mut self, memory: &ViewMemory) {
        let playlists = &memory.playlists;
        if let Some(preview) = playlists.preview {
            self.previewing = preview;
        }
        self.recalled = playlists.playlist;
    }

    fn context(&self) -> KeyContext {
        match &self.dialog {
            Some(Dialog::Rename { dialog, .. }) => return dialog.context(),
            Some(Dialog::Remove { dialog, .. }) => return dialog.context(),
            None => {}
        }
        match self.focus {
            Focus::List if self.find.is_typing() => KeyContext::QuickFindInput,
            Focus::List => KeyContext::Playlists,
            Focus::Preview if self.preview.find.is_typing() => KeyContext::QuickFindInput,
            Focus::Preview => KeyContext::PlaylistPreview,
        }
    }

    fn handle(&mut self, action: Action, ctx: &ViewCtx<'_>) -> Handled {
        self.refresh(ctx);
        let before = self.unsaved();
        let handled = self.handle_action(action, ctx);
        self.leaving(before, handled)
    }

    fn key(&mut self, chord: KeyChord, ctx: &ViewCtx<'_>) -> Handled {
        self.refresh(ctx);
        let before = self.unsaved();
        let handled = self.handle_key(chord, ctx);
        self.leaving(before, handled)
    }

    /// The list or the preview under the pointer takes it. A dialog takes none of it.
    fn mouse(&mut self, mouse: Mouse, ctx: &ViewCtx<'_>) -> Handled {
        self.refresh(ctx);
        let before = self.unsaved();
        let handled = self.handle_mouse(mouse, ctx);
        self.leaving(before, handled)
    }

    fn render(&mut self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        self.refresh(ctx);
        // What isn't drawn this time can't be clicked.
        self.list.hide();
        self.preview.list.hide();
        self.preview_area = Rect::default();
        if area.is_empty() {
            return;
        }
        if let Err(error) = &self.rows {
            let pane_frame = PaneFrame::new(
                vec![Pane::new("Playlists").focused(true)],
                ctx.ui.borders,
                ctx.theme,
            );
            frame.render_widget(&pane_frame, area);
            let lines = [(
                format!("Couldn't read the playlists: {error}"),
                StyleKey::TextError,
            )];
            render_lines(frame.buffer_mut(), pane_frame.inner(area)[0], &lines, ctx);
            return;
        }
        let narrow = area.width < PANES_MIN_WIDTH;
        let show_list = !narrow || self.focus == Focus::List;
        let show_preview = self.previewing
            && self.selected().is_some()
            && (!narrow || self.focus == Focus::Preview);
        if show_preview {
            self.refresh_preview(ctx);
        }
        let position = self.position();
        let query = self.find.label().unwrap_or_default();
        // Changes held for the playlist, not written yet, mark it.
        let title = self
            .selected()
            .map(|info| {
                if info.unsaved {
                    format!("{} ●", info.name)
                } else {
                    info.name.clone()
                }
            })
            .unwrap_or_default();
        let preview_status = self.preview.find.count().unwrap_or_else(|| {
            match (&self.preview.entries, self.selected()) {
                (Ok(Lines::Filters(filters)), Some(info)) => format!(
                    "{} · {}",
                    count_noun(filters.len() as u64, "filter", "filters"),
                    count_noun(info.tracks as u64, "track", "tracks")
                ),
                (Ok(lines), _) => count_noun(lines.len() as u64, "track", "tracks"),
                (Err(_), _) => String::new(),
            }
        });
        let preview_query = self.preview.find.label().unwrap_or_default();
        let mut panes = Vec::new();
        if show_list {
            panes.push(
                Pane::new("Playlists")
                    .status(Line::from(position))
                    .query(&query)
                    .focused(self.focus == Focus::List)
                    .width(Constraint::Fill(LIST_SHARE)),
            );
        }
        if show_preview {
            panes.push(
                Pane::new(&title)
                    .status(Line::from(preview_status))
                    .query(&preview_query)
                    .focused(self.focus == Focus::Preview)
                    .width(Constraint::Fill(PREVIEW_SHARE)),
            );
        }
        let pane_frame = PaneFrame::new(panes, ctx.ui.borders, ctx.theme);
        frame.render_widget(&pane_frame, area);
        let mut inner = pane_frame.inner(area).into_iter();
        if show_list && let Some(area) = inner.next() {
            self.render_list(frame, area, ctx);
        }
        if show_preview && let Some(area) = inner.next() {
            self.preview_area = area;
            self.render_preview(frame, area, ctx);
        }
        match &self.dialog {
            Some(Dialog::Rename { dialog, .. }) => dialog.render(frame, area, ctx),
            Some(Dialog::Remove { dialog, .. }) => dialog.render(frame, area, ctx),
            None => {}
        }
    }

    fn command(&mut self, command: ViewCommand) {
        match command {
            ViewCommand::PlaylistsAdded {
                from,
                playlists,
                new,
            } => {
                self.notice = added_notice(&tilde(&from, &self.home), playlists.len(), new);
                self.added = playlists.first().copied();
                // Read again when next drawn: a playlist in the directory is listed at once.
                self.version = None;
            }
            ViewCommand::ShowLine { playlist, index } => {
                self.added = Some(playlist);
                self.version = None;
                self.find = QuickFind::new();
                self.previewing = true;
                self.leave_preview();
                self.focus = Focus::Preview;
                self.show_line = Some((playlist, index));
            }
            _ => {}
        }
    }

    /// The help bar: `e edit` only in a filter playlist's preview, and `u undo` only with
    /// something to undo.
    fn help(&self, ctx: &ViewCtx<'_>) -> Vec<HelpItem> {
        let mut items = ctx.keymap.help_bar(self.context(), ctx.ui.keys);
        if !matches!(self.preview.entries, Ok(Lines::Filters(_))) {
            items.retain(|item| item.label != "edit");
        }
        if !self.selected().is_some_and(|info| info.undoable) {
            items.retain(|item| item.label != "undo");
        }
        items
    }

    fn status(&self, _ctx: &ViewCtx<'_>) -> Option<String> {
        let count = self.names.len();
        (count > 0).then(|| count_noun(count as u64, "playlist", "playlists"))
    }
}
