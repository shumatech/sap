// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The default bindings (DESIGN.md §3.1, §3.3, §3.6–§3.12), with what each does there.
//!
//! Symbols and Ctrl chords are global; plain letters belong to the views, except `q`.
//! `Ctrl-M`, `Ctrl-I` and `Ctrl-H` are left alone: they're Enter, Tab and Backspace in legacy
//! encoding.

use super::action::{Action, KeyContext};
use super::chord::{Key, KeyChord};

/// One action's default keys in one context.
pub(super) struct Default {
    pub(super) context: KeyContext,
    pub(super) action: Action,
    /// Each is a single press; the first is the one the help bar shows.
    pub(super) keys: &'static [KeyChord],
    /// What it does there, for the help overlay.
    pub(super) about: &'static str,
}

const fn c(c: char) -> KeyChord {
    KeyChord::char(c)
}

const fn k(key: Key) -> KeyChord {
    KeyChord::new(key)
}

const fn ctrl(c: char) -> KeyChord {
    KeyChord::ctrl(c)
}

const fn ctrl_key(key: Key) -> KeyChord {
    KeyChord::ctrl_key(key)
}

const fn alt(key: Key) -> KeyChord {
    KeyChord::alt(key)
}

const fn shift(key: Key) -> KeyChord {
    KeyChord::shift(key)
}

const fn b(
    context: KeyContext,
    action: Action,
    keys: &'static [KeyChord],
    about: &'static str,
) -> Default {
    Default {
        context,
        action,
        keys,
        about,
    }
}

use Action as A;
use Key::{Backspace, Delete, Down, End, Enter, Esc, Home, Left, PageDown, PageUp, Right, Tab, Up};
use KeyContext as C;

/// Every default binding, grouped by context.
pub(super) const DEFAULTS: &[Default] = &[
    // §3.3
    b(C::Global, A::PlayPause, &[c(' ')], "Play / pause"),
    b(C::Global, A::Next, &[c('.'), c('>')], "Next track"),
    b(
        C::Global,
        A::Previous,
        &[c(','), c('<')],
        "Previous track (or restart the current one after 3 s)",
    ),
    b(C::Global, A::SeekForward, &[c(']')], "Seek forward"),
    b(C::Global, A::SeekBack, &[c('[')], "Seek back"),
    b(
        C::Global,
        A::SeekForwardLarge,
        &[c('}')],
        "Seek forward, large step",
    ),
    b(
        C::Global,
        A::SeekBackLarge,
        &[c('{')],
        "Seek back, large step",
    ),
    b(C::Global, A::VolumeUp, &[c('+'), c('=')], "Volume up"),
    b(C::Global, A::VolumeDown, &[c('-')], "Volume down"),
    b(C::Global, A::Mute, &[c('*')], "Mute / unmute"),
    b(
        C::Global,
        A::CycleRepeat,
        &[ctrl('r')],
        "Repeat: off → all → one",
    ),
    b(C::Global, A::Stop, &[ctrl('x')], "Stop"),
    b(C::Global, A::ShowLibrary, &[c('1')], "Library"),
    b(C::Global, A::ShowQueue, &[c('2')], "Queue"),
    b(C::Global, A::ShowPlaylists, &[c('3')], "Playlists"),
    b(C::Global, A::ShowSources, &[c('4')], "Sources"),
    b(C::Global, A::ShowSettings, &[c('5')], "Settings"),
    b(
        C::Global,
        A::ToggleDisplay,
        &[ctrl('f')],
        "Full screen ↔ inline",
    ),
    b(
        C::Global,
        A::ToggleLayout,
        &[ctrl('p')],
        "Compact ↔ expanded player",
    ),
    b(C::Global, A::Help, &[c('?')], "Help"),
    b(
        C::Global,
        A::ShowErrors,
        &[c('!')],
        "The errors reported this session",
    ),
    b(C::Global, A::Redraw, &[ctrl('l')], "Redraw"),
    b(C::Global, A::Suspend, &[ctrl('z')], "Suspend to the shell"),
    b(C::Global, A::Quit, &[c('q'), ctrl('c')], "Quit"),
    // §3.1: every list.
    b(C::List, A::Up, &[k(Up)], "Move up"),
    b(C::List, A::Down, &[k(Down)], "Move down"),
    b(C::List, A::PageUp, &[k(PageUp)], "Page up"),
    b(C::List, A::PageDown, &[k(PageDown)], "Page down"),
    b(C::List, A::Top, &[k(Home)], "First row"),
    b(C::List, A::Bottom, &[k(End)], "Last row"),
    b(C::List, A::QuickFind, &[c('/')], "Quick-find"),
    b(
        C::List,
        A::Back,
        &[k(Esc)],
        "Back: clear quick-find, then the selection",
    ),
    // §3.6
    b(
        C::Library,
        A::Activate,
        &[k(Enter)],
        "Play: add to the queue and start playing",
    ),
    b(C::Library, A::FocusLeft, &[k(Left)], "Pane to the left"),
    b(C::Library, A::FocusRight, &[k(Right)], "Pane to the right"),
    b(
        C::Library,
        A::SwitchFocus,
        &[k(Tab), shift(Tab)],
        "Filter bar ↔ panes",
    ),
    b(
        C::Library,
        A::Append,
        &[c('a')],
        "Add to the end of the queue",
    ),
    b(
        C::Library,
        A::Prepend,
        &[c('A')],
        "Add to the beginning of the queue",
    ),
    b(
        C::Library,
        A::PlayNext,
        &[c('i')],
        "Add after the current track",
    ),
    b(C::Library, A::CycleView, &[c('v')], "Cycle the entry style"),
    b(C::Library, A::Reveal, &[c('c')], "Reveal the playing track"),
    b(
        C::LibraryTracks,
        A::FileInfo,
        &[c('I')],
        "What the track's file holds",
    ),
    b(
        C::LibraryTracks,
        A::EditTags,
        &[c('e')],
        "Edit the track's tags",
    ),
    b(
        C::LibraryAlbums,
        A::EditTags,
        &[c('e')],
        "Edit the album's shared tags",
    ),
    b(
        C::LibraryArtists,
        A::EditTags,
        &[c('e')],
        "Rename the artist",
    ),
    b(
        C::Library,
        A::SaveFilter,
        &[c('w')],
        "Save the filter as a filter playlist",
    ),
    b(
        C::LibraryArtists,
        A::ToggleArtists,
        &[c('t')],
        "Album artists ↔ track artists",
    ),
    // §3.7
    b(C::Queue, A::Activate, &[k(Enter)], "Play the entry"),
    b(
        C::Queue,
        A::ExtendUp,
        &[ctrl_key(Up)],
        "Extend the selection up",
    ),
    b(
        C::Queue,
        A::ExtendDown,
        &[ctrl_key(Down)],
        "Extend the selection down",
    ),
    b(C::Queue, A::SelectAll, &[ctrl('a')], "Select all"),
    b(
        C::Queue,
        A::MoveUp,
        &[alt(Up), c('K')],
        "Move the selection up",
    ),
    b(
        C::Queue,
        A::MoveDown,
        &[alt(Down), c('J')],
        "Move the selection down",
    ),
    b(
        C::Queue,
        A::MoveToTop,
        &[alt(Home), c('T')],
        "Move the selection to the top",
    ),
    b(
        C::Queue,
        A::MoveToBottom,
        &[alt(End), c('B')],
        "Move the selection to the bottom",
    ),
    b(
        C::Queue,
        A::PlayNext,
        &[c('i')],
        "Move the selection to play next",
    ),
    b(
        C::Queue,
        A::Delete,
        &[c('d'), k(Delete)],
        "Remove the selection (undoable)",
    ),
    b(
        C::Queue,
        A::ClearQueue,
        &[c('C')],
        "Clear the queue (undoable)",
    ),
    b(
        C::Queue,
        A::Sort,
        &[c('s')],
        "Sort the selection (or the whole queue)",
    ),
    b(C::Queue, A::SaveQueue, &[c('w')], "Save as a playlist"),
    b(C::Queue, A::Undo, &[c('u')], "Undo the last edit"),
    b(C::Queue, A::Reveal, &[c('c')], "Reveal the playing track"),
    b(
        C::Queue,
        A::FileInfo,
        &[c('I')],
        "What the entry's file holds",
    ),
    b(
        C::Queue,
        A::CycleView,
        &[c('v')],
        "One-line ↔ two-line rows",
    ),
    // §3.8
    b(
        C::Playlists,
        A::Activate,
        &[k(Enter)],
        "Replace the queue and play",
    ),
    b(
        C::Playlists,
        A::Append,
        &[c('a')],
        "Add to the end of the queue",
    ),
    b(
        C::Playlists,
        A::Prepend,
        &[c('A')],
        "Add to the beginning of the queue",
    ),
    b(
        C::Playlists,
        A::PlayNext,
        &[c('i')],
        "Add after the current track",
    ),
    b(
        C::Playlists,
        A::FocusRight,
        &[k(Right)],
        "Focus the preview",
    ),
    b(C::Playlists, A::OpenFile, &[c('o')], "Open a playlist file"),
    b(C::Playlists, A::Rename, &[c('n')], "Rename"),
    b(
        C::Playlists,
        A::Delete,
        &[c('d'), k(Delete)],
        "Remove an opened playlist from the list (asks first)",
    ),
    b(
        C::Playlists,
        A::CycleView,
        &[c('v')],
        "Show / hide the preview",
    ),
    b(
        C::PlaylistPreview,
        A::Activate,
        &[k(Enter)],
        "Play from this track",
    ),
    b(
        C::PlaylistPreview,
        A::FocusLeft,
        &[k(Left)],
        "Back to the playlists",
    ),
    b(
        C::PlaylistPreview,
        A::Delete,
        &[c('d'), k(Delete)],
        "Delete the line from the playlist (written when you leave it)",
    ),
    b(
        C::PlaylistPreview,
        A::EditLine,
        &[c('e')],
        "Edit a filter playlist's line in the Library",
    ),
    b(
        C::PlaylistPreview,
        A::Undo,
        &[c('u')],
        "Undo the last change to the playlist's lines",
    ),
    // §3.9
    b(
        C::Sources,
        A::Activate,
        &[k(Enter)],
        "Open the Library filtered to the source",
    ),
    b(C::Sources, A::AddSource, &[c('a')], "Add a source"),
    b(
        C::Sources,
        A::Delete,
        &[c('d'), k(Delete)],
        "Remove the source (files are never touched)",
    ),
    b(C::Sources, A::Rescan, &[c('r')], "Rescan"),
    b(C::Sources, A::RescanAll, &[c('R')], "Rescan all sources"),
    b(
        C::Sources,
        A::FullRescan,
        &[c('F')],
        "Full rescan (every tag)",
    ),
    b(C::Sources, A::CancelScan, &[c('x')], "Cancel the scan"),
    b(
        C::Sources,
        A::MoveUp,
        &[alt(Up), c('K')],
        "Move up in priority",
    ),
    b(
        C::Sources,
        A::MoveDown,
        &[alt(Down), c('J')],
        "Move down in priority",
    ),
    b(C::Sources, A::Rename, &[c('n')], "Rename"),
    // §3.9a
    b(C::Settings, A::NextValue, &[k(Right)], "The next value"),
    b(
        C::Settings,
        A::PreviousValue,
        &[k(Left)],
        "The previous value",
    ),
    b(
        C::Settings,
        A::Activate,
        &[k(Enter)],
        "Flip an on/off setting, or choose a value from a list",
    ),
    b(
        C::Settings,
        A::ResetSetting,
        &[c('r')],
        "Back to the default",
    ),
    b(C::Settings, A::Undo, &[c('u')], "Undo the last change"),
    b(
        C::SettingsChooser,
        A::Activate,
        &[k(Enter)],
        "Keep this value",
    ),
    // §3.11
    b(C::Picker, A::Activate, &[k(Enter)], "Select and return"),
    b(C::Picker, A::EnterDir, &[k(Right)], "Into the directory"),
    b(
        C::Picker,
        A::ParentDir,
        &[k(Left), k(Backspace)],
        "Up to the parent directory",
    ),
    b(C::Picker, A::HomeDir, &[c('~')], "Home directory"),
    b(C::Picker, A::GoToPath, &[c('g')], "Type a path"),
    b(
        C::Picker,
        A::ToggleHidden,
        &[c('H')],
        "Show / hide hidden files",
    ),
    // Text fields (§3.6 filter keys apply to every field).
    b(C::TextInput, A::ClearLine, &[ctrl('u')], "Clear the line"),
    b(C::TextInput, A::DeleteWord, &[ctrl('w')], "Delete a word"),
    b(C::Filter, A::Submit, &[k(Enter)], "Back to the panes"),
    b(
        C::Filter,
        A::SwitchFocus,
        &[k(Tab), shift(Tab)],
        "Back to the panes",
    ),
    b(C::Filter, A::Back, &[k(Esc)], "Clear the filter"),
    b(C::Filter, A::Up, &[k(Up)], "Earlier filter"),
    b(C::Filter, A::Down, &[k(Down)], "Later filter"),
    b(
        C::QuickFindInput,
        A::Submit,
        &[k(Enter)],
        "Keep the narrowing",
    ),
    b(C::QuickFindInput, A::Back, &[k(Esc)], "Clear quick-find"),
    b(C::QuickFindInput, A::Up, &[k(Up)], "Previous match"),
    b(C::QuickFindInput, A::Down, &[k(Down)], "Next match"),
    b(C::Prompt, A::Submit, &[k(Enter)], "Accept"),
    b(C::Prompt, A::Back, &[k(Esc)], "Cancel"),
    b(C::PathPrompt, A::Complete, &[k(Tab)], "Complete the path"),
    // §3.12
    b(
        C::HelpOverlay,
        A::Submit,
        &[k(Enter)],
        "Run the highlighted command",
    ),
    b(C::HelpOverlay, A::Up, &[k(Up)], "Choose up"),
    b(C::HelpOverlay, A::Down, &[k(Down)], "Choose down"),
    b(C::HelpOverlay, A::Back, &[k(Esc)], "Close"),
    b(C::SavePlaylist, A::Submit, &[k(Enter)], "Save"),
    b(
        C::SavePlaylist,
        A::Up,
        &[k(Up)],
        "Pick an existing playlist",
    ),
    b(
        C::SavePlaylist,
        A::Down,
        &[k(Down)],
        "Pick an existing playlist",
    ),
    b(C::SavePlaylist, A::Back, &[k(Esc)], "Cancel"),
    // §3.6a
    b(C::TagForm, A::Submit, &[k(Enter)], "Save"),
    b(C::TagForm, A::Back, &[k(Esc)], "Cancel"),
    b(C::TagForm, A::Up, &[k(Up), shift(Tab)], "Previous field"),
    b(C::TagForm, A::Down, &[k(Down), k(Tab)], "Next field"),
    b(
        C::TagForm,
        A::RevertField,
        &[ctrl('o')],
        "Put the field back as it was",
    ),
    b(
        C::TagForm,
        A::RunCommand,
        &[ctrl('t')],
        "Run the track or album command",
    ),
    b(
        C::RenameArtist,
        A::RunCommand,
        &[ctrl('t')],
        "Run the album or track command",
    ),
    b(C::FileInfo, A::FileInfo, &[c('I')], "Close"),
    // Only `y` confirms: a reflexive Enter can't delete anything.
    b(C::Confirm, A::Confirm, &[c('y')], "Confirm"),
    b(C::Confirm, A::Cancel, &[c('n'), k(Esc)], "Cancel"),
    b(
        C::UpdatePlaylist,
        A::Replace,
        &[c('r')],
        "Replace its tracks",
    ),
    b(C::UpdatePlaylist, A::Append, &[c('a')], "Append the tracks"),
    b(C::UpdatePlaylist, A::Cancel, &[k(Esc)], "Cancel"),
    b(C::StopEditing, A::Discard, &[c('d')], "Discard the change"),
    b(C::StopEditing, A::Cancel, &[k(Esc)], "Keep editing"),
    // §3.7: the sort menu. Shift sorts descending.
    b(C::SortMenu, A::SortArtist, &[c('a')], "Artist"),
    b(C::SortMenu, A::SortAlbum, &[c('l')], "Album"),
    b(C::SortMenu, A::SortTitle, &[c('t')], "Title"),
    b(C::SortMenu, A::SortTrack, &[c('n')], "Track number"),
    b(C::SortMenu, A::SortYear, &[c('y')], "Year"),
    b(C::SortMenu, A::SortGenre, &[c('g')], "Genre"),
    b(
        C::SortMenu,
        A::SortArtistDescending,
        &[c('A')],
        "Artist, descending",
    ),
    b(
        C::SortMenu,
        A::SortAlbumDescending,
        &[c('L')],
        "Album, descending",
    ),
    b(
        C::SortMenu,
        A::SortTitleDescending,
        &[c('T')],
        "Title, descending",
    ),
    b(
        C::SortMenu,
        A::SortTrackDescending,
        &[c('N')],
        "Track number, descending",
    ),
    b(
        C::SortMenu,
        A::SortYearDescending,
        &[c('Y')],
        "Year, descending",
    ),
    b(
        C::SortMenu,
        A::SortGenreDescending,
        &[c('G')],
        "Genre, descending",
    ),
    b(C::SortMenu, A::Shuffle, &[c('r')], "Random (shuffle)"),
    b(C::SortMenu, A::Cancel, &[k(Esc)], "Cancel"),
];
