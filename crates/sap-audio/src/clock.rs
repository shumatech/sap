// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! What's being heard (DESIGN.md §4.4): maps how far the device has got through the ring to a
//! queue entry and a position in its track.
//!
//! Frames are indexed by their place in the ring: the first frame pushed is 0. The engine marks
//! where each track starts as it pushes it ([`PlaybackClock::restart`] after a load, seek or new
//! device; [`PlaybackClock::mark`] where a track follows another without a gap), and reads the
//! clock with the number of frames the device has taken ([`Feeder::frames_taken`]). So a track
//! is reported as heard when the device reaches its first frame, not when decoding switches.
//!
//! [`Feeder::frames_taken`]: crate::output::Feeder::frames_taken

use std::collections::VecDeque;
use std::time::Duration;

use sap_core::queue::EntryId;

#[cfg(test)]
mod tests;

/// A track's audio in the ring, from `start`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Segment {
    start: u64,
    entry: EntryId,
    /// The track position of the frame at `start`.
    position: Duration,
}

/// The entry being heard and how far into its track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Heard {
    /// The queue entry.
    pub entry: EntryId,
    /// The position in its track.
    pub position: Duration,
}

/// Maps frames taken from the ring to what's heard.
#[derive(Debug, Clone, Default)]
pub struct PlaybackClock {
    /// Frames a second.
    rate: u32,
    /// Oldest first; the first is the one being heard once the device has reached it.
    segments: VecDeque<Segment>,
}

impl PlaybackClock {
    /// A clock with nothing to hear.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts over: `entry` plays from `position` at ring frame `start`, `rate` frames a second.
    /// What was marked before is forgotten.
    pub fn restart(&mut self, start: u64, rate: u32, entry: EntryId, position: Duration) {
        self.rate = rate;
        self.segments.clear();
        self.segments.push_back(Segment {
            start,
            entry,
            position,
        });
    }

    /// Marks ring frame `start` as the beginning of `entry`'s track, following on from what's
    /// before it.
    pub fn mark(&mut self, start: u64, entry: EntryId) {
        self.segments.push_back(Segment {
            start,
            entry,
            position: Duration::ZERO,
        });
    }

    /// Forgets everything: nothing is heard.
    pub fn clear(&mut self) {
        self.segments.clear();
    }

    /// The segment heard once the device has taken `taken` frames: the last one it has reached,
    /// or the first if it hasn't reached any yet.
    fn segment(&self, taken: u64) -> Option<&Segment> {
        self.segments
            .iter()
            .rev()
            .find(|segment| segment.start <= taken)
            .or_else(|| self.segments.front())
    }

    /// What's heard once the device has taken `taken` frames. Before a segment's first frame
    /// is reached, its position is where it starts.
    #[must_use]
    pub fn heard(&self, taken: u64) -> Option<Heard> {
        let segment = self.segment(taken)?;
        let frames = taken.saturating_sub(segment.start);
        Some(Heard {
            entry: segment.entry,
            position: segment.position + frames_to_time(frames, self.rate),
        })
    }

    /// Forgets the segments the device has gone past once it has taken `taken` frames, and
    /// returns the track changes it has heard since the last call, oldest first, as (from, to).
    pub fn advance(&mut self, taken: u64) -> Vec<(EntryId, EntryId)> {
        let mut changes = Vec::new();
        while let [current, next, ..] = self.segments.make_contiguous() {
            if next.start > taken {
                break;
            }
            changes.push((current.entry, next.entry));
            self.segments.pop_front();
        }
        changes
    }
}

/// The time `frames` frames take at `rate` frames a second.
#[must_use]
pub fn frames_to_time(frames: u64, rate: u32) -> Duration {
    let nanos = u128::from(frames) * 1_000_000_000 / u128::from(rate.max(1));
    Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX))
}

/// The frame `time` falls on at `rate` frames a second, to the nearest frame, so it undoes
/// [`frames_to_time`].
#[must_use]
pub fn time_to_frames(time: Duration, rate: u32) -> u64 {
    u64::try_from((time.as_nanos() * u128::from(rate) + 500_000_000) / 1_000_000_000)
        .unwrap_or(u64::MAX)
}
