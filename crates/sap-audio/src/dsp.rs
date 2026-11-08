// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Signal processing between the decoder and the device (DESIGN.md §4.4): resampling to the
//! device rate, mapping channels to the device's, and gain.

mod channels;
mod gain;
mod resample;

pub use channels::ChannelMapper;
pub use gain::{Gain, volume_gain};
pub use resample::{ResampleError, Resampler};
