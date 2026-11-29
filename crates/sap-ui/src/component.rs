// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The pieces of the screen that take keys and draw themselves (DESIGN.md §4.4 `component`).

use std::path::PathBuf;
use std::time::{Instant, SystemTime};

use ratatui::Frame;
use ratatui::layout::Rect;
use sap_core::model::{FileInfo, GainMode, Locator, PlaylistId, SourceId};
use sap_core::ports::{ArtistView, LibraryRead, PlaylistRead};
use sap_core::queue::{PlayQueue, QueueEntry, RepeatMode};
use sap_core::status::PlayerStatus;

use crate::graphics::ArtPainter;
use crate::intent::{Commands, Intent, LineEdit, ManagerMode};
use crate::keymap::{Action, HelpItem, KeyChord, KeyContext, Keymap, LabelStyle};
use crate::memory::ViewMemory;
use crate::mouse::Mouse;
use crate::theme::{Icons, Theme};
use crate::toast::Toasts;
use crate::views::{Enter, SettingRow};
use crate::widgets::{Borders, PlayerLayout, ProgressStyle, TimeRight};

/// What a component did with a key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Handled {
    /// It used the key; nothing more to do.
    Consumed,
    /// It used the key and asks the app for this.
    Intent(Intent),
    /// Not its key: the screen handles it as a global key, if it is one.
    Ignored,
}

/// A scan under way, as the app follows it from the library service's events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scan {
    /// The source.
    pub source: SourceId,
    /// Its display name.
    pub name: String,
    /// Files read so far.
    pub read: usize,
    /// Files to read, or 0 while that isn't known yet.
    pub total: usize,
}

impl Scan {
    /// How far it's got, 0–1, once the total is known.
    #[must_use]
    pub fn ratio(&self) -> Option<f64> {
        #[expect(clippy::cast_precision_loss, reason = "a progress bar's ratio")]
        (self.total > 0).then(|| self.read as f64 / self.total as f64)
    }
}

/// Tag edits being written, as the app follows them from the library service's events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TagWrite {
    /// Files done, written or not.
    pub done: usize,
    /// Files to write.
    pub total: usize,
}

/// Something the screen tells a view to do, outside of keys.
#[derive(Debug, Clone, PartialEq)]
pub enum ViewCommand {
    /// The Library: filter by this (Sources' `⏎` on a source).
    Filter(String),
    /// The Library: its settings changed in Settings.
    LibraryOptions {
        /// What `⏎` does.
        enter: Enter,
        /// Whether every copy of a duplicate track is shown.
        all_copies: bool,
        /// What the Artists pane lists, when it's set to that (`None` for `last`: as it is).
        artists: Option<ArtistView>,
    },
    /// The Library: edit this filter playlist's line (`e` in a playlist's preview).
    EditLine(LineEdit),
    /// The Library: the line being edited was saved over; the editing is done.
    LineSaved,
    /// The Library: a filter playlist's filter was deleted, which renumbers the line being
    /// edited after it, or ends its editing.
    LineDeleted {
        /// The playlist.
        playlist: PlaylistId,
        /// Which of its filters it was, counting from 1.
        number: usize,
        /// Its line in the file.
        line: usize,
    },
    /// Playlists: show `playlist`'s preview, focused, with the cursor on its entry `index`.
    ShowLine {
        /// The playlist.
        playlist: PlaylistId,
        /// The entry, counting from 0.
        index: usize,
    },
    /// Sources: the library service didn't add `path`, for `reason`. When it holds `merge`
    /// sources, adding it again merging them would do.
    AddRefused {
        /// The folder.
        path: PathBuf,
        /// Why, as a phrase: `it's already a source`.
        reason: String,
        /// How many sources it holds, when that's why.
        merge: Option<usize>,
    },
    /// Sources: the library service added this source. The cursor goes to it.
    SourceAdded(SourceId),
    /// The Library: tag edits were written to `written` files (none: they all failed), and the
    /// library has them, or soon will.
    TagsWritten {
        /// How many.
        written: usize,
    },
    /// The Library: ask whether to run a command more than once, with this question (*Run
    /// rsgain on 26 tracks (52 files, 2 folders)?*); the answer is
    /// [`Intent::ConfirmCommand`].
    ConfirmCommand(String),
    /// The Library or the Queue: what the file File info asked about holds (DESIGN.md §3.6c).
    FileInfo {
        /// The file.
        locator: Locator,
        /// What it holds, or why it couldn't be read.
        read: Result<Box<FileInfo>, String>,
        /// Whether it changed since the library's last scan of it.
        stale: bool,
    },
    /// Playlists: the library listed the playlists found at `from` (a file, or a folder and its
    /// subfolders). The cursor goes to the first.
    PlaylistsAdded {
        /// The file or folder opened.
        from: PathBuf,
        /// The playlists found there, listed now if they weren't already.
        playlists: Vec<PlaylistId>,
        /// How many weren't listed before.
        new: usize,
    },
}

/// The UI settings and state the app keeps (preferences and session), read by the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct UiState {
    /// The mode shown in full screen.
    pub mode: ManagerMode,
    /// Whether the screen is the inline player.
    pub inline: bool,
    /// The player's layout.
    pub layout: PlayerLayout,
    /// The repeat mode.
    pub repeat: RepeatMode,
    /// How progress bars are drawn.
    pub progress: ProgressStyle,
    /// What the time after the position bar shows.
    pub time_right: TimeRight,
    /// How keys are shown in help.
    pub keys: LabelStyle,
    /// How panes are framed.
    pub borders: Borders,
    /// Whether the inline player goes without its help bar (`ui.inline_help = false`).
    pub hide_inline_help: bool,
    /// Which ReplayGain values are applied (`playback.replaygain`), for the player to show.
    pub replay_gain: GainMode,
    /// Whether every album's edition follows its title (`library.show_editions`), not only
    /// to tell albums with the same title apart.
    pub show_editions: bool,
}

/// What components read while handling keys and drawing. Nothing in it can be changed: a
/// component asks for changes with an [`Intent`].
#[derive(Clone, Copy)]
pub struct ViewCtx<'a> {
    /// The play queue.
    pub queue: &'a PlayQueue,
    /// What the player is doing.
    pub status: &'a PlayerStatus,
    /// The entry being heard, kept even once it's been removed from the queue.
    pub playing: Option<&'a QueueEntry>,
    /// The library.
    pub library: &'a dyn LibraryRead,
    /// Goes up each time the library changes, so views that keep what they read know to read
    /// it again. Playlists are read again then too: the external ones are kept in the library.
    pub library_version: u64,
    /// The playlists.
    pub playlists: &'a dyn PlaylistRead,
    /// Goes up each time sap writes or renames a playlist, so the Playlists view reads them
    /// again.
    pub playlists_version: u64,
    /// The theme.
    pub theme: &'a Theme,
    /// The icons.
    pub icons: &'a Icons,
    /// The key bindings.
    pub keymap: &'a Keymap,
    /// The UI state.
    pub ui: &'a UiState,
    /// Artwork, while drawing a frame.
    pub art: Option<&'a ArtPainter<'a>>,
    /// The time, from the app's clock: what a wait such as the filter bar's pause counts from.
    pub now: Instant,
    /// The date and time, from the app's clock, for *scanned 2 days ago*.
    pub wall: SystemTime,
    /// The scans under way.
    pub scans: &'a [Scan],
    /// Tag edits being written.
    pub tag_write: Option<TagWrite>,
    /// The toast showing (as of `now`), and the errors so far.
    pub toasts: &'a Toasts,
    /// The settings Settings mode shows, from the running config.
    pub settings: &'a [SettingRow],
    /// The track and album commands (DESIGN.md §3.6b).
    pub commands: Commands<'a>,
    /// sap's version and the commit it was built from, for the help overlay's last line.
    pub version: &'static str,
}

/// A view or overlay: it takes keys in its [`KeyContext`] and draws itself.
pub trait Component {
    /// Where its keys are looked up.
    fn context(&self) -> KeyContext;

    /// An action its keys (or a parent context's) resolved to.
    fn handle(&mut self, action: Action, ctx: &ViewCtx<'_>) -> Handled;

    /// A key no binding took: typing, in a text field.
    fn key(&mut self, _chord: KeyChord, _ctx: &ViewCtx<'_>) -> Handled {
        Handled::Ignored
    }

    /// What the mouse did over the manager area, where the last draw put things. A view that
    /// takes it focuses what was clicked and moves its cursor there; a double click is `⏎`.
    fn mouse(&mut self, _mouse: Mouse, _ctx: &ViewCtx<'_>) -> Handled {
        Handled::Ignored
    }

    /// Draws into `area`.
    fn render(&mut self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>);

    /// When it next has something to do on its own (a pause running out), so the app wakes
    /// then even with no event.
    fn wake_at(&self) -> Option<Instant> {
        None
    }

    /// Time passed: does what's due by `ctx.now`, whether it's shown or not.
    fn wake(&mut self, _ctx: &ViewCtx<'_>) {}

    /// Something to do that didn't come from a key.
    fn command(&mut self, _command: ViewCommand) {}

    /// What the tab bar's status area says while it's shown and no scan is under way.
    fn status(&self, _ctx: &ViewCtx<'_>) -> Option<String> {
        None
    }

    /// The help bar's items while it has focus.
    fn help(&self, ctx: &ViewCtx<'_>) -> Vec<HelpItem> {
        ctx.keymap.help_bar(self.context(), ctx.ui.keys)
    }

    /// Puts what it remembers between runs in `memory` (its own part).
    fn remember(&self, _memory: &mut ViewMemory) {}

    /// Takes back what it remembered, at startup.
    fn recall(&mut self, _memory: &ViewMemory) {}
}
