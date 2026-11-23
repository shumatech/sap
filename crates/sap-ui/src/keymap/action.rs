// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! What keys do, and where.

/// Defines an enum whose variants have names in `[keys]`.
macro_rules! named {
    (
        $(#[$meta:meta])* $vis:vis enum $name:ident {
            $($(#[$doc:meta])* $variant:ident = $text:literal,)*
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        $vis enum $name {
            $($(#[$doc])* $variant,)*
        }

        impl $name {
            /// Every one, in order.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];

            /// The name in `[keys]`.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)*
                }
            }

            /// The one with this name.
            #[must_use]
            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($text => Some(Self::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

named! {
    /// A command a key runs. The focused component decides what it means there (DESIGN.md
    /// §4.1: `KeyEvent` → `Keymap` → `Action` → component → `Intent`).
    pub enum Action {
        // Global (§3.3).
        /// Play or pause.
        PlayPause = "play_pause",
        /// The next track.
        Next = "next",
        /// The previous track, or the start of this one.
        Previous = "previous",
        /// Seek forward a small step.
        SeekForward = "seek_forward",
        /// Seek back a small step.
        SeekBack = "seek_back",
        /// Seek forward a large step.
        SeekForwardLarge = "seek_forward_large",
        /// Seek back a large step.
        SeekBackLarge = "seek_back_large",
        /// Volume up.
        VolumeUp = "volume_up",
        /// Volume down.
        VolumeDown = "volume_down",
        /// Mute or unmute.
        Mute = "mute",
        /// Repeat off → all → one.
        CycleRepeat = "cycle_repeat",
        /// Stop.
        Stop = "stop",
        /// Library mode.
        ShowLibrary = "show_library",
        /// Queue mode.
        ShowQueue = "show_queue",
        /// Playlists mode.
        ShowPlaylists = "show_playlists",
        /// Sources mode.
        ShowSources = "show_sources",
        /// Settings mode.
        ShowSettings = "show_settings",
        /// Full screen ↔ inline.
        ToggleDisplay = "toggle_display",
        /// Compact ↔ expanded player.
        ToggleLayout = "toggle_layout",
        /// The help overlay.
        Help = "help",
        /// The errors reported this session.
        ShowErrors = "show_errors",
        /// Redraw the screen.
        Redraw = "redraw",
        /// Suspend to the shell.
        Suspend = "suspend",
        /// Quit.
        Quit = "quit",

        // Lists and the verbs shared by modes (§3.1).
        /// Move up.
        Up = "up",
        /// Move down.
        Down = "down",
        /// A page up.
        PageUp = "page_up",
        /// A page down.
        PageDown = "page_down",
        /// The first row.
        Top = "top",
        /// The last row.
        Bottom = "bottom",
        /// Quick-find in the focused list.
        QuickFind = "quick_find",
        /// Back out: close, clear, cancel.
        Back = "back",
        /// Play, open or select.
        Activate = "activate",
        /// Add to the end of the queue.
        Append = "append",
        /// Add to the beginning of the queue.
        Prepend = "prepend",
        /// Add after the current track (in the queue: move there).
        PlayNext = "play_next",
        /// Delete or remove.
        Delete = "delete",
        /// Cycle the display style of the focused list.
        CycleView = "cycle_view",
        /// Reveal the playing track.
        Reveal = "reveal",
        /// Show what a track's file holds, read from the file (§3.6c); in File info, close it.
        FileInfo = "file_info",
        /// Rename.
        Rename = "rename",

        // Library (§3.6).
        /// Focus the pane to the left.
        FocusLeft = "focus_left",
        /// Focus the pane to the right.
        FocusRight = "focus_right",
        /// Move focus between the filter bar and the panes.
        SwitchFocus = "switch_focus",
        /// Album artists ↔ track artists.
        ToggleArtists = "toggle_artists",
        /// Edit the highlighted entry's tags (§3.6a).
        EditTags = "edit_tags",

        // Queue (§3.7) and Sources (§3.9).
        /// Extend the selection up.
        ExtendUp = "extend_up",
        /// Extend the selection down.
        ExtendDown = "extend_down",
        /// Select everything.
        SelectAll = "select_all",
        /// Move the selection up one.
        MoveUp = "move_up",
        /// Move the selection down one.
        MoveDown = "move_down",
        /// Move the selection to the top.
        MoveToTop = "move_to_top",
        /// Move the selection to the bottom.
        MoveToBottom = "move_to_bottom",
        /// Clear the queue.
        ClearQueue = "clear_queue",
        /// The sort menu.
        Sort = "sort",
        /// Save the queue as a playlist.
        SaveQueue = "save_queue",
        /// Save the Library's filter to a filter playlist.
        SaveFilter = "save_filter",
        /// Undo the last queue edit.
        Undo = "undo",

        // Playlists (§3.8).
        /// Open a playlist file.
        OpenFile = "open_file",
        /// Edit a filter playlist's line in the Library.
        EditLine = "edit_line",
        /// Drop the change to the line being edited.
        Discard = "discard",

        // Sources (§3.9).
        /// Add a source.
        AddSource = "add_source",
        /// Rescan the highlighted source.
        Rescan = "rescan",
        /// Rescan every source.
        RescanAll = "rescan_all",
        /// Re-read every tag of the highlighted source.
        FullRescan = "full_rescan",
        /// Cancel the running scan.
        CancelScan = "cancel_scan",

        // Settings (§3.9a).
        /// The setting's next value.
        NextValue = "next_value",
        /// The setting's previous value.
        PreviousValue = "previous_value",
        /// The setting back to its default.
        ResetSetting = "reset",

        // Tag dialogs (§3.6a).
        /// The field back to its original value.
        RevertField = "revert_field",
        /// Run the track or album command on the dialog's tracks (§3.6b).
        RunCommand = "run_command",

        // File picker (§3.11).
        /// Into the highlighted directory.
        EnterDir = "enter_dir",
        /// Up to the parent directory.
        ParentDir = "parent_dir",
        /// The home directory.
        HomeDir = "home_dir",
        /// Type a path.
        GoToPath = "go_to_path",
        /// Show or hide hidden files.
        ToggleHidden = "toggle_hidden",
        /// Complete the path typed so far.
        Complete = "complete",

        // Text fields and overlays.
        /// Accept what's typed or highlighted.
        Submit = "submit",
        /// Clear the line.
        ClearLine = "clear_line",
        /// Delete the word before the cursor.
        DeleteWord = "delete_word",
        /// Confirm a dialog.
        Confirm = "confirm",
        /// Cancel a dialog.
        Cancel = "cancel",
        /// Replace a playlist's tracks.
        Replace = "replace",

        // The sort menu (§3.7).
        /// By artist.
        SortArtist = "sort_artist",
        /// By album.
        SortAlbum = "sort_album",
        /// By title.
        SortTitle = "sort_title",
        /// By disc and track number.
        SortTrack = "sort_track",
        /// By year.
        SortYear = "sort_year",
        /// By genre.
        SortGenre = "sort_genre",
        /// By artist, descending.
        SortArtistDescending = "sort_artist_descending",
        /// By album, descending.
        SortAlbumDescending = "sort_album_descending",
        /// By title, descending.
        SortTitleDescending = "sort_title_descending",
        /// By disc and track number, descending.
        SortTrackDescending = "sort_track_descending",
        /// By year, descending.
        SortYearDescending = "sort_year_descending",
        /// By genre, descending.
        SortGenreDescending = "sort_genre_descending",
        /// Shuffle.
        Shuffle = "shuffle",
    }
}

named! {
    /// Where keys are looked up. Each context but [`KeyContext::Global`] has a parent, and a key
    /// a context doesn't bind is looked up in its parent: pane → mode → list → global.
    pub enum KeyContext {
        /// Everywhere, including inline mode.
        Global = "global",
        /// Every list: movement, quick-find and backing out.
        List = "list",
        /// Library mode.
        Library = "library",
        /// The Library's artists pane.
        LibraryArtists = "library.artists",
        /// The Library's albums pane.
        LibraryAlbums = "library.albums",
        /// The Library's tracks pane.
        LibraryTracks = "library.tracks",
        /// Queue mode.
        Queue = "queue",
        /// Playlists mode.
        Playlists = "playlists",
        /// The playlist preview pane.
        PlaylistPreview = "playlists.preview",
        /// Sources mode.
        Sources = "sources",
        /// Settings mode.
        Settings = "settings",
        /// Settings' chooser of a setting's value.
        SettingsChooser = "settings.chooser",
        /// The file picker.
        Picker = "picker",
        /// Any text field: printable keys go to the field.
        TextInput = "text",
        /// The Library's filter bar.
        Filter = "filter",
        /// Quick-find's query.
        QuickFindInput = "quick_find",
        /// A one-line prompt (rename, go to path).
        Prompt = "prompt",
        /// The file picker's "type a path" prompt.
        PathPrompt = "path_prompt",
        /// The help overlay's search.
        HelpOverlay = "help",
        /// Save the queue as a playlist.
        SavePlaylist = "save_playlist",
        /// A yes-or-no dialog.
        Confirm = "confirm",
        /// The queue's sort menu.
        SortMenu = "sort",
        /// Replace or append to an existing playlist.
        UpdatePlaylist = "update_playlist",
        /// Stop editing a filter playlist's line, dropping the change.
        StopEditing = "stop_editing",
        /// The errors reported this session.
        Errors = "errors",
        /// What a file holds (§3.6c).
        FileInfo = "file_info",
        /// A tag dialog's fields.
        TagForm = "tag_form",
        /// *Rename artist*'s prompt.
        RenameArtist = "rename_artist",
    }
}

impl KeyContext {
    /// Where keys this context doesn't bind are looked up next.
    #[must_use]
    pub const fn parent(self) -> Option<Self> {
        Some(match self {
            Self::Global => return None,
            Self::List
            | Self::TextInput
            | Self::Confirm
            | Self::SortMenu
            | Self::UpdatePlaylist
            | Self::StopEditing => Self::Global,
            Self::Library
            | Self::Queue
            | Self::Playlists
            | Self::PlaylistPreview
            | Self::Sources
            | Self::Settings
            | Self::SettingsChooser
            | Self::Picker
            | Self::Errors
            | Self::FileInfo => Self::List,
            Self::LibraryArtists | Self::LibraryAlbums | Self::LibraryTracks => Self::Library,
            Self::Filter
            | Self::QuickFindInput
            | Self::Prompt
            | Self::HelpOverlay
            | Self::SavePlaylist
            | Self::TagForm => Self::TextInput,
            Self::PathPrompt | Self::RenameArtist => Self::Prompt,
        })
    }

    /// This context and its parents, nearest first.
    pub fn chain(self) -> impl Iterator<Item = Self> {
        std::iter::successors(Some(self), |context| context.parent())
    }

    /// Whether printable keys go to a text field here.
    #[must_use]
    pub fn is_text(self) -> bool {
        self.chain().any(|context| context == Self::TextInput)
    }
}
