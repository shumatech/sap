// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Sources mode (DESIGN.md §3.9): where the library's tracks come from, in priority order.
//!
//! ```text
//! ┏ Sources ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
//! ┃▌~/Music                                                                                     ┃
//! ┃▌    Folder · 212 artists · 540 albums · 6,321 tracks · 182 GB · scanned 2 days ago          ┃
//! ┃ NAS Classical   /mnt/nas/music/…/Deutsche Grammophon Complete Edition                       ┃
//! ┃     Folder · ↻ scanning  1,840 / ~4,800 files  ━━━━━━━━━━················  38%              ┃
//! ┃ + Add source…                                                                               ┃
//! ┃     Add a music folder                                                                      ┃
//! ┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━ 1/3 · listed in priority order ━┛
//! ```
//!
//! The rows are read again when [`ViewCtx::library_version`] changes, the cursor staying on its
//! source, or going to a source just added. A scan's progress comes from [`ViewCtx::scans`]. Removing a source asks first,
//! renaming prompts for the name, and a folder that holds sources asks before merging them; a
//! source added that the library refused says why at the foot of the pane until the next key.

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::Widget as _;
use sap_core::model::{SourceId, SourceRow, SourceStatus};
use sap_core::text::{
    count_noun, ellipsize_end, ellipsize_path, fmt_bytes, fmt_count, fmt_relative_time, width,
};

use super::picker::{Places, tilde};
use crate::component::{Component, Handled, Scan, ViewCommand, ViewCtx};
use crate::intent::{Intent, PickerPurpose, PickerRequest};
use crate::keymap::{Action, KeyChord, KeyContext};
use crate::memory::ViewMemory;
use crate::mouse::Mouse;
use crate::theme::StyleKey;
use crate::widgets::{
    Answer, ConfirmDialog, ListClick, ListRow, ListState, Pane, PaneFrame, ProgressBar,
    PromptDialog, RichList, RowContext,
};

/// How far the second line is indented.
const INDENT: u16 = 4;

/// The scan bar's width in a row.
const SCAN_BAR: u16 = 20;

/// Columns between a custom name and its location.
const NAME_GAP: &str = "   ";

/// One entry of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    /// A source.
    Source(SourceRow),
    /// `+ Add source…`.
    Add,
    /// `+ Add ~/Music`, on first run.
    AddMusic(PathBuf),
}

/// A dialog open over the list.
#[derive(Debug)]
enum Dialog {
    /// Remove this source?
    Remove {
        dialog: ConfirmDialog,
        source: SourceId,
    },
    /// This source's new name.
    Rename {
        dialog: PromptDialog,
        source: SourceId,
    },
    /// Add this folder, merging the sources in it?
    Merge {
        dialog: ConfirmDialog,
        path: PathBuf,
    },
}

/// The Sources view.
#[derive(Debug)]
pub struct SourcesView {
    places: Places,
    rows: Result<Vec<SourceRow>, String>,
    list: ListState,
    /// The library version the rows were read at.
    version: Option<u64>,
    dialog: Option<Dialog>,
    /// Why a folder wasn't added, until the next key.
    notice: Option<String>,
    /// A source just added, for the cursor to go to once it's listed.
    added: Option<SourceId>,
    /// The source the last run left selected, for the first read only.
    recalled: Option<SourceId>,
}

impl SourcesView {
    /// The view, with the music folder to offer on first run.
    #[must_use]
    pub fn new(places: Places) -> Self {
        Self {
            places,
            rows: Ok(Vec::new()),
            list: ListState::default(),
            version: None,
            dialog: None,
            notice: None,
            added: None,
            recalled: None,
        }
    }

    /// The dialog's title, while one is open.
    #[must_use]
    pub fn dialog(&self) -> Option<&str> {
        self.dialog.as_ref().map(|dialog| match dialog {
            Dialog::Remove { dialog, .. } | Dialog::Merge { dialog, .. } => dialog.title(),
            Dialog::Rename { dialog, .. } => dialog.title(),
        })
    }

    /// The notice at the foot of the pane, if there is one.
    #[must_use]
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// A source as the dialogs name it: its name, or its location with `~`.
    fn named(&self, row: &SourceRow) -> String {
        if row.name == row.location {
            tilde(Path::new(&row.location), &self.places.home)
        } else {
            row.name.clone()
        }
    }

    fn selected_row(&self) -> Option<SourceRow> {
        match self.selected()? {
            Entry::Source(row) => Some(row),
            _ => None,
        }
    }

    /// `d`: asks before removing the highlighted source.
    fn ask_remove(&mut self) {
        let Some(row) = self.selected_row() else {
            return;
        };
        let lines = vec![
            format!(
                "Remove {} ({}) from sources?",
                self.named(&row),
                count_noun(row.track_count, "track", "tracks")
            ),
            "Its tracks leave the library; copies on other sources".to_owned(),
            "take their place. Files on disk are not touched.".to_owned(),
        ];
        self.dialog = Some(Dialog::Remove {
            dialog: ConfirmDialog::new("Remove source?", lines, "remove"),
            source: row.id,
        });
    }

    /// `n`: prompts for the highlighted source's name.
    fn ask_rename(&mut self) {
        let Some(row) = self.selected_row() else {
            return;
        };
        self.dialog = Some(Dialog::Rename {
            dialog: PromptDialog::new(
                "Rename source",
                "Name",
                row.name,
                "An empty name goes back to the location.",
                "rename",
            ),
            source: row.id,
        });
    }

    /// `Alt-↑` `Alt-↓`: the highlighted source one place up or down in priority. The list moves
    /// at once; the library follows.
    fn move_source(&mut self, up: bool) -> Option<Intent> {
        let at = self.list.cursor();
        let rows = self.rows.as_mut().ok()?;
        if at >= rows.len() {
            return None;
        }
        let to = if up { at.checked_sub(1)? } else { at + 1 };
        if to >= rows.len() {
            return None;
        }
        rows.swap(at, to);
        let order = rows.iter().map(|row| row.id).collect();
        let len = self.entries().len();
        self.list.select(to, len);
        Some(Intent::ReorderSources(order))
    }

    /// A key while a dialog is open: its answer closes it.
    fn handle_dialog(&mut self, action: Action) -> Handled {
        let Some(dialog) = &mut self.dialog else {
            return Handled::Ignored;
        };
        let (answer, intent) = match dialog {
            Dialog::Remove { dialog, source } => {
                let answer = dialog.handle(action);
                (answer, Intent::RemoveSource(*source))
            }
            Dialog::Merge { dialog, path } => {
                let answer = dialog.handle(action);
                let intent = Intent::AddSource {
                    path: path.clone(),
                    merge: true,
                };
                (answer, intent)
            }
            Dialog::Rename { dialog, source } => {
                let answer = dialog.handle(action);
                let name = match &answer {
                    Answer::Yes(name) => name.clone(),
                    _ => String::new(),
                };
                (answer, Intent::RenameSource(*source, name))
            }
        };
        match answer {
            Answer::Open => Handled::Consumed,
            Answer::No => {
                self.dialog = None;
                Handled::Consumed
            }
            Answer::Yes(_) => {
                self.dialog = None;
                Handled::Intent(intent)
            }
        }
    }

    /// The sources, read again if the library changed, the cursor staying on its source or
    /// going to the one just added.
    fn refresh(&mut self, ctx: &ViewCtx<'_>) {
        if self.version == Some(ctx.library_version) {
            return;
        }
        self.version = Some(ctx.library_version);
        let selected = self.recalled.take().or_else(|| self.selected_source());
        let at = self.list.cursor();
        self.rows = ctx.library.sources().map_err(|error| error.to_string());
        let entries = self.entries();
        let position = |id: SourceId| {
            entries
                .iter()
                .position(|entry| matches!(entry, Entry::Source(row) if row.id == id))
        };
        let added = self.added.and_then(position);
        if added.is_some() {
            self.added = None;
        }
        let cursor = added.or_else(|| selected.and_then(position)).unwrap_or(at);
        self.list.select(cursor, entries.len());
    }

    fn sources(&self) -> &[SourceRow] {
        self.rows.as_deref().unwrap_or_default()
    }

    /// The sources, then `+ Add source…`, then on first run the music folder to add.
    fn entries(&self) -> Vec<Entry> {
        let sources = self.sources();
        let mut entries: Vec<Entry> = sources.iter().cloned().map(Entry::Source).collect();
        entries.push(Entry::Add);
        if sources.is_empty()
            && let Some(music) = &self.places.music
        {
            entries.push(Entry::AddMusic(music.clone()));
        }
        entries
    }

    fn selected(&self) -> Option<Entry> {
        self.entries().into_iter().nth(self.list.cursor())
    }

    fn selected_source(&self) -> Option<SourceId> {
        match self.selected() {
            Some(Entry::Source(row)) => Some(row.id),
            _ => None,
        }
    }

    /// The picker, to add a folder.
    const fn add() -> Intent {
        Intent::OpenPicker(PickerRequest {
            purpose: PickerPurpose::AddSource,
            start: None,
        })
    }

    /// `⏎`: a source opens the Library filtered to it; the add entries add.
    fn activate(&self) -> Option<Intent> {
        Some(match self.selected()? {
            Entry::Source(row) => Intent::Browse(format!("source=\"{}\"", row.location)),
            Entry::Add => Self::add(),
            Entry::AddMusic(path) => Intent::Picked {
                purpose: PickerPurpose::AddSource,
                path,
            },
        })
    }
}

/// An entry as a row, with what it needs to draw.
struct Row<'a> {
    entry: &'a Entry,
    scan: Option<&'a Scan>,
    home: &'a Path,
    ctx: &'a ViewCtx<'a>,
    first_run: bool,
}

impl Row<'_> {
    /// The source's kind as shown: `Folder`.
    fn kind(row: &SourceRow) -> String {
        let mut kind = row.kind.clone();
        if let Some(first) = kind.get(..1) {
            let upper = first.to_uppercase();
            kind.replace_range(..1, &upper);
        }
        kind
    }

    /// The second line of a source that isn't being scanned, in `room` columns: its counts, or
    /// why it can't be read; and whether it's an error. Counts that don't fit go, the artists and
    /// albums first, then the size.
    fn details(&self, row: &SourceRow, room: usize) -> (String, bool) {
        let kind = Self::kind(row);
        let icons = self.ctx.icons;
        match row.status {
            SourceStatus::Missing => (
                format!(
                    "{kind} · {} not found — r to retry, d to remove ({} kept until removed)",
                    icons.missing,
                    count_noun(row.track_count, "track", "tracks")
                ),
                true,
            ),
            SourceStatus::Error => (
                format!(
                    "{kind} · {} the last scan failed — r to retry",
                    icons.missing
                ),
                true,
            ),
            SourceStatus::Scanning => (
                format!("{kind} · {} waiting to scan", icons.scanning),
                false,
            ),
            SourceStatus::Ok => {
                let line = |artists: bool, size: bool| {
                    let mut parts = vec![kind.clone()];
                    if artists && row.track_count > 0 {
                        parts.push(count_noun(row.artist_count, "artist", "artists"));
                        parts.push(count_noun(row.album_count, "album", "albums"));
                    }
                    parts.push(count_noun(row.track_count, "track", "tracks"));
                    if row.hidden_count > 0 {
                        parts.push(format!(
                            "{} hidden as lower-quality copies",
                            fmt_count(row.hidden_count)
                        ));
                    }
                    if size && row.size > 0 {
                        parts.push(fmt_bytes(row.size));
                    }
                    parts.push(row.last_scan.map_or_else(
                        || "not scanned yet".to_owned(),
                        |at| format!("scanned {}", fmt_relative_time(at, self.ctx.wall)),
                    ));
                    parts.join(" · ")
                };
                let fits = [line(true, true), line(false, true), line(false, false)]
                    .into_iter()
                    .find(|line| width(line) <= room);
                (fits.unwrap_or_else(|| line(false, false)), false)
            }
        }
    }

    /// The second line of a source being scanned: how far, then a bar and the percentage when
    /// the total is known and there's room.
    fn render_scan(&self, area: Rect, buf: &mut Buffer, row: &SourceRow, scan: &Scan) {
        let theme = self.ctx.theme;
        let secondary = theme.style(StyleKey::ListSecondary);
        let counts = if scan.total > 0 {
            format!(
                "{} / ~{} files",
                fmt_count(scan.read as u64),
                fmt_count(scan.total as u64)
            )
        } else {
            format!("{} files", fmt_count(scan.read as u64))
        };
        let text = format!(
            "{} · {} scanning  {counts}",
            Self::kind(row),
            self.ctx.icons.scanning
        );
        put(buf, area, &text, secondary);
        let Some(ratio) = scan.ratio() else {
            return;
        };
        let x = area.x + text_width(&text) + 2;
        let percent = format!("{}%", (ratio.clamp(0.0, 1.0) * 100.0).round());
        if x + SCAN_BAR + 2 + text_width(&percent) <= area.right() {
            ProgressBar::new(ratio, self.ctx.ui.progress, theme)
                .render(Rect::new(x, area.y, SCAN_BAR, 1), buf);
            buf.set_string(x + SCAN_BAR + 2, area.y, percent, secondary);
        }
    }
}

impl ListRow for Row<'_> {
    fn height(&self) -> u16 {
        2
    }

    fn render(&self, area: Rect, buf: &mut Buffer, context: &RowContext<'_>) {
        let theme = context.theme;
        let text = theme.style(StyleKey::Text);
        let secondary = theme.style(StyleKey::ListSecondary);
        let first = Rect { height: 1, ..area };
        let second = Rect {
            x: area.x.saturating_add(INDENT),
            y: area.y + 1,
            width: area.width.saturating_sub(INDENT),
            height: 1,
        };
        match self.entry {
            Entry::Source(row) => {
                let location = tilde(Path::new(&row.location), self.home);
                if row.name == row.location {
                    put(buf, first, &location, text);
                } else {
                    put(buf, first, &row.name, text);
                    let x = text_width(&row.name) + text_width(NAME_GAP);
                    let room = usize::from(first.width.saturating_sub(x));
                    if room > 0 {
                        let rest = Rect {
                            x: first.x + x,
                            width: first.width - x,
                            ..first
                        };
                        put(buf, rest, &ellipsize_path(&location, room), secondary);
                    }
                }
                if area.height < 2 {
                    return;
                }
                if let Some(scan) = self.scan {
                    self.render_scan(second, buf, row, scan);
                } else {
                    let (details, error) = self.details(row, usize::from(second.width));
                    let style = if error {
                        theme.style(StyleKey::TextError)
                    } else {
                        secondary
                    };
                    put(buf, second, &details, style);
                }
            }
            Entry::Add => {
                put(buf, first, "+ Add source…", text);
                let hint = if self.first_run {
                    "You have no sources yet. Press ⏎ to add a music folder."
                } else {
                    "Add a music folder"
                };
                put(buf, second, hint, secondary);
            }
            Entry::AddMusic(path) => {
                put(
                    buf,
                    first,
                    &format!("+ Add {}", tilde(path, self.home)),
                    text,
                );
                put(buf, second, "Detected your system music folder", secondary);
            }
        }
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

impl Component for SourcesView {
    fn remember(&self, memory: &mut ViewMemory) {
        // Not read yet this run: what it was recalled to.
        memory.sources.source = self.recalled.or_else(|| self.selected_source());
    }

    fn recall(&mut self, memory: &ViewMemory) {
        self.recalled = memory.sources.source;
    }

    fn context(&self) -> KeyContext {
        match &self.dialog {
            Some(Dialog::Remove { dialog, .. } | Dialog::Merge { dialog, .. }) => dialog.context(),
            Some(Dialog::Rename { dialog, .. }) => dialog.context(),
            None => KeyContext::Sources,
        }
    }

    fn handle(&mut self, action: Action, ctx: &ViewCtx<'_>) -> Handled {
        self.refresh(ctx);
        self.notice = None;
        if self.dialog.is_some() {
            return self.handle_dialog(action);
        }
        let len = self.entries().len();
        let source = self.selected_source();
        let intent = match action {
            Action::Up => {
                self.list.up(len);
                return Handled::Consumed;
            }
            Action::Down => {
                self.list.down(len);
                return Handled::Consumed;
            }
            Action::PageUp => {
                self.list.page_up();
                return Handled::Consumed;
            }
            Action::PageDown => {
                self.list.page_down(len);
                return Handled::Consumed;
            }
            Action::Top => {
                self.list.home();
                return Handled::Consumed;
            }
            Action::Bottom => {
                self.list.end(len);
                return Handled::Consumed;
            }
            Action::Activate => self.activate(),
            Action::AddSource => Some(Self::add()),
            Action::Rescan => source.map(|source| Intent::Rescan {
                source: Some(source),
                full: false,
            }),
            Action::FullRescan => source.map(|source| Intent::Rescan {
                source: Some(source),
                full: true,
            }),
            Action::RescanAll => Some(Intent::Rescan {
                source: None,
                full: false,
            }),
            Action::CancelScan => Some(Intent::CancelScan),
            Action::Delete => {
                self.ask_remove();
                None
            }
            Action::Rename => {
                self.ask_rename();
                None
            }
            Action::MoveUp => self.move_source(true),
            Action::MoveDown => self.move_source(false),
            _ => return Handled::Ignored,
        };
        intent.map_or(Handled::Consumed, Handled::Intent)
    }

    fn key(&mut self, chord: KeyChord, _ctx: &ViewCtx<'_>) -> Handled {
        match &mut self.dialog {
            Some(Dialog::Rename { dialog, .. }) => {
                dialog.key(chord);
                Handled::Consumed
            }
            _ => Handled::Ignored,
        }
    }

    fn command(&mut self, command: ViewCommand) {
        let (path, reason, merge) = match command {
            ViewCommand::AddRefused {
                path,
                reason,
                merge,
            } => (path, reason, merge),
            ViewCommand::SourceAdded(source) => {
                self.added = Some(source);
                // Read again when next drawn, in case the library's change came first.
                self.version = None;
                return;
            }
            ViewCommand::Filter(_)
            | ViewCommand::FileInfo { .. }
            | ViewCommand::EditLine(_)
            | ViewCommand::LineSaved
            | ViewCommand::LineDeleted { .. }
            | ViewCommand::ShowLine { .. }
            | ViewCommand::PlaylistsAdded { .. }
            | ViewCommand::LibraryOptions { .. }
            | ViewCommand::TagsWritten { .. }
            | ViewCommand::ConfirmCommand(_) => return,
        };
        let shown = tilde(&path, &self.places.home);
        match merge {
            Some(held) => {
                let lines = vec![
                    format!("Add {shown} as a source?"),
                    format!(
                        "It holds {}, which become part of it:",
                        count_noun(held as u64, "source", "sources")
                    ),
                    "their tracks move over without being read again.".to_owned(),
                ];
                self.dialog = Some(Dialog::Merge {
                    dialog: ConfirmDialog::new("Merge sources?", lines, "merge"),
                    path,
                });
            }
            None => self.notice = Some(format!("Can't add {shown}: {reason}")),
        }
    }

    /// A click selects the source there and a double click is `⏎`; the wheel moves the
    /// cursor. A dialog takes none of it.
    fn mouse(&mut self, mouse: Mouse, ctx: &ViewCtx<'_>) -> Handled {
        if self.dialog.is_some() {
            return Handled::Consumed;
        }
        self.refresh(ctx);
        let len = self.entries().len();
        match self.list.mouse(mouse, len) {
            ListClick::Missed => Handled::Ignored,
            ListClick::Taken => {
                self.notice = None;
                Handled::Consumed
            }
            ListClick::Activate => self.handle(Action::Activate, ctx),
        }
    }

    fn render(&mut self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        self.refresh(ctx);
        self.list.hide();
        let entries = self.entries();
        let status = format!(
            "{}/{} · listed in priority order",
            self.list.cursor() + 1,
            entries.len()
        );
        let pane = Pane::new("Sources")
            .status(Line::from(status))
            .focused(true);
        let pane_frame = PaneFrame::new(vec![pane], ctx.ui.borders, ctx.theme);
        frame.render_widget(&pane_frame, area);
        let Some(inner) = pane_frame.inner(area).first().copied() else {
            return;
        };
        if inner.is_empty() {
            return;
        }
        if let Err(error) = &self.rows {
            let message = format!("Couldn't read the sources: {error}");
            let room = usize::from(inner.width.saturating_sub(1));
            frame.buffer_mut().set_stringn(
                inner.x + 1,
                inner.y,
                ellipsize_end(&message, room),
                room,
                ctx.theme.style(StyleKey::TextError),
            );
            return;
        }
        let first_run = self.sources().is_empty();
        let home = self.places.home.clone();
        let rows: Vec<Row<'_>> = entries
            .iter()
            .map(|entry| Row {
                entry,
                scan: match entry {
                    Entry::Source(row) => ctx.scans.iter().find(|scan| scan.source == row.id),
                    _ => None,
                },
                home: &home,
                ctx,
                first_run,
            })
            .collect();
        let mut list_area = inner;
        if self.notice.is_some() {
            list_area.height = list_area.height.saturating_sub(1);
        }
        let list = RichList::new(&rows, ctx.theme, ctx.icons).focused(self.dialog.is_none());
        frame.render_stateful_widget(list, list_area, &mut self.list);
        if let Some(notice) = &self.notice {
            let room = usize::from(inner.width.saturating_sub(1));
            frame.buffer_mut().set_stringn(
                inner.x + 1,
                inner.bottom() - 1,
                ellipsize_end(notice, room),
                room,
                ctx.theme.style(StyleKey::TextError),
            );
        }
        match &self.dialog {
            Some(Dialog::Remove { dialog, .. } | Dialog::Merge { dialog, .. }) => {
                dialog.render(frame, area, ctx);
            }
            Some(Dialog::Rename { dialog, .. }) => dialog.render(frame, area, ctx),
            None => {}
        }
    }

    fn status(&self, _ctx: &ViewCtx<'_>) -> Option<String> {
        let sources = self.sources();
        if sources.is_empty() {
            return None;
        }
        let tracks: u64 = sources
            .iter()
            .map(|row| row.track_count.saturating_sub(row.hidden_count))
            .sum();
        Some(format!(
            "{} from {}",
            count_noun(tracks, "track", "tracks"),
            count_noun(sources.len() as u64, "source", "sources")
        ))
    }
}
