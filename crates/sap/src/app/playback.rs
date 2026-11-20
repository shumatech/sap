// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The glue between the queue and the engine (DESIGN.md §4.4 `playback`, §4.6).
//!
//! It loads tracks and tells the engine which one follows (`SetNext`) whenever the queue, the
//! current entry or the repeat mode changes, and moves the queue along as the engine reports
//! what's being heard.
//!
//! - Repeat one, and repeat all on a one-entry queue, load the track again when it finishes:
//!   the engine follows a track with another entry, not with itself.
//! - Without gapless playback (`playback.gapless = false`), each track is loaded when the one
//!   before finishes.
//! - Each track is sent with its ReplayGain factor (`playback.replaygain`, §3.15), from the queue
//!   entry's tags.
//! - A track that won't load is marked missing (A19) and skipped; so is one that won't open as
//!   the next track. One that stops partway ends as usual.

use std::sync::Arc;
use std::time::Duration;

use sap_audio::engine::{NextTrack, PlayerCommand, PlayerEvent};
use sap_core::model::GainMode;
use sap_core::queue::{Advance, EntryId, PlayQueue, Previous, RepeatMode};
use sap_core::status::{PlayState, PlayerStatus};

use super::player::Player;

#[cfg(test)]
mod tests;

/// The playback controller.
pub struct PlaybackController {
    player: Arc<dyn Player>,
    gapless: bool,
    /// Which ReplayGain values are applied.
    gain_mode: GainMode,
    /// The entry last loaded, until the engine reports it started.
    loading: Option<EntryId>,
    /// The next track last sent with `SetNext`.
    next: Option<EntryId>,
}

impl PlaybackController {
    /// With or without gapless playback from now on; the next track is loaded early, or not,
    /// at the next [`refresh_next`](Self::refresh_next).
    pub const fn set_gapless(&mut self, gapless: bool) {
        self.gapless = gapless;
    }

    /// ReplayGain in `mode` from now on: the current entry's gain and the next one's change in
    /// the engine at once, the current one ramped.
    pub fn set_gain_mode(&mut self, mode: GainMode, queue: &PlayQueue) {
        self.gain_mode = mode;
        for entry in self.loaded(queue) {
            self.refresh_gain(entry, queue);
        }
    }

    /// The entries the engine has: the current one, and the next one sent.
    #[must_use]
    pub fn loaded(&self, queue: &PlayQueue) -> Vec<EntryId> {
        queue.current().into_iter().chain(self.next).collect()
    }

    /// Sends `entry`'s gain again, the current one's ramped: its ReplayGain tags changed.
    pub fn refresh_gain(&self, entry: EntryId, queue: &PlayQueue) {
        if let Some(queued) = queue.get(entry) {
            self.player.send(PlayerCommand::SetGain {
                entry,
                gain: queued.track.replay_gain.factor(self.gain_mode),
            });
        }
    }

    /// A controller driving `player`, with or without gapless playback, applying ReplayGain in
    /// `gain_mode`.
    #[must_use]
    pub fn new(player: Arc<dyn Player>, gapless: bool, gain_mode: GainMode) -> Self {
        Self {
            player,
            gapless,
            gain_mode,
            loading: None,
            next: None,
        }
    }

    /// Plays `entry` from its start (held paused when `paused`), and makes it current.
    pub fn play(&mut self, queue: &mut PlayQueue, entry: EntryId, paused: bool) {
        self.play_at(queue, entry, Duration::ZERO, paused);
    }

    /// Plays `entry` from `start_at` (held paused when `paused`), and makes it current.
    pub fn play_at(
        &mut self,
        queue: &mut PlayQueue,
        entry: EntryId,
        start_at: Duration,
        paused: bool,
    ) {
        let Some(track) = queue.get(entry).map(|entry| Arc::clone(&entry.track)) else {
            return;
        };
        queue.set_current(Some(entry));
        self.player.send(PlayerCommand::Load {
            entry,
            locator: track.locator.clone(),
            gain: track.replay_gain.factor(self.gain_mode),
            start_at,
            paused,
        });
        self.loading = Some(entry);
        // Loading drops the engine's next track.
        self.next = None;
    }

    /// Play/pause: pauses or resumes what's loaded, or starts the queue.
    pub fn play_pause(&mut self, queue: &mut PlayQueue, repeat: RepeatMode, status: &PlayerStatus) {
        if status.entry.is_some() {
            self.player.send(PlayerCommand::Toggle);
            return;
        }
        let current = queue
            .current()
            .filter(|&id| queue.get(id).is_some_and(|entry| entry.available));
        if let Some(entry) = current.or_else(|| queue.next_entry(repeat, Advance::Skip)) {
            self.play(queue, entry, false);
        }
    }

    /// The next track, even under repeat one. Nothing at the end of the queue with repeat off.
    pub fn next(&mut self, queue: &mut PlayQueue, repeat: RepeatMode, status: &PlayerStatus) {
        if let Some(entry) = queue.next_entry(repeat, Advance::Skip) {
            self.play(queue, entry, status.state == PlayState::Paused);
        }
    }

    /// The previous track, or the start of this one after 3 s.
    pub fn previous(&mut self, queue: &mut PlayQueue, repeat: RepeatMode, status: &PlayerStatus) {
        match queue.previous_entry(repeat, status.position) {
            Previous::Restart if status.entry.is_some() => {
                self.player.send(PlayerCommand::Seek(Duration::ZERO));
            }
            Previous::Restart => {
                if let Some(entry) = queue.current() {
                    self.play(queue, entry, false);
                }
            }
            Previous::Entry(entry) => self.play(queue, entry, status.state == PlayState::Paused),
            Previous::Nothing => {}
        }
    }

    /// Stops; the current entry stays, to play again.
    pub fn stop(&mut self) {
        self.loading = None;
        self.next = None;
        self.player.send(PlayerCommand::Stop);
    }

    /// Follows what the engine reports. Returns a message worth showing, if any.
    pub fn on_event(
        &mut self,
        event: PlayerEvent,
        queue: &mut PlayQueue,
        repeat: RepeatMode,
    ) -> Option<String> {
        match event {
            PlayerEvent::Started { entry, .. } => {
                self.loading = None;
                queue.set_current(Some(entry));
                self.refresh_next(queue, repeat);
                None
            }
            PlayerEvent::Advanced { to, .. } => {
                queue.set_current(Some(to));
                self.next = None;
                self.refresh_next(queue, repeat);
                None
            }
            PlayerEvent::Finished(entry) => {
                queue.set_current(Some(entry));
                self.next = None;
                if let Some(next) = queue.next_entry(repeat, Advance::Auto) {
                    self.play(queue, next, false);
                }
                None
            }
            PlayerEvent::Error { entry, message } => {
                let name = queue.get(entry).map_or_else(String::new, |entry| {
                    entry.track.display_title().into_owned()
                });
                if self.loading == Some(entry) {
                    // It wouldn't load: skip it.
                    self.loading = None;
                    queue.set_available(entry, false);
                    if let Some(next) = queue.next_entry(repeat, Advance::Skip) {
                        self.play(queue, next, false);
                    }
                    Some(format!("Couldn't play {name} — skipped ({message})"))
                } else if self.next == Some(entry) {
                    // It wouldn't open as the next track: the one after it follows instead.
                    queue.set_available(entry, false);
                    self.next = None;
                    self.refresh_next(queue, repeat);
                    Some(format!("Couldn't play {name} — skipped ({message})"))
                } else {
                    Some(format!("Couldn't play all of {name} ({message})"))
                }
            }
            PlayerEvent::Stopped => {
                self.loading = None;
                self.next = None;
                None
            }
            PlayerEvent::Paused
            | PlayerEvent::Resumed
            | PlayerEvent::DeviceLost { .. }
            | PlayerEvent::DeviceChanged { .. }
            // The app says so, and puts the setting back (`App::device_refused`).
            | PlayerEvent::DeviceRefused { .. }
            | PlayerEvent::VolumeChanged { .. } => None,
        }
    }

    /// Tells the engine which track follows the current one, if that changed. Call after the
    /// queue or the repeat mode changes.
    ///
    /// When the playing entry was removed from the queue, the next track is the one after where
    /// it was.
    pub fn refresh_next(&mut self, queue: &PlayQueue, repeat: RepeatMode) {
        if !queue.is_started() {
            return;
        }
        let current = queue.current();
        if self.loading.is_some() {
            // Until the load is heard; `Started` refreshes it.
            return;
        }
        let wanted = queue
            .next_entry(repeat, Advance::Auto)
            .filter(|&next| self.gapless && Some(next) != current);
        if wanted == self.next {
            return;
        }
        self.next = wanted;
        let next = wanted.and_then(|entry| {
            queue.get(entry).map(|queued| NextTrack {
                entry,
                locator: queued.track.locator.clone(),
                gain: queued.track.replay_gain.factor(self.gain_mode),
            })
        });
        self.player.send(PlayerCommand::SetNext(next));
    }
}
