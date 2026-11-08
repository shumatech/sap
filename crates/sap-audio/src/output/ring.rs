// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The ring buffer from the engine to the device callback, and the callback's side of it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};

use rtrb::{Consumer, Producer, RingBuffer};

use super::DeviceFormat;
use crate::dsp::Gain;

#[cfg(test)]
mod tests;

/// Playing, paused with a fade, or paused at once.
const PLAYING: u8 = 0;
const FADING: u8 = 1;
const STOPPED: u8 = 2;

/// What the engine and the callback share. Only atomics, so neither side waits for the other.
#[derive(Debug)]
struct Shared {
    /// The gain to apply, as `f32` bits.
    gain: AtomicU32,
    /// [`PLAYING`], [`FADING`] or [`STOPPED`].
    state: AtomicU8,
    /// Samples pushed in all, and the count up to which the callback drops them unplayed.
    pushed: AtomicU64,
    discard_until: AtomicU64,
    /// Frames the callback has handed to the device.
    played: AtomicU64,
    /// Samples the callback has taken from the ring, played or dropped.
    taken: AtomicU64,
    /// The callback has faded out and stopped reading.
    silent: AtomicBool,
    /// Asks the callback to drop to silence and fade in again.
    fade_in: AtomicBool,
}

/// Makes a ring buffer holding `frames` frames of `format`: the engine's end and the device
/// callback's.
#[must_use]
pub fn ring(format: DeviceFormat, frames: usize) -> (Feeder, Renderer) {
    let channels = usize::from(format.channels.max(1));
    let (producer, consumer) = RingBuffer::new(frames.max(1) * channels);
    let shared = Arc::new(Shared {
        gain: AtomicU32::new(1.0_f32.to_bits()),
        state: AtomicU8::new(PLAYING),
        pushed: AtomicU64::new(0),
        discard_until: AtomicU64::new(0),
        played: AtomicU64::new(0),
        taken: AtomicU64::new(0),
        silent: AtomicBool::new(false),
        fade_in: AtomicBool::new(false),
    });
    let feeder = Feeder {
        producer,
        channels,
        shared: Arc::clone(&shared),
    };
    let renderer = Renderer {
        consumer,
        channels,
        gain: Gain::new(1.0, format.sample_rate),
        started: false,
        popped: 0,
        shared,
    };
    (feeder, renderer)
}

/// The engine's end of the ring: pushes frames and controls the callback.
#[derive(Debug)]
pub struct Feeder {
    producer: Producer<f32>,
    channels: usize,
    shared: Arc<Shared>,
}

impl Feeder {
    /// Pushes as many whole frames of `samples` as fit, and returns how many samples that was.
    pub fn push(&mut self, samples: &[f32]) -> usize {
        let fit = self.producer.slots().min(samples.len()) / self.channels * self.channels;
        if fit == 0 {
            return 0;
        }
        let Ok(chunk) = self.producer.write_chunk_uninit(fit) else {
            return 0;
        };
        let written = chunk.fill_from_iter(samples.iter().copied());
        self.shared
            .pushed
            .fetch_add(written as u64, Ordering::Release);
        written
    }

    /// Frames there's room for.
    #[must_use]
    pub fn free_frames(&self) -> usize {
        self.producer.slots() / self.channels
    }

    /// Frames pushed but not yet played (including any being dropped).
    #[must_use]
    pub fn buffered_frames(&self) -> usize {
        (self.producer.buffer().capacity() - self.producer.slots()) / self.channels
    }

    /// Frames the device has been handed.
    #[must_use]
    pub fn frames_played(&self) -> u64 {
        self.shared.played.load(Ordering::Acquire)
    }

    /// Frames pushed in all: the ring index the next frame pushed will have.
    #[must_use]
    pub fn frames_pushed(&self) -> u64 {
        self.shared.pushed.load(Ordering::Acquire) / self.channels as u64
    }

    /// Frames the callback has taken from the ring, played or dropped by a [`Feeder::clear`]:
    /// the ring index of the next frame the device will play.
    #[must_use]
    pub fn frames_taken(&self) -> u64 {
        self.shared.taken.load(Ordering::Acquire) / self.channels as u64
    }

    /// Sets the gain (volume × mute); the callback ramps to it.
    pub fn set_gain(&self, gain: f32) {
        self.shared.gain.store(gain.to_bits(), Ordering::Release);
    }

    /// Pauses (the callback fades out over 20 ms and stops reading) or resumes (it fades back
    /// in).
    pub fn set_paused(&self, paused: bool) {
        self.shared.silent.store(false, Ordering::Release);
        let state = if paused { FADING } else { PLAYING };
        self.shared.state.store(state, Ordering::Release);
    }

    /// Pauses without a fade, for when nothing audible is playing, such as a track loaded
    /// paused. Resuming fades in.
    pub fn pause_now(&self) {
        self.shared.silent.store(false, Ordering::Release);
        self.shared.state.store(STOPPED, Ordering::Release);
    }

    /// Whether a pause has faded out, so the callback reads nothing more.
    #[must_use]
    pub fn is_silent(&self) -> bool {
        self.shared.silent.load(Ordering::Acquire)
    }

    /// Fades in from silence, so audio that doesn't follow on from what played (after a seek)
    /// doesn't start with a click.
    pub fn fade_in(&self) {
        self.shared.fade_in.store(true, Ordering::Release);
    }

    /// Drops everything pushed so far, unplayed, as for a seek. Frames pushed afterwards play.
    pub fn clear(&self) {
        let pushed = self.shared.pushed.load(Ordering::Acquire);
        self.shared.discard_until.store(pushed, Ordering::Release);
    }
}

/// The device callback's end of the ring. It doesn't allocate, lock or wait.
#[derive(Debug)]
pub struct Renderer {
    consumer: Consumer<f32>,
    channels: usize,
    gain: Gain,
    /// Whether it has rendered yet: the first gain is taken as it is, not ramped to.
    started: bool,
    /// Samples taken from the ring in all.
    popped: u64,
    shared: Arc<Shared>,
}

impl Renderer {
    /// The number of channels in a frame.
    #[must_use]
    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Fills the start of `out` with frames from the ring, at the current gain, and returns how
    /// many frames it wrote. The caller fills the rest: with silence for a device.
    pub fn render(&mut self, out: &mut [f32]) -> usize {
        self.discard();
        let state = self.shared.state.load(Ordering::Acquire);
        let paused = state != PLAYING;
        let gain = f32::from_bits(self.shared.gain.load(Ordering::Acquire));
        let target = if paused { 0.0 } else { gain };
        if !self.started {
            self.started = true;
            self.gain.set_now(target);
        }
        if state == STOPPED || self.shared.fade_in.swap(false, Ordering::AcqRel) {
            self.gain.set_now(0.0);
        }
        if (self.gain.target() - target).abs() > f32::EPSILON {
            self.gain.set(target);
        }
        let mut wanted = out.len() / self.channels * self.channels;
        if paused {
            // Only the rest of the fade.
            let fade = self.gain.ramp_left();
            if fade == 0 {
                self.shared.silent.store(true, Ordering::Release);
                return 0;
            }
            wanted = wanted.min(fade * self.channels);
        }
        let available = self.consumer.slots() / self.channels * self.channels;
        let count = wanted.min(available);
        let Ok(chunk) = self.consumer.read_chunk(count) else {
            return 0;
        };
        let (first, second) = chunk.as_slices();
        out[..first.len()].copy_from_slice(first);
        out[first.len()..count].copy_from_slice(second);
        chunk.commit_all();
        self.popped += count as u64;
        self.shared.taken.store(self.popped, Ordering::Release);
        self.gain.apply(&mut out[..count], self.channels);
        let frames = count / self.channels;
        self.shared
            .played
            .fetch_add(frames as u64, Ordering::Release);
        frames
    }

    /// Drops samples pushed before the last [`Feeder::clear`].
    fn discard(&mut self) {
        let until = self.shared.discard_until.load(Ordering::Acquire);
        if self.popped >= until {
            return;
        }
        let count = usize::try_from(until - self.popped)
            .unwrap_or(usize::MAX)
            .min(self.consumer.slots());
        if let Ok(chunk) = self.consumer.read_chunk(count) {
            chunk.commit_all();
            self.popped += count as u64;
            self.shared.taken.store(self.popped, Ordering::Release);
        }
    }
}
