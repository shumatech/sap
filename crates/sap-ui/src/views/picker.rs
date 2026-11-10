// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The file picker (DESIGN.md §3.11): a directory's entries, for choosing a source folder or a
//! playlist file.
//!
//! ```text
//! ┏ ~/Music ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
//! ┃▌./           use this directory                               ┃
//! ┃ ../                                                           ┃
//! ┃ Ambient/                                                      ┃
//! ┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━ directories only ━┛
//! ```
//!
//! Directories come first, then (when opening a playlist) the playlist files, each sorted
//! naturally. Hidden entries show only after `H`. The screen keeps the picker over the mode that
//! opened it and reads its [`PickerOutcome`] after each key.

#[cfg(test)]
mod tests;

use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::Line;
use sap_core::text::{ellipsize_end, natural_cmp};

use crate::component::{Component, Handled, ViewCtx};
use crate::intent::{PickerPurpose, PickerRequest};
use crate::keymap::{Action, KeyContext};
use crate::theme::StyleKey;
use crate::widgets::{ListRow, ListState, Pane, PaneFrame, RichList, RowContext};

/// Where the picker's usual places are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Places {
    /// The home directory (`~`).
    pub home: PathBuf,
    /// The system music folder, if there is one.
    pub music: Option<PathBuf>,
}

/// How the picker finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickerOutcome {
    /// `Esc`.
    Cancelled,
    /// `⏎` on this directory or file.
    Picked(PathBuf),
}

/// Playlist files' extensions, matched ignoring case.
const PLAYLIST_EXTENSIONS: [&str; 2] = ["m3u", "m3u8"];

/// Where the hint after `./` starts.
const HINT_COLUMN: u16 = 13;

/// One entry of the listing.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    /// `./`: the directory itself (adding a source).
    Here,
    /// `../`.
    Parent,
    /// A directory in it.
    Dir { name: String, path: PathBuf },
    /// A playlist file in it.
    File { name: String, path: PathBuf },
}

impl Entry {
    fn name(&self) -> Option<&str> {
        match self {
            Self::Dir { name, .. } | Self::File { name, .. } => Some(name),
            Self::Here | Self::Parent => None,
        }
    }
}

/// The file picker.
#[derive(Debug)]
pub struct FilePickerView {
    purpose: PickerPurpose,
    home: PathBuf,
    dir: PathBuf,
    hidden: bool,
    entries: Vec<Entry>,
    /// Why the directory couldn't be read.
    error: Option<String>,
    list: ListState,
    outcome: Option<PickerOutcome>,
}

impl FilePickerView {
    /// The picker for `request`, in its start directory: the one asked for, else the music
    /// folder (adding a source) or the home directory.
    #[must_use]
    pub fn new(request: PickerRequest, places: &Places) -> Self {
        let start = request.start.unwrap_or_else(|| match request.purpose {
            PickerPurpose::AddSource => places.music.clone().unwrap_or_else(|| places.home.clone()),
            PickerPurpose::OpenPlaylist => places.home.clone(),
        });
        let mut picker = Self {
            purpose: request.purpose,
            home: places.home.clone(),
            dir: PathBuf::new(),
            hidden: false,
            entries: Vec::new(),
            error: None,
            list: ListState::default(),
            outcome: None,
        };
        picker.go(start, None);
        picker
    }

    /// What it's for.
    #[must_use]
    pub const fn purpose(&self) -> PickerPurpose {
        self.purpose
    }

    /// The directory shown.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// How it finished, once it has; taking it.
    pub const fn take_outcome(&mut self) -> Option<PickerOutcome> {
        self.outcome.take()
    }

    /// Shows `dir`, the cursor on the entry called `select` if it's there, else on the first
    /// entry other than `../`.
    fn go(&mut self, dir: PathBuf, select: Option<&str>) {
        self.dir = dir;
        let (entries, error) = list(&self.dir, self.purpose, self.hidden);
        self.entries = entries;
        self.error = error;
        let at = select
            .and_then(|name| {
                self.entries
                    .iter()
                    .position(|entry| entry.name() == Some(name))
            })
            .or_else(|| {
                self.entries
                    .iter()
                    .position(|entry| *entry != Entry::Parent)
            })
            .unwrap_or(0);
        self.list = ListState::default();
        self.list.select(at, self.entries.len());
    }

    /// `←`: the parent directory, the cursor on the one left.
    fn up(&mut self) {
        let Some(parent) = self.dir.parent().map(Path::to_owned) else {
            return;
        };
        let left = self
            .dir
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        self.go(parent, left.as_deref());
    }

    fn selected(&self) -> Option<&Entry> {
        self.entries.get(self.list.cursor())
    }

    /// `⏎`: picks the directory or file, or goes into a directory (and up from `../`) where it
    /// isn't what's picked.
    fn activate(&mut self) {
        let Some(entry) = self.selected().cloned() else {
            return;
        };
        match (entry, self.purpose) {
            (Entry::Here, _) => self.outcome = Some(PickerOutcome::Picked(self.dir.clone())),
            (Entry::Parent, _) => self.up(),
            (Entry::Dir { path, .. }, PickerPurpose::AddSource) | (Entry::File { path, .. }, _) => {
                self.outcome = Some(PickerOutcome::Picked(path));
            }
            (Entry::Dir { path, .. }, PickerPurpose::OpenPlaylist) => self.go(path, None),
        }
    }

    /// `→`: into the highlighted directory.
    fn enter(&mut self) {
        match self.selected().cloned() {
            Some(Entry::Dir { path, .. }) => self.go(path, None),
            Some(Entry::Parent) => self.up(),
            _ => {}
        }
    }

    /// `H`: hidden entries on or off, the cursor staying on its entry.
    fn toggle_hidden(&mut self) {
        self.hidden = !self.hidden;
        let name = self.selected().and_then(Entry::name).map(str::to_owned);
        let dir = self.dir.clone();
        self.go(dir, name.as_deref());
    }

    /// The directory as the title shows it: under the home directory with `~`.
    fn title(&self) -> String {
        if !self.home.as_os_str().is_empty()
            && let Ok(rest) = self.dir.strip_prefix(&self.home)
        {
            return if rest.as_os_str().is_empty() {
                "~".to_owned()
            } else {
                format!("~/{}", rest.display())
            };
        }
        self.dir.display().to_string()
    }
}

/// `dir`'s entries for `purpose`: `./` (adding a source), `../` (below the root), then the
/// directories, then the playlist files (opening one), each sorted naturally. Links are
/// followed; entries that can't be looked at are left out. If the directory can't be read, the
/// answer says why.
fn list(dir: &Path, purpose: PickerPurpose, hidden: bool) -> (Vec<Entry>, Option<String>) {
    let mut entries = Vec::new();
    if purpose == PickerPurpose::AddSource {
        entries.push(Entry::Here);
    }
    if dir.parent().is_some() {
        entries.push(Entry::Parent);
    }
    let read = match fs::read_dir(dir) {
        Ok(read) => read,
        Err(error) => return (entries, Some(error.to_string())),
    };
    let mut found: Vec<Entry> = read
        .flatten()
        .filter_map(|item| {
            let name = item.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') && !hidden {
                return None;
            }
            let path = item.path();
            let is_dir = fs::metadata(&path).ok()?.is_dir();
            if is_dir {
                Some(Entry::Dir { name, path })
            } else if purpose == PickerPurpose::OpenPlaylist && is_playlist(&path) {
                Some(Entry::File { name, path })
            } else {
                None
            }
        })
        .collect();
    found.sort_by(|a, b| match (a, b) {
        (Entry::Dir { .. }, Entry::File { .. }) => Ordering::Less,
        (Entry::File { .. }, Entry::Dir { .. }) => Ordering::Greater,
        _ => natural_cmp(a.name().unwrap_or(""), b.name().unwrap_or("")),
    });
    entries.extend(found);
    (entries, None)
}

fn is_playlist(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            PLAYLIST_EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// An entry as a row.
struct Row<'a>(&'a Entry);

impl ListRow for Row<'_> {
    fn height(&self) -> u16 {
        1
    }

    fn render(&self, area: Rect, buf: &mut Buffer, context: &RowContext<'_>) {
        let text = context.theme.style(StyleKey::Text);
        let room = usize::from(area.width);
        let line = match self.0 {
            Entry::Here => "./".to_owned(),
            Entry::Parent => "../".to_owned(),
            Entry::Dir { name, .. } => format!("{name}/"),
            Entry::File { name, .. } => name.clone(),
        };
        buf.set_stringn(area.x, area.y, ellipsize_end(&line, room), room, text);
        if *self.0 == Entry::Here && area.width > HINT_COLUMN {
            let hint = "use this directory";
            let room = usize::from(area.width - HINT_COLUMN);
            buf.set_stringn(
                area.x + HINT_COLUMN,
                area.y,
                ellipsize_end(hint, room),
                room,
                context.theme.style(StyleKey::TextDim),
            );
        }
    }

    fn search_text(&self) -> &str {
        self.0.name().unwrap_or("")
    }
}

impl Component for FilePickerView {
    fn context(&self) -> KeyContext {
        KeyContext::Picker
    }

    fn handle(&mut self, action: Action, _ctx: &ViewCtx<'_>) -> Handled {
        let len = self.entries.len();
        match action {
            Action::Up => self.list.up(len),
            Action::Down => self.list.down(len),
            Action::PageUp => self.list.page_up(),
            Action::PageDown => self.list.page_down(len),
            Action::Top => self.list.home(),
            Action::Bottom => self.list.end(len),
            Action::EnterDir => self.enter(),
            Action::ParentDir => self.up(),
            Action::Activate => self.activate(),
            Action::HomeDir => {
                let home = self.home.clone();
                self.go(home, None);
            }
            Action::ToggleHidden => self.toggle_hidden(),
            Action::Back => self.outcome = Some(PickerOutcome::Cancelled),
            _ => return Handled::Ignored,
        }
        Handled::Consumed
    }

    fn render(&mut self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        let title = self.title();
        let status = match self.purpose {
            PickerPurpose::AddSource => "directories only",
            PickerPurpose::OpenPlaylist => "*.m3u, *.m3u8",
        };
        let pane = Pane::new(&title).status(Line::from(status)).focused(true);
        let pane_frame = PaneFrame::new(vec![pane], ctx.ui.borders, ctx.theme);
        frame.render_widget(&pane_frame, area);
        let Some(&inner) = pane_frame.inner(area).first() else {
            return;
        };
        if inner.is_empty() {
            return;
        }
        let rows: Vec<Row<'_>> = self.entries.iter().map(Row).collect();
        let list = RichList::new(&rows, ctx.theme, ctx.icons).focused(true);
        frame.render_stateful_widget(list, inner, &mut self.list);
        if let Some(error) = &self.error {
            let y = inner.y
                + u16::try_from(rows.len())
                    .unwrap_or(u16::MAX)
                    .saturating_add(1);
            if y < inner.bottom() {
                let message = format!("Can't read this directory: {error}");
                let room = usize::from(inner.width.saturating_sub(1));
                frame.buffer_mut().set_stringn(
                    inner.x + 1,
                    y,
                    ellipsize_end(&message, room),
                    room,
                    ctx.theme.style(StyleKey::TextError),
                );
            }
        }
    }
}
