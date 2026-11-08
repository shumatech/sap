// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! What the player is doing: a snapshot shared by the engine, the UI and media controls.

use std::time::Duration;

use crate::queue::EntryId;

/// Whether anything is playing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum PlayState {
    /// Nothing is loaded.
    #[default]
    Stopped,
    /// A track is playing.
    Playing,
    /// A track is loaded and paused.
    Paused,
}

/// The player's state at a moment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayerStatus {
    /// Playing, paused or stopped.
    pub state: PlayState,
    /// The queue entry loaded, if any.
    pub entry: Option<EntryId>,
    /// How far into the entry's track playback is.
    pub position: Duration,
    /// The track's length, when its format records it.
    pub duration: Option<Duration>,
    /// The volume, 0 to 100 %.
    pub volume: u8,
    /// Whether the sound is muted (the volume is kept).
    pub muted: bool,
}
