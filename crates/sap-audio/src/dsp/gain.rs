// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Volume: a gain that ramps instead of jumping, so changes don't click.

#[cfg(test)]
mod tests;

/// How long a change of gain takes, in milliseconds.
const RAMP_MS: u32 = 20;

/// The gain for a volume from 0 to 100 %: cubic, so equal steps sound roughly equally loud
/// (50 % is about −18 dB), as in PulseAudio.
#[must_use]
pub fn volume_gain(percent: u8) -> f32 {
    let volume = f32::from(percent.min(100)) / 100.0;
    volume * volume * volume
}

/// A gain applied to interleaved frames. A new target is reached by a linear ramp over 20 ms.
/// It doesn't allocate, so the device callback can use it.
#[derive(Debug, Clone, PartialEq)]
pub struct Gain {
    current: f32,
    target: f32,
    /// Change per frame while ramping.
    step: f32,
    /// Frames left in the ramp.
    left: u16,
    /// Frames in a ramp.
    ramp: u16,
}

impl Gain {
    /// A gain of `gain` at `sample_rate`.
    #[must_use]
    pub fn new(gain: f32, sample_rate: u32) -> Self {
        Self {
            current: gain,
            target: gain,
            step: 0.0,
            left: 0,
            ramp: u16::try_from(sample_rate / 1000 * RAMP_MS)
                .unwrap_or(u16::MAX)
                .max(1),
        }
    }

    /// The gain being ramped to.
    #[must_use]
    pub fn target(&self) -> f32 {
        self.target
    }

    /// The gain now.
    #[must_use]
    pub fn current(&self) -> f32 {
        self.current
    }

    /// Frames until the target is reached.
    #[must_use]
    pub fn ramp_left(&self) -> usize {
        usize::from(self.left)
    }

    /// Ramps to `gain` from wherever the gain is now.
    pub fn set(&mut self, gain: f32) {
        self.target = gain;
        if (gain - self.current).abs() <= f32::EPSILON {
            self.current = gain;
            self.left = 0;
            return;
        }
        self.left = self.ramp;
        self.step = (gain - self.current) / f32::from(self.ramp);
    }

    /// Jumps to `gain`, for when nothing is playing.
    pub fn set_now(&mut self, gain: f32) {
        self.current = gain;
        self.target = gain;
        self.left = 0;
    }

    /// Applies the gain to the whole frames of `samples`.
    pub fn apply(&mut self, samples: &mut [f32], channels: usize) {
        let channels = channels.max(1);
        let mut frames = samples.chunks_exact_mut(channels);
        while self.left > 0 {
            let Some(frame) = frames.next() else {
                return;
            };
            self.left -= 1;
            // From the target, so rounding doesn't build up along the ramp.
            self.current = self.target - self.step * f32::from(self.left);
            for sample in frame {
                *sample *= self.current;
            }
        }
        if (self.current - 1.0).abs() <= f32::EPSILON {
            return;
        }
        for frame in frames {
            for sample in frame {
                *sample *= self.current;
            }
        }
    }
}
