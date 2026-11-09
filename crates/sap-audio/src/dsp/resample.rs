// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Sample-rate conversion to the device rate.

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Resampler as _};

#[cfg(test)]
mod tests;

/// Input frames per resampling chunk: about 23 ms at 44.1 kHz.
const CHUNK: usize = 1024;

/// Why resampling failed.
#[derive(Debug, thiserror::Error)]
pub enum ResampleError {
    /// A rate or the channel count is zero.
    #[error("can't resample {from} Hz to {to} Hz with {channels} channels")]
    Invalid {
        /// The input rate.
        from: u32,
        /// The output rate.
        to: u32,
        /// The channel count.
        channels: u16,
    },
    /// A buffer was sized wrongly, which would be a bug here.
    #[error("resampling failed")]
    Rubato(#[from] rubato::ResampleError),
    /// A buffer didn't hold whole frames, which would be a bug here.
    #[error("resampling buffer of the wrong size")]
    Buffer,
}

/// Converts interleaved f32 audio from one sample rate to another, as a stream.
///
/// The resampler's startup delay is dropped, so output frame `k` is input time `k / to`, and
/// [`Resampler::flush`] completes the stream to exactly `round(n × to / from)` frames for `n`
/// frames in. A stream fed without flushing between tracks has no seam at all. When the rates
/// match, frames are copied.
pub struct Resampler {
    from: u32,
    to: u32,
    channels: usize,
    /// `None` when the rates match.
    fft: Option<Fft<f32>>,
    /// Input waiting for a whole chunk, interleaved.
    pending: Vec<f32>,
    /// One chunk's output, interleaved.
    chunk_out: Vec<f32>,
    /// Startup frames still to drop from the output.
    delay: usize,
    /// Frames fed in and given out since the stream started.
    consumed: u64,
    produced: u64,
}

impl std::fmt::Debug for Resampler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Resampler")
            .field("from", &self.from)
            .field("to", &self.to)
            .field("channels", &self.channels)
            .field("consumed", &self.consumed)
            .field("produced", &self.produced)
            .finish_non_exhaustive()
    }
}

impl Resampler {
    /// A resampler from `from` Hz to `to` Hz for `channels` channels.
    ///
    /// # Errors
    ///
    /// [`ResampleError::Invalid`] for a zero rate or channel count.
    pub fn new(from: u32, to: u32, channels: u16) -> Result<Self, ResampleError> {
        let invalid = ResampleError::Invalid { from, to, channels };
        if from == 0 || to == 0 || channels == 0 {
            return Err(invalid);
        }
        let channels = usize::from(channels);
        let (fft, chunk_out, delay) = if from == to {
            (None, Vec::new(), 0)
        } else {
            let fft = Fft::new(
                from as usize,
                to as usize,
                CHUNK,
                channels,
                FixedSync::Input,
            )
            .map_err(|_| invalid)?;
            let chunk_out = vec![0.0; fft.output_frames_max() * channels];
            let delay = fft.output_delay();
            (Some(fft), chunk_out, delay)
        };
        Ok(Self {
            from,
            to,
            channels,
            fft,
            pending: Vec::with_capacity(CHUNK * channels * 2),
            chunk_out,
            delay,
            consumed: 0,
            produced: 0,
        })
    }

    /// The input rate.
    #[must_use]
    pub fn from_rate(&self) -> u32 {
        self.from
    }

    /// The output rate.
    #[must_use]
    pub fn to_rate(&self) -> u32 {
        self.to
    }

    /// The number of channels.
    #[must_use]
    pub fn channels(&self) -> u16 {
        u16::try_from(self.channels).unwrap_or(u16::MAX)
    }

    /// The output frames for `frames` input frames: `round(frames × to / from)`.
    #[must_use]
    pub fn output_frames(&self, frames: u64) -> u64 {
        let (from, to) = (u128::from(self.from), u128::from(self.to));
        u64::try_from((u128::from(frames) * to * 2 + from) / (from * 2)).unwrap_or(u64::MAX)
    }

    /// The output frames still to come for the input fed so far, once it's flushed or more
    /// follows: where the next input frame's output will start, counted from what's been
    /// appended.
    #[must_use]
    pub fn owed(&self) -> u64 {
        self.output_frames(self.consumed)
            .saturating_sub(self.produced)
    }

    /// Resamples `input` (whole frames, interleaved) and appends what's ready to `output`. Up
    /// to a chunk of input is held back until more arrives or the stream is flushed.
    ///
    /// # Errors
    ///
    /// rubato fails, which would be a bug here.
    pub fn process(&mut self, input: &[f32], output: &mut Vec<f32>) -> Result<(), ResampleError> {
        let frames = input.len() / self.channels;
        self.consumed += frames as u64;
        if self.fft.is_none() {
            output.extend_from_slice(&input[..frames * self.channels]);
            self.produced += frames as u64;
            return Ok(());
        }
        self.pending
            .extend_from_slice(&input[..frames * self.channels]);
        let whole = self.pending.len() / (CHUNK * self.channels);
        for chunk in 0..whole {
            self.run_chunk(chunk * CHUNK, output, u64::MAX)?;
        }
        self.pending.drain(..whole * CHUNK * self.channels);
        Ok(())
    }

    /// Ends the stream: appends the rest of the output, exactly `round(n × to / from)` frames in
    /// all for the `n` frames fed in, and starts a new stream.
    ///
    /// # Errors
    ///
    /// As [`Resampler::process`].
    pub fn flush(&mut self, output: &mut Vec<f32>) -> Result<(), ResampleError> {
        let total = self.output_frames(self.consumed);
        if self.fft.is_some() {
            // The last partial chunk padded with silence, then silence until the delayed tail
            // is out.
            while self.produced < total {
                self.pending.resize(CHUNK * self.channels, 0.0);
                self.run_chunk(0, output, total)?;
                self.pending.clear();
            }
        }
        self.reset();
        Ok(())
    }

    /// Drops buffered audio and starts a new stream, as after a seek.
    pub fn reset(&mut self) {
        self.pending.clear();
        if let Some(fft) = &mut self.fft {
            fft.reset();
            self.delay = fft.output_delay();
        }
        self.consumed = 0;
        self.produced = 0;
    }

    /// Resamples the chunk of `pending` at frame `start`, and appends the output past the
    /// startup delay, up to `limit` frames produced in all.
    fn run_chunk(
        &mut self,
        start: usize,
        output: &mut Vec<f32>,
        limit: u64,
    ) -> Result<(), ResampleError> {
        let Some(fft) = &mut self.fft else {
            return Ok(());
        };
        let channels = self.channels;
        let input = InterleavedSlice::new(
            &self.pending[start * channels..(start + CHUNK) * channels],
            channels,
            CHUNK,
        )
        .map_err(|_| ResampleError::Buffer)?;
        let out_frames = self.chunk_out.len() / channels;
        let mut out = InterleavedSlice::new_mut(&mut self.chunk_out, channels, out_frames)
            .map_err(|_| ResampleError::Buffer)?;
        let (_, written) = fft.process_into_buffer(&input, &mut out, None)?;
        let skip = self.delay.min(written);
        self.delay -= skip;
        let wanted = usize::try_from(limit - self.produced).unwrap_or(usize::MAX);
        let keep = (written - skip).min(wanted);
        output.extend_from_slice(&self.chunk_out[skip * channels..(skip + keep) * channels]);
        self.produced += keep as u64;
        Ok(())
    }
}
