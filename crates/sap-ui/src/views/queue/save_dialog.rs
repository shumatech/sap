// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The save dialog (DESIGN.md §3.7): `w` saves the queue as a new playlist, or into one that's
//! listed, which asks first whether to replace its tracks or append to them.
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
//! Typing narrows the playlists to those whose name holds the text. A new playlist goes in the
//! playlist directory; if a file by its name is there already, listed or not, saving asks
//! whether to replace it or append to it, as picking a listed one does.

use std::path::{Path, PathBuf};

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use sap_core::model::{PlaylistId, PlaylistInfo, PlaylistKind};
use sap_core::playlist::valid_name;
use sap_core::text::{count_noun, ellipsize_end, fmt_count, fold, width};

use crate::component::ViewCtx;
use crate::intent::{SaveInto, SaveTo};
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

/// A playlist the queue can be saved into.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Existing {
    id: PlaylistId,
    name: String,
    tracks: usize,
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
    /// How many tracks are queued.
    queued: usize,
}

impl SaveDialog {
    /// The dialog for a queue of `queued` tracks, offering the playlists listed in `ctx` that
    /// can be written: M3Us with a file that could be read. A queue is tracks, not filters, so
    /// filter playlists aren't offered.
    pub(super) fn new(queued: usize, ctx: &ViewCtx<'_>) -> Self {
        let playlists: Vec<Existing> = ctx
            .playlists
            .list()
            .unwrap_or_default()
            .into_iter()
            .filter(|info| {
                info.kind == PlaylistKind::M3u && info.file.is_some() && info.problem.is_none()
            })
            .map(|info: PlaylistInfo| Existing {
                id: info.id,
                name: info.name,
                tracks: info.tracks,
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
            queued,
        };
        dialog.list.select(0, dialog.rows());
        dialog
    }

    /// Its title.
    pub(super) fn title(&self) -> String {
        match &self.update {
            Some(Update::Listed(index)) => format!("Update \"{}\"?", self.playlists[*index].name),
            Some(Update::File(path)) => format!("Update \"{}\"?", file_name(path)),
            None => "Save queue as playlist".to_owned(),
        }
    }

    /// Where its keys are looked up.
    pub(super) const fn context(&self) -> KeyContext {
        if self.update.is_some() {
            KeyContext::UpdatePlaylist
        } else {
            KeyContext::SavePlaylist
        }
    }

    /// The new playlist, then the playlists shown.
    fn rows(&self) -> usize {
        1 + self.shown.len()
    }

    /// The name typed, trimmed.
    fn name(&self) -> &str {
        self.field.value().trim()
    }

    /// Shows the playlists whose name holds the text, the cursor back on the new playlist.
    fn narrow(&mut self) {
        let text = fold(self.name());
        self.shown = (0..self.playlists.len())
            .filter(|&index| fold(&self.playlists[index].name).contains(&text))
            .collect();
        self.list = ListState::default();
        self.list.select(0, self.rows());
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
        if let Some(&index) = self
            .list
            .cursor()
            .checked_sub(1)
            .and_then(|at| self.shown.get(at))
        {
            self.update = Some(Update::Listed(index));
            return SaveAnswer::Open;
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
        if let Some(path) = ctx.playlists.file_named(name) {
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
        // The name, a rule, the rows, a gap (or the note), then the keys.
        let height = 2 + rows_shown + 1 + note + 1 + 2;
        let outer = centered(area, MIN_INNER_WIDTH + 2, height);
        frame.render_widget(&OverlayFrame::new(&title, ctx.theme), outer);
        let inner = OverlayFrame::inner(outer);
        if inner.height < 4 || inner.width < 4 {
            return;
        }
        let theme = ctx.theme;
        let buf = frame.buffer_mut();
        let label = "Name ▏";
        buf.set_string(
            inner.x + 1,
            inner.y,
            label,
            theme.style(StyleKey::FilterPromptFocused),
        );
        let rule = "─".repeat(usize::from(inner.width.saturating_sub(2)));
        buf.set_string(
            inner.x + 1,
            inner.y + 1,
            rule,
            theme.style(StyleKey::TextDim),
        );
        let list_area = Rect {
            y: inner.y + 2,
            height: rows_shown.min(inner.height - 2),
            ..inner
        };
        let name = self.name().to_owned();
        let rows: Vec<SaveRow<'_>> = std::iter::once(SaveRow::New(&name))
            .chain(
                self.shown
                    .iter()
                    .map(|&index| SaveRow::Existing(&self.playlists[index])),
            )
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
        let keys = format!(
            "{} save   {}{} pick existing   {} cancel",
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
        let field = Rect {
            x: inner.x + 1 + u16::try_from(width(label)).unwrap_or(0),
            y: inner.y,
            width: inner
                .width
                .saturating_sub(2 + u16::try_from(width(label)).unwrap_or(0)),
            height: 1,
        };
        frame.render_widget(self.field.widget(theme, ""), field);
        if !field.is_empty() {
            frame.set_cursor_position(self.field.cursor_position(field));
        }
    }

    /// The question once a playlist is picked: replace its tracks, or append to them. A file
    /// that isn't listed hasn't been read, so its count isn't known.
    fn render_update(&self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        let Some(update) = &self.update else {
            return;
        };
        let key = |action| key_label_in(ctx, KeyContext::UpdatePlaylist, action);
        let queued = count_noun(self.queued as u64, "queued track", "queued tracks");
        let (replace, append) = match update {
            Update::Listed(index) => {
                let tracks = self.playlists[*index].tracks;
                (
                    format!(
                        "Replace its {} with the {queued}",
                        count_noun(tracks as u64, "track", "tracks")
                    ),
                    format!(
                        "Append the {queued} ({} total)",
                        fmt_count((tracks + self.queued) as u64)
                    ),
                )
            }
            Update::File(_) => (
                format!("Replace what's in it with the {queued}"),
                format!("Append the {queued}"),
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

/// A row of the dialog's list.
enum SaveRow<'a> {
    /// `+ New playlist "Road Trip"`.
    New(&'a str),
    /// A playlist to update.
    Existing(&'a Existing),
}

impl ListRow for SaveRow<'_> {
    fn height(&self) -> u16 {
        1
    }

    fn render(&self, area: Rect, buf: &mut Buffer, context: &RowContext<'_>) {
        let theme = context.theme;
        match self {
            Self::New(name) => {
                let text = if name.is_empty() {
                    "+ New playlist".to_owned()
                } else {
                    format!("+ New playlist \"{name}\"")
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
            Self::Existing(playlist) => {
                let name = ellipsize_end(&playlist.name, NAME_WIDTH - 1);
                let x = area.x + 1;
                put(buf, area, x, area.y, &name, theme.style(StyleKey::Text));
                let count = format!(
                    "{:>9}   (replace / append)",
                    count_noun(playlist.tracks as u64, "track", "tracks")
                );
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
