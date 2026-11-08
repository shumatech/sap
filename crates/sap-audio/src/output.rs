// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Output devices (DESIGN.md §4.3, §4.4).
//!
//! The engine pushes frames at the device's format into a ring buffer ([`ring`]); the device's
//! real-time callback takes them out through a [`Renderer`], which applies the volume. An
//! [`OutputBackend`] opens a device and reports its format, then starts a stream that pulls from
//! the renderer. A device is opened at the track's sample rate when it can play it, so audio is
//! resampled only when it must be. [`CpalOutput`] is the real one; [`NullOutput`] and [`CaptureOutput`] stand in
//! for a device in tests.

mod capture;
mod device;
mod null;
mod ring;

use std::ops::RangeInclusive;

pub use capture::{Capture, CaptureOutput};
pub use device::{Backend, CpalOutput, UnknownBackend};
pub use null::NullOutput;
pub use ring::{Feeder, Renderer, ring};

/// The sample rate and channel count a device plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceFormat {
    /// Frames per second.
    pub sample_rate: u32,
    /// Samples per frame.
    pub channels: u16,
}

/// An output device, as listed for choosing one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// What `playback.device` names it by, such as `pipewire:alsa_output.usb-…`.
    pub id: String,
    /// Its description, such as `USB Audio Analog Stereo`; also accepted as a name.
    pub name: String,
    /// The audio system's default device.
    pub is_default: bool,
}

/// Why a device couldn't be opened or played.
#[derive(Debug, thiserror::Error)]
pub enum OutputError {
    /// The audio system isn't running, or this build doesn't include it.
    #[error("{0} isn't available")]
    HostUnavailable(String),
    /// No device has this id or name, or there's no default device.
    #[error("no audio device {0:?}")]
    NoDevice(String),
    /// The device's sample format isn't one sap can write.
    #[error("the audio device's sample format {0} isn't supported")]
    UnsupportedFormat(String),
    /// The audio system reported an error.
    #[error("the audio device failed")]
    Device(#[from] cpal::Error),
}

/// Opens output devices.
pub trait OutputBackend: Send {
    /// The devices that can play.
    ///
    /// # Errors
    ///
    /// The audio system can't be reached.
    fn devices(&self) -> Result<Vec<DeviceInfo>, OutputError>;

    /// Opens `device` (an id or name; `None` or `"default"` for the default) and picks the
    /// format it plays: at `rate` if it can play it, else at its default rate.
    ///
    /// # Errors
    ///
    /// The audio system or the device can't be reached.
    fn open(
        &self,
        device: Option<&str>,
        rate: Option<u32>,
    ) -> Result<Box<dyn OutputDevice>, OutputError>;
}

/// An opened device, not yet playing.
pub trait OutputDevice {
    /// The format to push into its ring.
    fn format(&self) -> DeviceFormat;

    /// Its description.
    fn name(&self) -> &str;

    /// The sample rates it can play, at its channel count.
    fn rates(&self) -> Vec<RangeInclusive<u32>>;

    /// The rate it plays when it isn't asked for one, or can't play the one asked for.
    fn default_rate(&self) -> u32;

    /// Starts playing what `renderer` takes from the ring. Dropping the stream stops it.
    ///
    /// # Errors
    ///
    /// The device refuses the stream.
    fn start(self: Box<Self>, renderer: Renderer) -> Result<Box<dyn OutputStream>, OutputError>;
}

/// A playing device.
pub trait OutputStream {
    /// Why the stream stopped working, once it has, such as a device unplugged.
    fn failure(&self) -> Option<String>;
}

/// The rate a device that plays `rates`, `default` when not asked, plays when asked for `wanted`.
pub(crate) fn rate_for(rates: &[RangeInclusive<u32>], default: u32, wanted: Option<u32>) -> u32 {
    wanted
        .filter(|wanted| rates.iter().any(|range| range.contains(wanted)))
        .unwrap_or(default)
}
