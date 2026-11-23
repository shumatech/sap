// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The manager area's views (DESIGN.md §4.4 `views`). Each keeps only UI state (scroll, styles,
//! quick-find): what it shows comes from the [`ViewCtx`](crate::component::ViewCtx), and what it
//! changes goes to the app as an [`Intent`](crate::intent::Intent).

mod errors;
mod file_info;
mod help;
mod library;
mod picker;
mod playlists;
mod queue;
mod save_dialog;
mod settings;
mod sources;

pub use errors::ErrorsView;
pub use file_info::FileInfoDialog;
pub use help::{HelpOutcome, HelpOverlay};
pub use library::{Enter, EntryStyle, LibraryOptions, LibraryPane, LibraryView};
pub use picker::{FilePickerView, PickerOutcome, Places, tilde};
pub use playlists::PlaylistsView;
pub use queue::{QueueStyle, QueueView};
pub use settings::{Applies, Choice, Sample, SettingKind, SettingRow, SettingsView};
pub use sources::SourcesView;

/// The most genres a Library or Queue row shows, `+N` for the rest (DESIGN.md §3.6, *Genres*).
const LIST_GENRES: usize = 2;
