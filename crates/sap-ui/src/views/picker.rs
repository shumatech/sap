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
//! naturally. Hidden entries show only after `H`. `g` types a path, `Tab` completing it; `/`
//! narrows the entries. The screen keeps the picker over the mode that opened it and reads its
//! [`PickerOutcome`] after each key.

#[cfg(test)]
mod tests;

use std::cmp::Ordering;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::Line;
use sap_core::text::{ellipsize_end, natural_cmp, width};
use unicode_segmentation::UnicodeSegmentation;

use crate::component::{Component, Handled, ViewCtx};
use crate::intent::{PickerPurpose, PickerRequest};
use crate::keymap::{Action, Key, KeyChord, KeyContext};
use crate::mouse::Mouse;
use crate::theme::StyleKey;
use crate::widgets::{
    ListClick, ListRow, ListState, Pane, PaneFrame, QuickFind, RichList, RowContext, TextField,
    highlighted,
};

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

/// The "type a path" prompt's label.
const PROMPT_LABEL: &str = "Go to ";

/// The "type a path" prompt (`g`).
#[derive(Debug)]
struct PathPrompt {
    field: TextField,
    /// What `Tab` or `⏎` had to say: how many matched, or why the path won't do.
    note: Option<String>,
}

/// One entry of the listing.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    /// `./`: the directory itself, with what picking it does.
    Here { hint: &'static str },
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
            Self::Here { .. } | Self::Parent => None,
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
    find: QuickFind,
    prompt: Option<PathPrompt>,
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
            find: QuickFind::new(),
            prompt: None,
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
    /// entry other than `../`: `./` adding a source, the first directory or file opening a
    /// playlist, so a reflexive `⏎` doesn't add a whole folder's playlists.
    fn go(&mut self, dir: PathBuf, select: Option<&str>) {
        self.dir = dir;
        let (entries, error) = list(&self.dir, self.purpose, self.hidden);
        self.entries = entries;
        self.error = error;
        let skip_here = self.purpose == PickerPurpose::OpenPlaylist;
        let at = select
            .and_then(|name| {
                self.entries
                    .iter()
                    .position(|entry| entry.name() == Some(name))
            })
            .or_else(|| {
                self.entries.iter().position(|entry| match entry {
                    Entry::Parent => false,
                    Entry::Here { .. } => !skip_here,
                    Entry::Dir { .. } | Entry::File { .. } => true,
                })
            })
            .unwrap_or(0);
        self.list = ListState::default();
        self.list.select(at, self.entries.len());
        self.find = QuickFind::new();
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
        self.find
            .row_at(&self.list)
            .and_then(|row| self.entries.get(row))
    }

    /// Entries shown: the matches while narrowed.
    fn shown(&self) -> usize {
        self.find
            .matches()
            .map_or(self.entries.len(), <[usize]>::len)
    }

    /// `g`: the prompt, holding the directory shown.
    fn open_prompt(&mut self) {
        let mut text = self.title();
        if !text.ends_with('/') {
            text.push('/');
        }
        self.prompt = Some(PathPrompt {
            field: TextField::with_value(text),
            note: None,
        });
    }

    /// The path typed: `~` is the home directory, and a relative path is from the directory
    /// shown.
    fn expand(&self, text: &str) -> PathBuf {
        let text = text.trim();
        if text == "~" {
            return self.home.clone();
        }
        if let Some(rest) = text.strip_prefix("~/") {
            return self.home.join(rest);
        }
        self.dir.join(text)
    }

    /// `⏎` in the prompt: a directory is shown, a file's directory is shown with the cursor on
    /// it; a path that isn't there stays in the prompt, saying so.
    fn go_to_typed(&mut self) {
        let Some(prompt) = &mut self.prompt else {
            return;
        };
        let text = prompt.field.value().to_owned();
        let path = self.expand(&text);
        match fs::metadata(&path) {
            Ok(metadata) if metadata.is_dir() => {
                self.prompt = None;
                self.go(path, None);
            }
            Ok(_) => {
                self.prompt = None;
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned());
                let dir = path
                    .parent()
                    .map_or_else(|| self.dir.clone(), Path::to_owned);
                self.go(dir, name.as_deref());
            }
            Err(error) => {
                if let Some(prompt) = &mut self.prompt {
                    prompt.note = Some(not_there(&error));
                }
            }
        }
    }

    /// `Tab` in the prompt: completes the last part of the path from the directories (and,
    /// opening a playlist, the playlist files) in the part before it. One match is completed
    /// whole, a directory with its `/`; several, as far as they agree, saying how many.
    fn complete(&mut self) {
        let Some(prompt) = &self.prompt else {
            return;
        };
        let text = prompt.field.value().to_owned();
        if text == "~" {
            self.set_prompt("~/".to_owned(), None);
            return;
        }
        let (dir_text, start) = text
            .rfind('/')
            .map_or(("", text.as_str()), |at| (&text[..=at], &text[at + 1..]));
        let dir = if dir_text.is_empty() {
            self.dir.clone()
        } else {
            self.expand(dir_text)
        };
        let hidden = self.hidden || start.starts_with('.');
        let (entries, _) = list(&dir, self.purpose, hidden);
        let matches: Vec<&Entry> = entries
            .iter()
            .filter(|entry| entry.name().is_some_and(|name| name.starts_with(start)))
            .collect();
        match matches[..] {
            [] => self.set_prompt(text.clone(), Some("no match".to_owned())),
            [entry] => {
                let name = entry.name().unwrap_or_default();
                let slash = if matches!(entry, Entry::Dir { .. }) {
                    "/"
                } else {
                    ""
                };
                self.set_prompt(format!("{dir_text}{name}{slash}"), None);
            }
            _ => {
                let names: Vec<&str> = matches.iter().filter_map(|entry| entry.name()).collect();
                let common = common_prefix(&names);
                let note = format!("{} matches", matches.len());
                self.set_prompt(format!("{dir_text}{common}"), Some(note));
            }
        }
    }

    fn set_prompt(&mut self, text: String, note: Option<String>) {
        if let Some(prompt) = &mut self.prompt {
            prompt.field = TextField::with_value(text);
            prompt.note = note;
        }
    }

    /// A key while the prompt is open.
    fn handle_prompt(&mut self, action: Action) -> Handled {
        match action {
            Action::Submit => self.go_to_typed(),
            Action::Back => self.prompt = None,
            Action::Complete => self.complete(),
            Action::ClearLine | Action::DeleteWord => {
                if let Some(prompt) = &mut self.prompt {
                    prompt.field.apply(action);
                    prompt.note = None;
                }
            }
            _ => return Handled::Ignored,
        }
        Handled::Consumed
    }

    /// A key while typing a quick-find query.
    fn handle_find(&mut self, action: Action) -> Handled {
        let rows: Vec<Row<'_>> = self.entries.iter().map(Row).collect();
        match action {
            Action::Submit => self.find.keep(),
            Action::Back => self.find.close(&mut self.list),
            Action::Up => self.list.up(self.find.matches().map_or(0, <[usize]>::len)),
            Action::Down => self
                .list
                .down(self.find.matches().map_or(0, <[usize]>::len)),
            Action::ClearLine | Action::DeleteWord => {
                self.find.apply(action, &rows, &mut self.list);
            }
            _ => return Handled::Ignored,
        }
        Handled::Consumed
    }

    /// `⏎`: picks the directory or file, or goes into a directory (and up from `../`) where it
    /// isn't what's picked.
    fn activate(&mut self) {
        let Some(entry) = self.selected().cloned() else {
            return;
        };
        match (entry, self.purpose) {
            (Entry::Here { .. }, _) => self.outcome = Some(PickerOutcome::Picked(self.dir.clone())),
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
        tilde(&self.dir, &self.home)
    }
}

/// The folder action (`←` `→`, or what they're rebound to) that `chord` is in the picker.
/// `Backspace` stays a deletion in the query.
fn folder_key(chord: KeyChord, ctx: &ViewCtx<'_>) -> Option<Action> {
    if chord.key == Key::Backspace {
        return None;
    }
    [Action::ParentDir, Action::EnterDir]
        .into_iter()
        .find(|&action| {
            ctx.keymap
                .binding(KeyContext::Picker, action)
                .is_some_and(|binding| binding.keys.iter().any(|keys| keys[..] == [chord]))
        })
}

/// `path` as sap shows it: under `home` with `~` (`~/Music`).
#[must_use]
pub fn tilde(path: &Path, home: &Path) -> String {
    if !home.as_os_str().is_empty()
        && let Ok(rest) = path.strip_prefix(home)
    {
        return if rest.as_os_str().is_empty() {
            "~".to_owned()
        } else {
            format!("~/{}", rest.display())
        };
    }
    path.display().to_string()
}

/// Why `⏎` can't go to a path, for the prompt.
fn not_there(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::NotFound => "no such file or directory".to_owned(),
        io::ErrorKind::PermissionDenied => "permission denied".to_owned(),
        kind => kind.to_string(),
    }
}

/// The longest start every one of `names` shares, by whole characters.
fn common_prefix<'a>(names: &[&'a str]) -> &'a str {
    let Some((&first, rest)) = names.split_first() else {
        return "";
    };
    let mut end = first.len();
    for name in rest {
        end = first
            .char_indices()
            .zip(name.chars())
            .find(|((_, a), b)| a != b)
            .map_or(end.min(name.len()), |((at, _), _)| at.min(end));
    }
    &first[..end]
}

/// `dir`'s entries for `purpose`: `./`, `../` (below the root), then the
/// directories, then the playlist files (opening one), each sorted naturally. Links are
/// followed; entries that can't be looked at are left out. If the directory can't be read, the
/// answer says why.
fn list(dir: &Path, purpose: PickerPurpose, hidden: bool) -> (Vec<Entry>, Option<String>) {
    let mut entries = Vec::new();
    entries.push(Entry::Here {
        hint: match purpose {
            PickerPurpose::AddSource => "use this directory",
            PickerPurpose::OpenPlaylist => "add every playlist in it",
        },
    });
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
            Entry::Here { .. } => "./".to_owned(),
            Entry::Parent => "../".to_owned(),
            Entry::Dir { name, .. } => format!("{name}/"),
            Entry::File { name, .. } => name.clone(),
        };
        let cut = ellipsize_end(&line, room);
        if context.highlights.is_empty() {
            buf.set_stringn(area.x, area.y, &cut, room, text);
        } else {
            // A match past the cut isn't shown, and the ellipsis isn't a match.
            let kept = if cut == line {
                u32::MAX
            } else {
                u32::try_from(cut.graphemes(true).count().saturating_sub(1)).unwrap_or(u32::MAX)
            };
            let shown: Vec<u32> = context
                .highlights
                .iter()
                .copied()
                .filter(|&at| at < kept)
                .collect();
            let matched = context.theme.style(StyleKey::ListMatch);
            buf.set_line(
                area.x,
                area.y,
                &highlighted(&cut, &shown, text, matched),
                area.width,
            );
        }
        if let Entry::Here { hint } = self.0
            && area.width > HINT_COLUMN
        {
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
        if self.prompt.is_some() {
            KeyContext::PathPrompt
        } else if self.find.is_typing() {
            KeyContext::QuickFindInput
        } else {
            KeyContext::Picker
        }
    }

    fn handle(&mut self, action: Action, _ctx: &ViewCtx<'_>) -> Handled {
        if self.prompt.is_some() {
            return self.handle_prompt(action);
        }
        if self.find.is_typing() {
            return self.handle_find(action);
        }
        let len = self.shown();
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
            Action::GoToPath => self.open_prompt(),
            Action::QuickFind => {
                let rows: Vec<Row<'_>> = self.entries.iter().map(Row).collect();
                self.find.open(&rows, &mut self.list);
            }
            Action::Back if self.find.is_open() => self.find.close(&mut self.list),
            Action::Back => self.outcome = Some(PickerOutcome::Cancelled),
            _ => return Handled::Ignored,
        }
        Handled::Consumed
    }

    fn key(&mut self, chord: KeyChord, ctx: &ViewCtx<'_>) -> Handled {
        if let Some(prompt) = &mut self.prompt {
            prompt.field.handle(chord);
            prompt.note = None;
            return Handled::Consumed;
        }
        if !self.find.is_typing() {
            return Handled::Ignored;
        }
        // The folder keys keep the narrowing and move, as `⏎` then the key would.
        if let Some(action) = folder_key(chord, ctx) {
            self.find.keep();
            return self.handle(action, ctx);
        }
        let rows: Vec<Row<'_>> = self.entries.iter().map(Row).collect();
        self.find.handle(chord, &rows, &mut self.list);
        Handled::Consumed
    }

    /// A click selects the entry there, a double click is `⏎`, and the wheel moves the
    /// cursor. The path prompt takes none of it.
    fn mouse(&mut self, mouse: Mouse, ctx: &ViewCtx<'_>) -> Handled {
        if self.prompt.is_some() {
            return Handled::Consumed;
        }
        if self.find.is_typing() && self.list.contains(mouse.at) {
            self.find.keep();
        }
        match self.list.mouse(mouse, self.shown()) {
            ListClick::Missed => Handled::Ignored,
            ListClick::Taken => Handled::Consumed,
            ListClick::Activate => self.handle(Action::Activate, ctx),
        }
    }

    fn render(&mut self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        self.list.hide();
        let title = self.title();
        let status = match self.purpose {
            PickerPurpose::AddSource => "directories only",
            PickerPurpose::OpenPlaylist => "*.m3u, *.m3u8",
        };
        let status = self.find.count().unwrap_or_else(|| status.to_owned());
        let query = self.find.label().unwrap_or_default();
        let pane = Pane::new(&title)
            .status(Line::from(status))
            .query(&query)
            .focused(true);
        let pane_frame = PaneFrame::new(vec![pane], ctx.ui.borders, ctx.theme);
        frame.render_widget(&pane_frame, area);
        let Some(mut inner) = pane_frame.inner(area).first().copied() else {
            return;
        };
        if inner.is_empty() {
            return;
        }
        if let Some(prompt) = &self.prompt {
            render_prompt(frame, Rect { height: 1, ..inner }, prompt, ctx);
            inner.y += 1;
            inner.height -= 1;
        }
        let rows: Vec<Row<'_>> = self.entries.iter().map(Row).collect();
        let find = &self.find;
        let highlights = |row: usize| find.highlights(rows[row].search_text());
        let mut list = RichList::new(&rows, ctx.theme, ctx.icons).focused(self.prompt.is_none());
        if let Some(shown) = find.matches() {
            list = list.view(shown).highlights(&highlights);
        }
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

/// The prompt's row: `Go to `, the field with the terminal cursor, and its note on the right.
fn render_prompt(frame: &mut Frame<'_>, area: Rect, prompt: &PathPrompt, ctx: &ViewCtx<'_>) {
    let theme = ctx.theme;
    let label_x = area.x + 1;
    frame.buffer_mut().set_stringn(
        label_x,
        area.y,
        PROMPT_LABEL,
        usize::from(area.width.saturating_sub(1)),
        theme.style(StyleKey::FilterPromptFocused),
    );
    let field_x = label_x
        .saturating_add(u16::try_from(width(PROMPT_LABEL)).unwrap_or(u16::MAX))
        .min(area.right());
    let mut field_right = area.right().saturating_sub(1);
    if let Some(note) = &prompt.note {
        let note_width = u16::try_from(width(note)).unwrap_or(u16::MAX);
        let typed = u16::try_from(width(prompt.field.value())).unwrap_or(u16::MAX);
        if field_x + typed + 3 + note_width < area.right() {
            let x = area.right() - 1 - note_width;
            frame
                .buffer_mut()
                .set_string(x, area.y, note, theme.style(StyleKey::TextError));
            field_right = x.saturating_sub(2);
        }
    }
    let field = Rect {
        x: field_x,
        y: area.y,
        width: field_right.saturating_sub(field_x),
        height: 1,
    };
    frame.render_widget(prompt.field.widget(theme, ""), field);
    if !field.is_empty() {
        frame.set_cursor_position(prompt.field.cursor_position(field));
    }
}
