// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The save dialog: `w` in the Queue saves the queue as a new playlist, or into an M3U that's
//! listed (DESIGN.md §3.7), and `w` in the Library saves the filter bar's filter to a new filter
//! playlist, or into one that's listed (§3.8). Saving into one asks first whether to replace what
//! it has or append to it.
//!
//! ```text
//! ┏ Save queue as playlist ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
//! ┃ Name ▏Road Trip█                                           ┃
//! ┃ ────────────────────────────────────────────────────────── ┃
//! ┃▌+ New playlist "Road Trip"                                 ┃
//! ┃  Road Trip Classics          38 tracks   (replace / append)┃
//! ┃                                                            ┃
//! ┃  ⏎ save   ↑↓ pick existing   Esc cancel                    ┃
//! ┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
//! ```
//!
//! Saving a filter shows it above the name (`Filter  genre=rock year=1970..1979`), and offers
//! only filter playlists, as the queue's offers only M3Us.
//!
//! Typing narrows the playlists to those whose name holds the text. A new playlist goes in the
//! playlist directory; if a file of its kind by its name is there already, listed or not,
//! saving asks whether to replace it or append to it, as picking a listed one does.

use std::path::{Path, PathBuf};

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use sap_core::model::{PlaylistId, PlaylistInfo, PlaylistKind};
use sap_core::playlist::valid_name;
use sap_core::text::{count_noun, ellipsize_end, fmt_count, fold, width};

use crate::component::ViewCtx;
use crate::intent::{LineEdit, SaveInto, SaveTo};
use crate::keymap::{Action, KeyChord, KeyContext};
use crate::screen::key_label_in;
use crate::theme::StyleKey;
use crate::widgets::{
    Edit, ListRow, ListState, OverlayFrame, RichList, RowContext, TextField, centered,
};

/// The dialog's inner width at least, as in the mockup.
const MIN_INNER_WIDTH: u16 = 60;

/// The most playlists shown at once; the rest scroll.
const MAX_ROWS: u16 = 8;

/// Columns for a playlist's name and the gap after it, before its count.
const NAME_WIDTH: usize = 28;

/// What's being saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Saving {
    /// The queue: how many tracks it has.
    Queue(usize),
    /// A Library filter, as typed.
    Filter(String),
}

impl Saving {
    /// The kind of playlist it's saved to.
    const fn kind(&self) -> PlaylistKind {
        match self {
            Self::Queue(_) => PlaylistKind::M3u,
            Self::Filter(_) => PlaylistKind::Filter,
        }
    }
}

/// A playlist it can be saved into.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Existing {
    id: PlaylistId,
    name: String,
    /// Its tracks, or a filter playlist's filters.
    count: usize,
    /// Whether its file is in the playlist directory, where a new playlist would go.
    in_dir: bool,
}

/// What the replace-or-append question is about.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Update {
    /// A listed playlist, by its index in the dialog's playlists.
    Listed(usize),
    /// A file in the playlist directory that isn't listed.
    File(PathBuf),
}

/// A row of the dialog's list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    /// Save over the line being edited.
    Line,
    /// A new playlist by the name typed.
    New,
    /// A playlist, by its index in the dialog's playlists.
    Existing(usize),
}

/// What a key did to the dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum SaveAnswer {
    /// It's still open.
    Open,
    /// It closed without saving.
    Cancelled,
    /// Save the queue there; it closed.
    Save(SaveTo),
}

/// The open save dialog.
#[derive(Debug)]
pub(super) struct SaveDialog {
    field: TextField,
    playlists: Vec<Existing>,
    /// The playlists shown, as indices into `playlists`: those whose name holds the text.
    shown: Vec<usize>,
    /// Row 0 is the new playlist, then the shown playlists.
    list: ListState,
    /// Why the name won't do, until it's edited.
    note: Option<String>,
    /// What's being saved into, while asking whether to replace or append.
    update: Option<Update>,
    saving: Saving,
    /// The filter playlist's line being edited, which the first row saves over.
    line: Option<LineEdit>,
}

impl SaveDialog {
    /// The dialog for `saving`, offering the playlists listed in `ctx` that it can be written
    /// into: those of its kind with a file that could be read. A queue is tracks, not filters,
    /// so it's offered M3Us only, and a filter filter playlists only.
    pub(super) fn new(saving: Saving, ctx: &ViewCtx<'_>) -> Self {
        let kind = saving.kind();
        let playlists: Vec<Existing> = ctx
            .playlists
            .list()
            .unwrap_or_default()
            .into_iter()
            .filter(|info| info.kind == kind && info.file.is_some() && info.problem.is_none())
            .map(|info: PlaylistInfo| Existing {
                id: info.id,
                name: info.name,
                count: match kind {
                    PlaylistKind::M3u => info.tracks,
                    PlaylistKind::Filter => info.filters,
                },
                in_dir: !info.elsewhere,
            })
            .collect();
        let mut dialog = Self {
            field: TextField::new(),
            shown: (0..playlists.len()).collect(),
            playlists,
            list: ListState::default(),
            note: None,
            update: None,
            saving,
            line: None,
        };
        dialog.list.select(0, dialog.rows());
        dialog
    }

    /// The dialog for a filter while `line` is being edited: its first row, picked, saves over
    /// the line, and a new playlist is offered once a name is typed.
    pub(super) fn over_line(filter: String, line: LineEdit, ctx: &ViewCtx<'_>) -> Self {
        let mut dialog = Self::new(Saving::Filter(filter), ctx);
        dialog.line = Some(line);
        dialog.list = ListState::default();
        dialog.list.select(0, dialog.rows());
        dialog
    }

    /// Its title.
    pub(super) fn title(&self) -> String {
        match (&self.update, &self.saving) {
            (Some(Update::Listed(index)), _) => {
                format!("Update \"{}\"?", self.playlists[*index].name)
            }
            (Some(Update::File(path)), _) => format!("Update \"{}\"?", file_name(path)),
            (None, Saving::Queue(_)) => "Save queue as playlist".to_owned(),
            (None, Saving::Filter(_)) => "Save filter as playlist".to_owned(),
        }
    }

    /// What it saves.
    pub(super) const fn saving(&self) -> &Saving {
        &self.saving
    }

    /// Where its keys are looked up.
    pub(super) const fn context(&self) -> KeyContext {
        if self.update.is_some() {
            KeyContext::UpdatePlaylist
        } else {
            KeyContext::SavePlaylist
        }
    }

    /// The rows: the line being edited, the new playlist (once a name is typed, while a line
    /// is), then the playlists shown.
    fn row_list(&self) -> Vec<Row> {
        let line = self.line.is_some().then_some(Row::Line);
        let new = (self.line.is_none() || !self.name().is_empty()).then_some(Row::New);
        line.into_iter()
            .chain(new)
            .chain(self.shown.iter().map(|&index| Row::Existing(index)))
            .collect()
    }

    fn rows(&self) -> usize {
        self.row_list().len()
    }

    /// The name typed, trimmed.
    fn name(&self) -> &str {
        self.field.value().trim()
    }

    /// Shows the playlists whose name holds the text, the cursor back on the new playlist (or
    /// the line being edited, until a name is typed).
    fn narrow(&mut self) {
        let text = fold(self.name());
        self.shown = (0..self.playlists.len())
            .filter(|&index| fold(&self.playlists[index].name).contains(&text))
            .collect();
        let rows = self.row_list();
        let at = rows.iter().position(|&row| row == Row::New).unwrap_or(0);
        self.list = ListState::default();
        self.list.select(at, rows.len());
        self.note = None;
    }

    /// A key no binding took: typing into the name.
    pub(super) fn key(&mut self, chord: KeyChord) {
        if self.update.is_none() && self.field.handle(chord) == Edit::Changed {
            self.narrow();
        }
    }

    /// An action, in the dialog's context; `ctx` says what's in the playlist directory.
    pub(super) fn handle(&mut self, action: Action, ctx: &ViewCtx<'_>) -> SaveAnswer {
        if let Some(update) = &self.update {
            let append = match action {
                Action::Replace => false,
                Action::Append => true,
                Action::Cancel | Action::Back => {
                    self.update = None;
                    return SaveAnswer::Open;
                }
                _ => return SaveAnswer::Open,
            };
            let into = match update {
                Update::Listed(index) => SaveInto::Playlist(self.playlists[*index].id),
                Update::File(path) => SaveInto::File(path.clone()),
            };
            return SaveAnswer::Save(SaveTo::Update { into, append });
        }
        let rows = self.rows();
        match action {
            Action::Up => self.list.up(rows),
            Action::Down => self.list.down(rows),
            Action::Back | Action::Cancel => return SaveAnswer::Cancelled,
            Action::Submit => return self.submit(ctx),
            _ => {
                if self.field.apply(action) == Edit::Changed {
                    self.narrow();
                }
            }
        }
        SaveAnswer::Open
    }

    /// `⏎`: asks how to update the playlist picked, or saves a new one by the name typed if it
    /// can be one. A playlist file by that name already in the playlist directory, listed or
    /// not, is asked about the same way.
    fn submit(&mut self, ctx: &ViewCtx<'_>) -> SaveAnswer {
        match self.row_list().get(self.list.cursor()) {
            Some(Row::Line) => {
                if let Some(line) = &self.line {
                    return SaveAnswer::Save(SaveTo::Line(line.clone()));
                }
            }
            Some(&Row::Existing(index)) => {
                self.update = Some(Update::Listed(index));
                return SaveAnswer::Open;
            }
            Some(Row::New) | None => {}
        }
        let typed = self.name().to_owned();
        let Some(name) = valid_name(&typed) else {
            self.note = Some(if typed.is_empty() {
                "Type a name for the new playlist".to_owned()
            } else {
                format!("\"{typed}\" can't be a playlist name")
            });
            return SaveAnswer::Open;
        };
        let listed = self
            .playlists
            .iter()
            .position(|playlist| playlist.in_dir && playlist.name == name);
        if let Some(index) = listed {
            self.update = Some(Update::Listed(index));
            return SaveAnswer::Open;
        }
        if let Some(path) = ctx.playlists.file_named(name, self.saving.kind()) {
            self.update = Some(Update::File(path));
            return SaveAnswer::Open;
        }
        SaveAnswer::Save(SaveTo::New(name.to_owned()))
    }

    /// Draws it centered over `area`.
    pub(super) fn render(&mut self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        if self.update.is_some() {
            self.render_update(frame, area, ctx);
            return;
        }
        let title = self.title();
        let rows_shown = u16::try_from(self.rows())
            .unwrap_or(u16::MAX)
            .min(MAX_ROWS + 1);
        let note = u16::from(self.note.is_some());
        let filter = match &self.saving {
            Saving::Filter(filter) => Some(filter.as_str()),
            Saving::Queue(_) => None,
        };
        let top = u16::from(filter.is_some());
        // The filter, the name, a rule, the rows, a gap (or the note), then the keys.
        let height = top + 2 + rows_shown + 1 + note + 1 + 2;
        let outer = centered(area, MIN_INNER_WIDTH + 2, height);
        frame.render_widget(&OverlayFrame::new(&title, ctx.theme), outer);
        let inner = OverlayFrame::inner(outer);
        if inner.height < 4 + top || inner.width < 4 {
            return;
        }
        let theme = ctx.theme;
        let name_y = inner.y + top;
        render_head(frame.buffer_mut(), inner, filter, ctx);
        let list_area = Rect {
            y: name_y + 2,
            height: rows_shown.min(inner.height - 2 - top),
            ..inner
        };
        let name = self.name().to_owned();
        let kind = self.saving.kind();
        let over = self
            .line
            .as_ref()
            .map(|line| format!("↺ Save over line {} of \"{}\"", line.number, line.name));
        let rows: Vec<SaveRow<'_>> = self
            .row_list()
            .into_iter()
            .map(|row| match row {
                Row::Line => SaveRow::Line(over.as_deref().unwrap_or_default()),
                Row::New => SaveRow::New(&name, kind),
                Row::Existing(index) => SaveRow::Existing(&self.playlists[index], kind),
            })
            .collect();
        frame.render_stateful_widget(
            RichList::new(&rows, theme, ctx.icons).focused(true),
            list_area,
            &mut self.list,
        );
        let buf = frame.buffer_mut();
        let mut y = list_area.bottom();
        if let Some(note) = &self.note
            && y < inner.bottom()
        {
            put(
                buf,
                inner,
                inner.x + 2,
                y,
                note,
                theme.style(StyleKey::TextError),
            );
            y += 1;
        }
        let pick = if self.line.is_some() {
            "pick   type a name for a new one"
        } else {
            "pick existing"
        };
        let keys = format!(
            "{} save   {}{} {pick}   {} cancel",
            key_label_in(ctx, KeyContext::SavePlaylist, Action::Submit),
            key_label_in(ctx, KeyContext::SavePlaylist, Action::Up),
            key_label_in(ctx, KeyContext::SavePlaylist, Action::Down),
            key_label_in(ctx, KeyContext::SavePlaylist, Action::Back),
        );
        let keys_y = (y + 1).min(inner.bottom().saturating_sub(1));
        put(
            buf,
            inner,
            inner.x + 2,
            keys_y,
            &keys,
            theme.style(StyleKey::Text),
        );
        let label = u16::try_from(width(NAME_LABEL)).unwrap_or(0);
        let field = Rect {
            x: inner.x + 1 + label,
            y: name_y,
            width: inner.width.saturating_sub(2 + label),
            height: 1,
        };
        frame.render_widget(self.field.widget(theme, ""), field);
        if !field.is_empty() {
            frame.set_cursor_position(self.field.cursor_position(field));
        }
    }

    /// The question once a playlist is picked: replace what it has, or append to it. A file
    /// that isn't listed hasn't been read, so its count isn't known.
    fn render_update(&self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        let Some(update) = &self.update else {
            return;
        };
        let key = |action| key_label_in(ctx, KeyContext::UpdatePlaylist, action);
        let listed = match update {
            Update::Listed(index) => Some(self.playlists[*index].count),
            Update::File(_) => None,
        };
        let (replace, append) = match (&self.saving, listed) {
            (Saving::Queue(queued), Some(tracks)) => {
                let what = count_noun(*queued as u64, "queued track", "queued tracks");
                (
                    format!(
                        "Replace its {} with the {what}",
                        count_noun(tracks as u64, "track", "tracks")
                    ),
                    format!(
                        "Append the {what} ({} total)",
                        fmt_count((tracks + queued) as u64)
                    ),
                )
            }
            (Saving::Queue(queued), None) => {
                let what = count_noun(*queued as u64, "queued track", "queued tracks");
                (
                    format!("Replace what's in it with the {what}"),
                    format!("Append the {what}"),
                )
            }
            (Saving::Filter(_), Some(filters)) => (
                format!(
                    "Replace its {} with this one",
                    count_noun(filters as u64, "filter", "filters")
                ),
                format!("Append this filter as the {}", ordinal(filters + 1)),
            ),
            (Saving::Filter(_), None) => (
                "Replace what's in it with this filter".to_owned(),
                "Append this filter".to_owned(),
            ),
        };
        let entries = [
            (key(Action::Replace), replace),
            (key(Action::Append), append),
            (key(Action::Cancel), "Cancel".to_owned()),
        ];
        let key_width = entries.iter().map(|(key, _)| width(key)).max().unwrap_or(0);
        let title = self.title();
        let outer = centered(area, MIN_INNER_WIDTH + 2, 2 + 1 + 3);
        frame.render_widget(&OverlayFrame::new(&title, ctx.theme), outer);
        let inner = OverlayFrame::inner(outer);
        let buf = frame.buffer_mut();
        let theme = ctx.theme;
        for ((key, about), y) in entries.iter().zip(inner.y + 1..inner.bottom()) {
            let x = inner.x + 2;
            put(buf, inner, x, y, key, theme.style(StyleKey::HelpKey));
            let about_x = x + u16::try_from(key_width + 2).unwrap_or(0);
            put(buf, inner, about_x, y, about, theme.style(StyleKey::Text));
        }
    }
}

/// The name field's label.
const NAME_LABEL: &str = "Name ▏";

/// The dialog's first lines in `inner`: the `filter` being saved, if it's one, then the name's
/// label (the field is drawn over the rest of its line) and a rule.
fn render_head(buf: &mut Buffer, inner: Rect, filter: Option<&str>, ctx: &ViewCtx<'_>) {
    let theme = ctx.theme;
    let x = inner.x + 1;
    let mut y = inner.y;
    if let Some(filter) = filter {
        let label = "Filter  ";
        buf.set_string(x, y, label, theme.style(StyleKey::TextDim));
        let text_x = x + u16::try_from(width(label)).unwrap_or(0);
        put(buf, inner, text_x, y, filter, theme.style(StyleKey::Text));
        y += 1;
    }
    buf.set_string(x, y, NAME_LABEL, theme.style(StyleKey::FilterPromptFocused));
    let rule = "─".repeat(usize::from(inner.width.saturating_sub(2)));
    buf.set_string(x, y + 1, rule, theme.style(StyleKey::TextDim));
}

/// `5th`, `21st`: `number` as an ordinal.
fn ordinal(number: usize) -> String {
    let suffix = match (number % 10, number % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{}{suffix}", fmt_count(number as u64))
}

/// A row of the dialog's list, for a playlist of the kind given.
enum SaveRow<'a> {
    /// `↺ Save over line 1 of "Seventies Rock"`.
    Line(&'a str),
    /// `+ New playlist "Road Trip"`, or `+ New filter playlist "Seventies"`.
    New(&'a str, PlaylistKind),
    /// A playlist to update.
    Existing(&'a Existing, PlaylistKind),
}

impl ListRow for SaveRow<'_> {
    fn height(&self) -> u16 {
        1
    }

    fn render(&self, area: Rect, buf: &mut Buffer, context: &RowContext<'_>) {
        let theme = context.theme;
        match self {
            Self::Line(text) => {
                put(buf, area, area.x, area.y, text, theme.style(StyleKey::Text));
            }
            Self::New(name, kind) => {
                let new = match kind {
                    PlaylistKind::M3u => "+ New playlist",
                    PlaylistKind::Filter => "+ New filter playlist",
                };
                let text = if name.is_empty() {
                    new.to_owned()
                } else {
                    format!("{new} \"{name}\"")
                };
                put(
                    buf,
                    area,
                    area.x,
                    area.y,
                    &text,
                    theme.style(StyleKey::Text),
                );
            }
            Self::Existing(playlist, kind) => {
                let name = ellipsize_end(&playlist.name, NAME_WIDTH - 1);
                let x = area.x + 1;
                put(buf, area, x, area.y, &name, theme.style(StyleKey::Text));
                let count = match kind {
                    PlaylistKind::M3u => count_noun(playlist.count as u64, "track", "tracks"),
                    PlaylistKind::Filter => count_noun(playlist.count as u64, "filter", "filters"),
                };
                let count = format!("{count:>9}   (replace / append)");
                let count_x = x + u16::try_from(NAME_WIDTH).unwrap_or(0);
                put(
                    buf,
                    area,
                    count_x,
                    area.y,
                    &count,
                    theme.style(StyleKey::ListSecondary),
                );
            }
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Draws `text` at (`x`, `y`), cut with an ellipsis at `area`'s right edge.
fn put(buf: &mut Buffer, area: Rect, x: u16, y: u16, text: &str, style: Style) {
    let room = usize::from(area.right().saturating_sub(x));
    if room == 0 || y >= area.bottom() {
        return;
    }
    buf.set_stringn(x, y, ellipsize_end(text, room), room, style);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinals() {
        let ordinals: Vec<String> = [1, 2, 3, 4, 11, 12, 13, 21, 22, 103, 111, 1_001]
            .into_iter()
            .map(ordinal)
            .collect();
        assert_eq!(
            ordinals,
            [
                "1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "22nd", "103rd",
                "111th", "1,001st"
            ]
        );
    }
}
