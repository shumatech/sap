// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! What the views remember between runs (DESIGN.md §3.17): each view puts its part in a
//! [`ViewMemory`] ([`Component::remember`]) and takes it back at startup
//! ([`Component::recall`]). The app saves it with the session; `None` is nothing to say, and
//! leaves the view as it starts.
//!
//! [`Component::remember`]: crate::component::Component::remember
//! [`Component::recall`]: crate::component::Component::recall

use sap_core::model::{AlbumId, ArtistId, PlaylistId, SourceId, TrackId};
use sap_core::ports::ArtistView;

use crate::views::{EntryStyle, LibraryPane, QueueStyle};

/// A pane's selection when the pane starts with an *All* entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick<T> {
    /// The *All* entry.
    All,
    /// A row.
    Row(T),
}

impl<T> Pick<T> {
    /// The same pick, its row's id changed by `f`.
    #[must_use]
    pub fn map_id<U>(self, f: impl FnOnce(T) -> U) -> Pick<U> {
        match self {
            Self::All => Pick::All,
            Self::Row(id) => Pick::Row(f(id)),
        }
    }
}

/// Every view's part.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ViewMemory {
    /// The Library's.
    pub library: LibraryMemory,
    /// The Queue's.
    pub queue: QueueMemory,
    /// The Playlists view's.
    pub playlists: PlaylistsMemory,
    /// The Sources view's.
    pub sources: SourcesMemory,
}

/// The Library's: preferences (the styles, the artists listed) and session (the rest).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibraryMemory {
    /// Each pane's style (`v`): Artists, Albums, Tracks.
    pub styles: [Option<EntryStyle>; 3],
    /// Album or track artists (`t`).
    pub artist_view: Option<ArtistView>,
    /// The filter bar's text.
    pub filter: Option<String>,
    /// The focused pane.
    pub focus: Option<LibraryPane>,
    /// The Artists pane's selection.
    pub artist: Option<Pick<ArtistId>>,
    /// The Albums pane's.
    pub album: Option<Pick<AlbumId>>,
    /// The Tracks pane's.
    pub track: Option<TrackId>,
}

/// The Queue's: its row style. Its cursor is the queue's own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QueueMemory {
    /// One or two lines a row (`v`).
    pub style: Option<QueueStyle>,
}

/// The Playlists view's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlaylistsMemory {
    /// Whether the preview shows (`v`).
    pub preview: Option<bool>,
    /// The playlist selected.
    pub playlist: Option<PlaylistId>,
}

/// The Sources view's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourcesMemory {
    /// The source selected.
    pub source: Option<SourceId>,
}
