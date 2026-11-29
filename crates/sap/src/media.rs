// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Media controls (DESIGN.md §3.18): what desktop widgets, `playerctl` and the media keys ask
//! of sap, and what sap tells them about the track playing.
//!
//! The adapter (MPRIS on Linux) sends a [`MediaEvent`] as [`AppEvent::Media`]; the app turns it
//! into the intent its key would be ([`MediaEvent::intent`]). After each update the app hands
//! the adapter a [`MediaState`] when it's changed, the position, and the position again when it
//! jumped ([`MediaControls::seeked`]).
//!
//! [`AppEvent::Media`]: crate::app::AppEvent::Media

#[cfg(all(feature = "mpris", target_os = "linux"))]
mod mpris;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use sap_core::queue::{EntryId, QueueEntry, RepeatMode};
use sap_core::status::{PlayState, PlayerStatus};
use sap_ui::component::UiState;
use sap_ui::intent::{Intent, Transport};

#[cfg(all(feature = "mpris", target_os = "linux"))]
pub use mpris::MprisControls;

/// A change of position more than this from where playing on would have put it is a seek.
const SEEK_SLACK: Duration = Duration::from_secs(1);

/// What a media controller asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaEvent {
    /// Play; nothing if already playing.
    Play,
    /// Pause; nothing unless playing.
    Pause,
    /// Play or pause.
    PlayPause,
    /// Stop.
    Stop,
    /// The next track.
    Next,
    /// The previous track.
    Previous,
    /// Seek forward or back by `by` (MPRIS's `Seek`). Past the end is the next track.
    SeekBy {
        /// Forward, or back.
        forward: bool,
        /// How far.
        by: Duration,
    },
    /// Seek to `to` in `entry` (MPRIS's `SetPosition`): nothing unless it's still the one
    /// playing and `to` is inside it.
    SetPosition {
        /// The entry it was asked for.
        entry: EntryId,
        /// Where.
        to: Duration,
    },
    /// The volume, 0–100 %.
    SetVolume(u8),
    /// The repeat mode (MPRIS's loop status).
    SetRepeat(RepeatMode),
    /// Show sap: full screen, from inline.
    Raise,
    /// Quit.
    Quit,
}

impl MediaEvent {
    /// The intent for this, given the player's `status` and whether the screen is `inline`.
    #[must_use]
    pub fn intent(&self, status: &PlayerStatus, inline: bool) -> Option<Intent> {
        let transport = |transport| Some(Intent::Transport(transport));
        let loaded = status.entry.is_some() && status.state != PlayState::Stopped;
        match *self {
            Self::Play if status.state == PlayState::Playing => None,
            Self::Pause if status.state != PlayState::Playing => None,
            Self::Play | Self::Pause | Self::PlayPause => transport(Transport::PlayPause),
            Self::Stop => transport(Transport::Stop),
            Self::Next => transport(Transport::Next),
            Self::Previous => transport(Transport::Previous),
            Self::SeekBy { .. } | Self::SetPosition { .. } if !loaded => None,
            Self::SeekBy { forward: true, by } => {
                let to = status.position.saturating_add(by);
                match status.duration {
                    Some(duration) if to >= duration => transport(Transport::Next),
                    _ => transport(Transport::SeekTo(to)),
                }
            }
            Self::SeekBy { forward: false, by } => {
                transport(Transport::SeekTo(status.position.saturating_sub(by)))
            }
            Self::SetPosition { entry, to } => {
                let inside = status.duration.is_none_or(|duration| to <= duration);
                (status.entry == Some(entry) && inside)
                    .then_some(Intent::Transport(Transport::SeekTo(to)))
            }
            Self::SetVolume(volume) => transport(Transport::SetVolume(volume.min(100))),
            Self::SetRepeat(repeat) => transport(Transport::SetRepeat(repeat)),
            Self::Raise => inline.then_some(Intent::ToggleDisplay),
            Self::Quit => Some(Intent::Quit),
        }
    }
}

/// Playing, paused or stopped, as a controller shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MediaStatus {
    /// Nothing loaded.
    #[default]
    Stopped,
    /// Playing.
    Playing,
    /// Paused.
    Paused,
}

/// The track loaded, as a controller shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaTrack {
    /// The queue entry, which names it (MPRIS's track id).
    pub entry: EntryId,
    /// The title, or the file name.
    pub title: String,
    /// Each credited artist, or the artist as written when there's no list.
    pub artists: Vec<String>,
    /// The album.
    pub album: Option<String>,
    /// The album artist.
    pub album_artist: Option<String>,
    /// The track number.
    pub track_no: Option<u32>,
    /// The disc number.
    pub disc_no: Option<u32>,
    /// The genres.
    pub genres: Vec<String>,
    /// The length.
    pub length: Option<Duration>,
    /// The file.
    pub file: Option<PathBuf>,
}

impl MediaTrack {
    /// `entry`'s track, its album with its edition when `show_editions` is set or the title is
    /// shared, as sap shows it.
    #[must_use]
    pub fn new(entry: &QueueEntry, show_editions: bool) -> Self {
        let track = &entry.track;
        let artists = if track.artists.is_empty() {
            track.artist.iter().cloned().collect()
        } else {
            track.artists.clone()
        };
        Self {
            entry: entry.id,
            title: track.display_title().into_owned(),
            artists,
            album: track.shown_album(show_editions).map(Into::into),
            album_artist: track.album_artist.clone(),
            track_no: track.track_no,
            disc_no: track.disc_no,
            genres: track.genres.clone(),
            length: track.duration,
            file: track.locator.as_path().map(ToOwned::to_owned),
        }
    }
}

/// Everything a controller shows but the position, which changes all the time.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MediaState {
    /// Playing, paused or stopped.
    pub status: MediaStatus,
    /// The track loaded, or the one that plays next from stopped.
    pub track: Option<MediaTrack>,
    /// The volume, 0–100 %; 0 while muted.
    pub volume: u8,
    /// The repeat mode.
    pub repeat: RepeatMode,
    /// Whether there's something to play.
    pub can_play: bool,
    /// Whether the position can be changed: a track is loaded and its length is known.
    pub can_seek: bool,
}

impl MediaState {
    /// The state to show for the player's `status`, the entry being heard, and the queue's
    /// current entry when nothing is. `ui` gives the repeat mode and how albums are shown.
    #[must_use]
    pub fn new(
        status: &PlayerStatus,
        playing: Option<&QueueEntry>,
        current: Option<&QueueEntry>,
        ui: &UiState,
        queued: bool,
    ) -> Self {
        let state = match status.state {
            PlayState::Stopped => MediaStatus::Stopped,
            PlayState::Playing => MediaStatus::Playing,
            PlayState::Paused => MediaStatus::Paused,
        };
        let loaded = state != MediaStatus::Stopped && playing.is_some();
        Self {
            status: state,
            track: playing
                .or(current)
                .map(|entry| MediaTrack::new(entry, ui.show_editions)),
            volume: if status.muted { 0 } else { status.volume },
            repeat: ui.repeat,
            can_play: queued || loaded,
            can_seek: loaded && status.duration.is_some_and(|duration| !duration.is_zero()),
        }
    }
}

/// The adapter between sap and the desktop's media controls.
pub trait MediaControls {
    /// What to show has changed.
    fn publish(&mut self, state: &MediaState);

    /// Where playback is, for when a controller asks. Called after every update, so it should
    /// be cheap.
    fn position(&mut self, position: Duration);

    /// The position jumped to `position`: a seek, from sap or a controller.
    fn seeked(&mut self, position: Duration);
}

/// No media controls: on platforms without an adapter, or when it couldn't start.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoopControls;

impl MediaControls for NoopControls {
    fn publish(&mut self, _state: &MediaState) {}

    fn position(&mut self, _position: Duration) {}

    fn seeked(&mut self, _position: Duration) {}
}

/// Tells seeks apart from playing on: where the position was, and in which entry.
#[derive(Debug, Clone, Copy, Default)]
pub struct SeekWatch {
    last: Option<(EntryId, Duration, Instant)>,
}

impl SeekWatch {
    /// The position is `position` in `entry` at `now`, while `playing` or not: whether it
    /// jumped since the last call. A new entry isn't a jump, and nor is the first.
    pub fn jumped(
        &mut self,
        entry: Option<EntryId>,
        position: Duration,
        playing: bool,
        now: Instant,
    ) -> bool {
        let Some(entry) = entry else {
            self.last = None;
            return false;
        };
        let last = self.last.replace((entry, position, now));
        let Some((before, was, then)) = last else {
            return false;
        };
        if before != entry {
            return false;
        }
        let expected = if playing {
            was + now.saturating_duration_since(then)
        } else {
            was
        };
        position.abs_diff(expected) > SEEK_SLACK
    }
}
