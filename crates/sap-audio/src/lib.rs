// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Playback engine for sap, the Simple Audio Player.
//!
//! Decoding, resampling, gain, output devices, gapless sequencing and the playback clock.

pub mod decode;
pub mod dsp;

pub use decode::{AudioFormat, Block, DecodeError, TrackDecoder};
