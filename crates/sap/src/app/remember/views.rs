// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The views' [`ViewMemory`] as the saved files have it: styles and what the Artists pane
//! lists are preferences; the filter and the selections are the session's.

use sap_core::model::{AlbumId, ArtistId, PlaylistId, SourceId, TrackId};
use sap_core::ports::ArtistView;
use sap_ui::memory::{Pick, ViewMemory};
use sap_ui::views::{EntryStyle, LibraryPane, QueueStyle};

use crate::config::{ArtistsView, Config};
use crate::session::{
    AllEntry, LibrarySession, Pane, Picked, Preferences, Rows, Session, Style, Styles,
};

/// Puts the views' preferences in `preferences`.
pub(super) fn save_preferences(memory: &ViewMemory, preferences: &mut Preferences) {
    let library = &memory.library;
    let [artists, albums, tracks] = library.styles.map(|style| style.map(style_out));
    preferences.styles = Styles {
        artists,
        albums,
        tracks,
        queue: memory.queue.style.map(|style| match style {
            QueueStyle::OneLine => Rows::OneLine,
            QueueStyle::TwoLine => Rows::TwoLine,
        }),
    };
    preferences.artists = library.artist_view.map(|view| match view {
        ArtistView::Album => ArtistsView::Album,
        ArtistView::Track => ArtistsView::Track,
    });
    preferences.preview = memory.playlists.preview;
}

/// Puts the views' part of the session in `session`.
pub(super) fn save_session(memory: &ViewMemory, session: &mut Session) {
    let library = &memory.library;
    session.library = LibrarySession {
        filter: library.filter.clone(),
        focus: library.focus.map(|pane| match pane {
            LibraryPane::Artists => Pane::Artists,
            LibraryPane::Albums => Pane::Albums,
            LibraryPane::Tracks => Pane::Tracks,
        }),
        artist: library.artist.map(|pick| picked(pick.map_id(|id| id.0))),
        album: library.album.map(|pick| picked(pick.map_id(|id| id.0))),
        track: library.track.map(|id| id.0),
    };
    session.playlist = memory.playlists.playlist.map(|id| id.0);
    session.source = memory.sources.source.map(|id| id.0);
}

/// What the views take back: the preferences always, the session's part when there's one.
/// What the Artists pane lists is the saved one only when the config says `"last"`
/// ([`Preferences::artists_for`]).
pub(super) fn recall(
    preferences: &Preferences,
    session: Option<&Session>,
    config: &Config,
) -> ViewMemory {
    let mut memory = ViewMemory::default();
    let styles = &preferences.styles;
    memory.library.styles = [styles.artists, styles.albums, styles.tracks].map(|style| {
        style.map(|style| match style {
            Style::Artwork => EntryStyle::Artwork,
            Style::Details => EntryStyle::Details,
            Style::Text => EntryStyle::Text,
        })
    });
    memory.queue.style = styles.queue.map(|rows| match rows {
        Rows::OneLine => QueueStyle::OneLine,
        Rows::TwoLine => QueueStyle::TwoLine,
    });
    memory.library.artist_view = Some(match preferences.artists_for(config.library.artists) {
        ArtistsView::Album => ArtistView::Album,
        ArtistsView::Track => ArtistView::Track,
    });
    memory.playlists.preview = preferences.preview;
    if let Some(session) = session {
        let library = &session.library;
        memory.library.filter.clone_from(&library.filter);
        memory.library.focus = library.focus.map(|pane| match pane {
            Pane::Artists => LibraryPane::Artists,
            Pane::Albums => LibraryPane::Albums,
            Pane::Tracks => LibraryPane::Tracks,
        });
        memory.library.artist = library.artist.map(|picked| pick(picked).map_id(ArtistId));
        memory.library.album = library.album.map(|picked| pick(picked).map_id(AlbumId));
        memory.library.track = library.track.map(TrackId);
        memory.playlists.playlist = session.playlist.map(PlaylistId);
        memory.sources.source = session.source.map(SourceId);
    }
    memory
}

const fn style_out(style: EntryStyle) -> Style {
    match style {
        EntryStyle::Artwork => Style::Artwork,
        EntryStyle::Details => Style::Details,
        EntryStyle::Text => Style::Text,
    }
}

const fn picked(pick: Pick<i64>) -> Picked {
    match pick {
        Pick::All => Picked::All(AllEntry::All),
        Pick::Row(id) => Picked::Row(id),
    }
}

const fn pick(picked: Picked) -> Pick<i64> {
    match picked {
        Picked::All(AllEntry::All) => Pick::All,
        Picked::Row(id) => Pick::Row(id),
    }
}
