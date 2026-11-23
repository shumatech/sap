// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! What views ask the app to do (DESIGN.md §4.1: `Action` → component → `Intent` → `App`).
//!
//! Views never call services. They return intents, and the app's executor turns them into
//! state changes and service commands. More arrive with the views that need them (sources,
//! playlists, deleting files).

use std::path::PathBuf;
use std::time::Duration;

use sap_core::model::{AlbumId, ArtistId, Locator, PlaylistId, SourceId, TagEdit, TrackId};
use sap_core::ports::{ArtistScope, Browse, PreviewLine, TrackSet};
use sap_core::queue::{EntryId, Move, RepeatMode, SortKey};

/// The manager area's modes, in tab order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ManagerMode {
    /// Browse the library (`1`).
    #[default]
    Library,
    /// The play queue (`2`).
    Queue,
    /// Saved playlists (`3`).
    Playlists,
    /// Music sources (`4`).
    Sources,
    /// The common config settings (`5`).
    Settings,
}

impl ManagerMode {
    /// Every mode, in tab order.
    pub const ALL: [Self; 5] = [
        Self::Library,
        Self::Queue,
        Self::Playlists,
        Self::Sources,
        Self::Settings,
    ];

    /// The tab's name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Library => "Library",
            Self::Queue => "Queue",
            Self::Playlists => "Playlists",
            Self::Sources => "Sources",
            Self::Settings => "Settings",
        }
    }

    /// Its place in tab order.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Library => 0,
            Self::Queue => 1,
            Self::Playlists => 2,
            Self::Sources => 3,
            Self::Settings => 4,
        }
    }
}

/// A change asked for in Settings mode, to the setting with the key given.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SettingEdit {
    /// Its next value (`→`, and `⏎` on an on/off).
    Next(&'static str),
    /// Its previous value (`←`).
    Previous(&'static str),
    /// Back to its default (`r`).
    Reset(&'static str),
    /// The last change made in Settings, undone (`u`).
    Undo,
    /// This value, typed (a duration): a change like a step's.
    Set(&'static str, String),
    /// This value, tried from the chooser: applied, but not a change of its own for `u`.
    Try(&'static str, String),
    /// The chooser's value kept (`⏎`): one change for `u`, from the value it had before it
    /// opened, given here.
    Keep(&'static str, String),
}

/// Playback controls (DESIGN.md §3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Transport {
    /// Play or pause.
    PlayPause,
    /// The next track.
    Next,
    /// The previous track, or the start of this one after 3 s.
    Previous,
    /// Seek forward a small step (`playback.seek_small`).
    SeekForward,
    /// Seek back a small step.
    SeekBack,
    /// Seek forward a large step (`playback.seek_large`).
    SeekForwardLarge,
    /// Seek back a large step.
    SeekBackLarge,
    /// Seek to this far into the track (a click on the position bar).
    SeekTo(Duration),
    /// Volume up 5 %.
    VolumeUp,
    /// Volume down 5 %.
    VolumeDown,
    /// Mute or unmute.
    Mute,
    /// Repeat off → all → one.
    CycleRepeat,
    /// Repeat this way (a media controller's loop status).
    SetRepeat(RepeatMode),
    /// The volume to this, 0–100 % (a media controller's).
    SetVolume(u8),
    /// Stop.
    Stop,
}

/// A change to the queue's cursor or block selection (DESIGN.md §3.7). These aren't edits:
/// undo doesn't record them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QueueSelect {
    /// The cursor to this row, clearing the block selection.
    To(usize),
    /// The cursor this many rows on, extending the block selection.
    Extend(isize),
    /// Every entry.
    All,
    /// Just the cursor's row.
    Clear,
}

/// An undoable change to the queue's entries from the Queue view (DESIGN.md §3.7). Each applies
/// to the block selection, or the cursor's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QueueEdit {
    /// Move the selection.
    Move(Move),
    /// Remove the selection.
    Remove,
    /// Remove everything.
    Clear,
    /// Sort the selection, or the whole queue.
    Sort(QueueSort),
    /// Undo the last edit.
    Undo,
}

/// How the sort menu sorts (DESIGN.md §3.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QueueSort {
    /// By `key`, high to low if `descending`.
    By {
        /// What to sort by. A [`SortKey::Random`] shuffles with its own seed.
        key: SortKey,
        /// High to low.
        descending: bool,
    },
    /// A shuffle, from a seed the app picks.
    Shuffle,
}

/// Tracks from the Library (DESIGN.md §3.6): a set, read as the view browses it, so the filter
/// bar applies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryTracks {
    /// Which tracks.
    pub set: TrackSet,
    /// The view's copies and filter.
    pub browse: Browse,
}

/// Where tracks go in the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Where {
    /// At the end (`a`).
    End,
    /// At the beginning (`A`).
    Start,
    /// Right after the current track (`i`).
    Next,
    /// Instead of everything.
    Replace,
}

/// Where the queue is saved (DESIGN.md §3.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveTo {
    /// A new playlist by this name, in the playlist directory.
    New(String),
    /// Over a playlist's tracks, or after them if `append`: asked first.
    Update {
        /// The playlist.
        into: SaveInto,
        /// After its tracks, not instead of them.
        append: bool,
    },
    /// A filter over the filter playlist's line being edited.
    Line(LineEdit),
}

/// A filter playlist's line being edited in the Library (DESIGN.md §3.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineEdit {
    /// The playlist.
    pub playlist: PlaylistId,
    /// Its name.
    pub name: String,
    /// Which of its filters it is, counting from 1, as the preview numbers them.
    pub number: usize,
    /// How many filters it has.
    pub count: usize,
    /// Its line in the file, counting from 1.
    pub line: usize,
    /// What the line holds.
    pub text: String,
}

impl LineEdit {
    /// `line 1 of 4 · Seventies Rock`.
    #[must_use]
    pub fn label(&self) -> String {
        format!("line {} of {} · {}", self.number, self.count, self.name)
    }
}

/// A playlist the queue or a filter is saved into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveInto {
    /// One that's listed.
    Playlist(PlaylistId),
    /// A file in the playlist directory that isn't listed: it is once it's saved.
    File(PathBuf),
}

/// Why the file picker is open (DESIGN.md §3.11), which decides what it lists and selects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PickerPurpose {
    /// Sources → add: a directory.
    AddSource,
    /// Playlists → open: an `*.m3u` or `*.m3u8` file.
    OpenPlaylist,
}

impl PickerPurpose {
    /// What the tab bar's breadcrumb calls it.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::AddSource => "Add source",
            Self::OpenPlaylist => "Open playlist",
        }
    }
}

/// A file picker to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickerRequest {
    /// What it's for.
    pub purpose: PickerPurpose,
    /// Where it starts; `None` for the purpose's usual place.
    pub start: Option<PathBuf>,
}

/// What a tag dialog is on, for a track or album command (DESIGN.md §3.6b).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandTarget {
    /// *Edit track*'s track.
    Track(TrackId),
    /// *Edit album*'s album: all of its tracks.
    Album(AlbumId),
    /// *Rename artist*'s artist, as the Artists view lists it: an album artist's albums, or a
    /// track artist's tracks.
    Artist(ArtistScope),
}

/// The track and album commands set in the config, empty for none (DESIGN.md §3.6b).
#[derive(Debug, Clone, Copy, Default)]
pub struct Commands<'a> {
    /// `library.track_command`.
    pub track: &'a str,
    /// `library.album_command`.
    pub album: &'a str,
}

impl<'a> Commands<'a> {
    /// The command `Ctrl-T` runs on `target`, and whether it's the album command: an album or
    /// artist takes the album command first; a track takes only the track command.
    #[must_use]
    pub fn pick(&self, target: CommandTarget) -> Option<(&'a str, bool)> {
        let set = |command: &str| !command.trim().is_empty();
        match target {
            CommandTarget::Track(_) => set(self.track).then_some((self.track, false)),
            CommandTarget::Album(_) | CommandTarget::Artist(_) if set(self.album) => {
                Some((self.album, true))
            }
            CommandTarget::Album(_) | CommandTarget::Artist(_) => {
                set(self.track).then_some((self.track, false))
            }
        }
    }

    /// What `Ctrl-T` would run on `target`, by the command's first word (`rsgain`, without its
    /// directory); `None` when nothing would.
    #[must_use]
    pub fn name(&self, target: CommandTarget) -> Option<&'a str> {
        let (command, _) = self.pick(target)?;
        Some(command_name(command))
    }

    /// Whether either command is set.
    #[must_use]
    pub fn any(&self) -> bool {
        !self.track.trim().is_empty() || !self.album.trim().is_empty()
    }
}

/// What `command` runs, by its first word without its directory: `rsgain` for
/// `/usr/bin/rsgain custom -s i "$path"`.
#[must_use]
pub fn command_name(command: &str) -> &str {
    let word = command.split_whitespace().next().unwrap_or_default();
    word.rsplit('/').next().unwrap_or(word)
}

/// What the app is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    /// Quit, saving state.
    Quit,
    /// A change to a setting (DESIGN.md §3.9a).
    Setting(SettingEdit),
    /// Show a mode in the manager area (from inline mode, in full screen).
    Show(ManagerMode),
    /// Full screen ↔ inline.
    ToggleDisplay,
    /// Compact ↔ expanded player.
    ToggleLayout,
    /// Redraw everything, and probe the terminal's graphics again.
    Redraw,
    /// Suspend to the shell.
    Suspend,
    /// A playback control.
    Transport(Transport),
    /// Move the queue's cursor or block selection.
    QueueSelect(QueueSelect),
    /// Edit the queue.
    QueueEdit(QueueEdit),
    /// Play this queue entry from its start.
    PlayEntry(EntryId),
    /// Open the file picker over the current mode. The screen takes this one itself.
    OpenPicker(PickerRequest),
    /// The file picker chose `path` for `purpose`.
    Picked {
        /// What it was for.
        purpose: PickerPurpose,
        /// The directory or file chosen.
        path: PathBuf,
    },
    /// Show the Library filtered by this (`source="~/Music"`). The screen gives the Library the
    /// filter, and the app shows it.
    Browse(String),
    /// Scan a source again, or every source.
    Rescan {
        /// The source, or `None` for all.
        source: Option<SourceId>,
        /// Read every file again, not only new and changed ones.
        full: bool,
    },
    /// Stop the scan under way and those waiting.
    CancelScan,
    /// Add a folder as a source, merging the sources inside it if `merge`.
    AddSource {
        /// The folder.
        path: PathBuf,
        /// Merge the sources it contains into it.
        merge: bool,
    },
    /// Remove a source and its tracks; its files stay.
    RemoveSource(SourceId),
    /// Rename a source; an empty name goes back to its location.
    RenameSource(SourceId, String),
    /// Put the sources in this priority order.
    ReorderSources(Vec<SourceId>),
    /// Save a filter the Library used to its history.
    RememberFilter(String),
    /// Add tracks to the queue, undoably.
    Enqueue {
        /// The tracks.
        tracks: LibraryTracks,
        /// Where they go.
        at: Where,
    },
    /// Add tracks to the queue, undoably, and play them: from the added copy of `from` if it's
    /// given and there, else from the first.
    Play {
        /// The tracks.
        tracks: LibraryTracks,
        /// Where they go.
        at: Where,
        /// The track to start with.
        from: Option<TrackId>,
    },
    /// Rename a playlist's file, keeping its folder and extension.
    RenamePlaylist {
        /// The playlist.
        playlist: PlaylistId,
        /// Its new name, without the extension.
        name: String,
    },
    /// Take a playlist off the list. Its file stays.
    RemovePlaylist(PlaylistId),
    /// Save the queue's tracks as a playlist.
    SaveQueue(SaveTo),
    /// Save a Library filter to a filter playlist (DESIGN.md §3.8).
    SaveFilter {
        /// The filter, as typed.
        filter: String,
        /// Where it goes.
        to: SaveTo,
    },
    /// Write tag edits to library tracks, and to their other copies (DESIGN.md §3.6a).
    EditTags {
        /// The tracks.
        tracks: Vec<TrackId>,
        /// The edits, the same for each.
        edits: Vec<TagEdit>,
    },
    /// Rename an artist across the library: each album artist, artist and credited artist
    /// value that is its name (DESIGN.md §3.6a).
    RenameArtist {
        /// The artist.
        artist: ArtistId,
        /// The new name.
        name: String,
    },
    /// Run the track or album command on what a tag dialog was on (DESIGN.md §3.6b): at once
    /// for one run, else after asking.
    RunCommand(CommandTarget),
    /// The answer to running a command more than once: run it, or not.
    ConfirmCommand(bool),
    /// Say this in a toast: why a key did nothing.
    Notify(String),
    /// Read what a file holds for File info (DESIGN.md §3.6c), off the UI thread. The result
    /// comes back to the view that asked as [`ViewCommand::FileInfo`].
    ///
    /// [`ViewCommand::FileInfo`]: crate::component::ViewCommand::FileInfo
    Inspect(Locator),
    /// Edit a filter playlist's line in the Library. The screen gives the Library the line, and
    /// the app shows it.
    EditFilterLine(LineEdit),
    /// Delete a playlist's entry (an M3U's track, a filter playlist's filter): its file is
    /// written when the Playlists view is done with it (DESIGN.md §3.8).
    DeleteEntry {
        /// The playlist.
        playlist: PlaylistId,
        /// The entry, counting from 0, as the preview shows it.
        index: usize,
        /// What the preview showed there.
        was: PreviewLine,
    },
    /// Write a playlist's held changes to its file: the Playlists view's cursor left it.
    WriteHeld(PlaylistId),
    /// Undo a playlist's last line change, a delete or a line saved over (DESIGN.md §3.8).
    UndoLineChange(PlaylistId),
    /// Add a playlist's tracks to the queue, undoably.
    EnqueuePlaylist {
        /// The playlist.
        playlist: PlaylistId,
        /// Where they go.
        at: Where,
    },
    /// Add a playlist's tracks to the queue, undoably, and play them: from the entry at `from`
    /// (its index in the playlist) if it's given, or the next after it that could be queued,
    /// else from the first.
    PlayPlaylist {
        /// The playlist.
        playlist: PlaylistId,
        /// Where they go.
        at: Where,
        /// The entry to start with.
        from: Option<usize>,
    },
}
