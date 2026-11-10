// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! What the component and screen tests share: a [`ViewCtx`] and what it borrows, and tracks.

use std::sync::Arc;
use std::time::Duration;

use sap_core::model::{
    AlbumRow, ArtistRow, AudioProperties, BitrateMode, Codec, Locator, SourceRow, Track, TrackRow,
};
use sap_core::ports::{
    ArtistScope, ArtistView, Browse, LibraryError, LibraryRead, Totals, TrackSet,
};
use sap_core::queue::{PlayQueue, QueueOp};
use sap_core::status::{PlayState, PlayerStatus};

use crate::component::{UiState, ViewCtx};
use crate::keymap::Keymap;
use crate::theme::{Icons, Theme};

/// A library with nothing in it.
pub(crate) struct NoLibrary;

impl LibraryRead for NoLibrary {
    fn sources(&self) -> Result<Vec<SourceRow>, LibraryError> {
        Ok(Vec::new())
    }

    fn artists(&self, _: ArtistView, _: &Browse) -> Result<Vec<ArtistRow>, LibraryError> {
        Ok(Vec::new())
    }

    fn albums(&self, _: ArtistScope, _: &Browse) -> Result<Vec<AlbumRow>, LibraryError> {
        Ok(Vec::new())
    }

    fn track_rows(&self, _: &TrackSet, _: &Browse) -> Result<Vec<TrackRow>, LibraryError> {
        Ok(Vec::new())
    }

    fn tracks(&self, _: &TrackSet, _: &Browse) -> Result<Vec<Track>, LibraryError> {
        Ok(Vec::new())
    }

    fn totals(&self, _: ArtistView, _: ArtistScope, _: &Browse) -> Result<Totals, LibraryError> {
        Ok(Totals::default())
    }
}

/// Everything a [`ViewCtx`] borrows.
pub(crate) struct World {
    pub(crate) queue: PlayQueue,
    pub(crate) status: PlayerStatus,
    pub(crate) theme: Theme,
    pub(crate) icons: Icons,
    pub(crate) keymap: Keymap,
    pub(crate) ui: UiState,
}

impl World {
    pub(crate) fn new() -> Self {
        Self {
            queue: PlayQueue::new(),
            status: PlayerStatus::default(),
            theme: Theme::default(),
            icons: Icons::default(),
            keymap: Keymap::defaults(),
            ui: UiState::default(),
        }
    }

    /// With two tracks queued and the first playing.
    pub(crate) fn playing() -> Self {
        let mut world = Self::new();
        let mut track = Track::untagged(
            Locator::File("/music/Rush/Moving Pictures/01 Tom Sawyer.flac".into()),
            AudioProperties::new(Codec::Flac),
        );
        track.title = Some("Tom Sawyer".into());
        track.artist = Some("Rush".into());
        track.album = Some("Moving Pictures".into());
        track.year = Some(1981);
        track.track_no = Some(1);
        let other = Track {
            title: Some("Red Barchetta".into()),
            ..track.clone()
        };
        let ids = world
            .queue
            .apply(QueueOp::Append(vec![Arc::new(track), Arc::new(other)]));
        world.play(0, Duration::from_secs(62));
        world.status.entry = Some(ids[0]);
        world.status.duration = Some(Duration::from_secs(276));
        world
    }

    /// With the §3.7 mockup's twelve tracks queued and nothing playing.
    pub(crate) fn queued() -> Self {
        let mut world = Self::new();
        world.queue.apply(QueueOp::Append(
            queue_tracks().into_iter().map(Arc::new).collect(),
        ));
        world
    }

    /// Plays the entry at `index`, `position` in.
    pub(crate) fn play(&mut self, index: usize, position: Duration) {
        let entry = &self.queue.entries()[index];
        let (id, duration) = (entry.id, entry.track.duration);
        self.queue.set_current(Some(id));
        self.status = PlayerStatus {
            state: PlayState::Playing,
            entry: Some(id),
            position,
            duration,
            volume: 80,
            muted: false,
        };
    }

    pub(crate) fn ctx(&self) -> ViewCtx<'_> {
        ViewCtx {
            queue: &self.queue,
            status: &self.status,
            playing: self.status.entry.and_then(|id| self.queue.get(id)),
            library: &NoLibrary,
            theme: &self.theme,
            icons: &self.icons,
            keymap: &self.keymap,
            ui: &self.ui,
            art: None,
        }
    }
}

/// The §3.7 mockup's queue.
pub(crate) fn queue_tracks() -> Vec<Track> {
    let flac = AudioProperties {
        bit_depth: Some(16),
        sample_rate: Some(44_100),
        ..AudioProperties::new(Codec::Flac)
    };
    let mp3 = AudioProperties {
        bitrate_kbps: Some(245),
        bitrate_mode: BitrateMode::Variable,
        sample_rate: Some(44_100),
        ..AudioProperties::new(Codec::Mp3)
    };
    let album = |artist: &str, album: &str, year: i32, genre: &str, audio: &AudioProperties| {
        let (artist, album, genre, audio) = (
            artist.to_owned(),
            album.to_owned(),
            genre.to_owned(),
            audio.clone(),
        );
        move |number: u32, title: &str, seconds: u64| {
            let path = format!("/music/{artist}/{album}/{number:02} {title}.flac");
            Track {
                title: Some(title.to_owned()),
                artist: Some(artist.clone()),
                album: Some(album.clone()),
                year: Some(year),
                genre: Some(genre.clone()),
                track_no: Some(number),
                duration: Some(Duration::from_secs(seconds)),
                ..Track::untagged(Locator::File(path.into()), audio.clone())
            }
        }
    };
    let floyd = album(
        "Pink Floyd",
        "The Dark Side of the Moon",
        1973,
        "Progressive Rock",
        &mp3,
    );
    let rush = album("Rush", "Moving Pictures", 1981, "Rock", &flac);
    let zeppelin = album("Led Zeppelin", "Physical Graffiti", 1975, "Rock", &flac);
    let houses = album("Led Zeppelin", "Houses of the Holy", 1973, "Rock", &flac);
    let parsons = album(
        "The Alan Parsons Project",
        "Eye in the Sky",
        1982,
        "Progressive Rock",
        &flac,
    );
    vec![
        floyd(1, "Speak to Me", 73),
        floyd(2, "Breathe (In the Air)", 163),
        floyd(3, "On the Run", 216),
        floyd(4, "Time", 413),
        rush(1, "Tom Sawyer", 276),
        rush(2, "Red Barchetta", 370),
        rush(3, "YYZ", 266),
        rush(4, "Limelight", 261),
        zeppelin(2, "Kashmir", 517),
        zeppelin(5, "Ten Years Gone", 392),
        houses(2, "The Song Remains the Same (missing)", 329),
        parsons(1, "Sirius / Eye in the Sky", 385),
    ]
}
