// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Real devices through cpal.

use std::fmt;
use std::str::FromStr;
use std::sync::{Arc, Mutex, PoisonError};

use cpal::traits::{DeviceTrait as _, HostTrait as _, StreamTrait as _};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};

use super::{DeviceFormat, DeviceInfo, OutputBackend, OutputDevice, OutputError, OutputStream};
use crate::output::Renderer;

#[cfg(test)]
mod tests;

/// Frames rendered at a time into the conversion buffer.
const SCRATCH_FRAMES: usize = 4096;

/// The audio system to play through: `playback.backend`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Backend {
    /// PipeWire, else PulseAudio, else ALSA: the first that's running.
    #[default]
    Auto,
    /// PipeWire, natively.
    PipeWire,
    /// PulseAudio, natively.
    PulseAudio,
    /// ALSA, which reaches PipeWire and PulseAudio through their plugins too.
    Alsa,
    /// JACK, in builds with the `jack` feature.
    Jack,
}

/// A `playback.backend` value sap doesn't know.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown audio backend {0:?} (auto, pipewire, pulseaudio, alsa or jack)")]
pub struct UnknownBackend(pub String);

impl FromStr for Backend {
    type Err = UnknownBackend;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "pipewire" => Ok(Self::PipeWire),
            "pulseaudio" | "pulse" => Ok(Self::PulseAudio),
            "alsa" => Ok(Self::Alsa),
            "jack" => Ok(Self::Jack),
            _ => Err(UnknownBackend(value.to_owned())),
        }
    }
}

impl fmt::Display for Backend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Auto => "auto",
            Self::PipeWire => "pipewire",
            Self::PulseAudio => "pulseaudio",
            Self::Alsa => "alsa",
            Self::Jack => "jack",
        })
    }
}

impl Backend {
    /// cpal's host for this backend, if this build has it.
    fn host_id(self) -> Option<cpal::HostId> {
        match self {
            Self::Auto => None,
            #[cfg(all(target_os = "linux", feature = "pipewire"))]
            Self::PipeWire => Some(cpal::HostId::PipeWire),
            #[cfg(all(target_os = "linux", feature = "pulseaudio"))]
            Self::PulseAudio => Some(cpal::HostId::PulseAudio),
            #[cfg(target_os = "linux")]
            Self::Alsa => Some(cpal::HostId::Alsa),
            #[cfg(all(target_os = "linux", feature = "jack"))]
            Self::Jack => Some(cpal::HostId::Jack),
            #[allow(
                unreachable_patterns,
                reason = "which backends exist depends on the build"
            )]
            _ => None,
        }
    }
}

/// Plays through a real device with cpal.
#[derive(Debug, Clone, Copy, Default)]
pub struct CpalOutput {
    backend: Backend,
}

impl CpalOutput {
    /// Plays through `backend`.
    #[must_use]
    pub fn new(backend: Backend) -> Self {
        Self { backend }
    }

    fn host(self) -> Result<cpal::Host, OutputError> {
        if self.backend == Backend::Auto {
            return Ok(cpal::default_host());
        }
        let unavailable = || OutputError::HostUnavailable(self.backend.to_string());
        let id = self.backend.host_id().ok_or_else(unavailable)?;
        cpal::host_from_id(id).map_err(|_| unavailable())
    }
}

/// The index of the device `wanted` names among `devices` (id, name): its id, its id without
/// the `host:` prefix, or its name, ignoring case.
fn find(devices: &[(String, String)], wanted: &str) -> Option<usize> {
    let matches = |pick: &dyn Fn(&(String, String)) -> bool| devices.iter().position(pick);
    matches(&|(id, _)| id == wanted)
        .or_else(|| matches(&|(id, _)| id.split_once(':').is_some_and(|(_, rest)| rest == wanted)))
        .or_else(|| matches(&|(_, name)| name.eq_ignore_ascii_case(wanted)))
}

fn describe(device: &cpal::Device) -> (String, String) {
    let id = device.id().map(|id| id.to_string()).unwrap_or_default();
    let name = device
        .description()
        .map_or_else(|_| id.clone(), |description| description.name().to_owned());
    (id, name)
}

impl OutputBackend for CpalOutput {
    fn devices(&self) -> Result<Vec<DeviceInfo>, OutputError> {
        let host = self.host()?;
        let default = host
            .default_output_device()
            .map(|device| describe(&device).0);
        Ok(host
            .output_devices()?
            .map(|device| {
                let (id, name) = describe(&device);
                DeviceInfo {
                    is_default: default.as_ref() == Some(&id),
                    id,
                    name,
                }
            })
            .collect())
    }

    fn open(&self, wanted: Option<&str>) -> Result<Box<dyn OutputDevice>, OutputError> {
        let host = self.host()?;
        let wanted = wanted.filter(|name| *name != "default");
        let device = match wanted {
            None => host
                .default_output_device()
                .ok_or_else(|| OutputError::NoDevice("default".to_owned()))?,
            Some(wanted) => {
                let devices: Vec<cpal::Device> = host.output_devices()?.collect();
                let described: Vec<(String, String)> = devices.iter().map(describe).collect();
                let index = find(&described, wanted)
                    .ok_or_else(|| OutputError::NoDevice(wanted.to_owned()))?;
                devices
                    .into_iter()
                    .nth(index)
                    .ok_or_else(|| OutputError::NoDevice(wanted.to_owned()))?
            }
        };
        let name = describe(&device).1;
        let default = device.default_output_config()?;
        let channels = default.channels();
        let sample_rate = default.sample_rate();
        // f32 needs no conversion; take it at the default rate and channels when offered.
        let has_f32 = default.sample_format() == SampleFormat::F32
            || device.supported_output_configs()?.any(|range| {
                range.sample_format() == SampleFormat::F32
                    && range.channels() == channels
                    && (range.min_sample_rate()..=range.max_sample_rate()).contains(&sample_rate)
            });
        let sample_format = if has_f32 {
            SampleFormat::F32
        } else {
            default.sample_format()
        };
        tracing::info!(device = %name, sample_rate, channels, %sample_format, "opened the audio device");
        Ok(Box::new(CpalDevice {
            device,
            name,
            config: StreamConfig {
                channels,
                sample_rate,
                buffer_size: cpal::BufferSize::Default,
            },
            sample_format,
        }))
    }
}

struct CpalDevice {
    device: cpal::Device,
    name: String,
    config: StreamConfig,
    sample_format: SampleFormat,
}

impl OutputDevice for CpalDevice {
    fn format(&self) -> DeviceFormat {
        DeviceFormat {
            sample_rate: self.config.sample_rate,
            channels: self.config.channels,
        }
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn start(self: Box<Self>, renderer: Renderer) -> Result<Box<dyn OutputStream>, OutputError> {
        let failure = Arc::new(Mutex::new(None));
        let stream = match self.sample_format {
            SampleFormat::F32 => self.build::<f32>(renderer, &failure)?,
            SampleFormat::F64 => self.build::<f64>(renderer, &failure)?,
            SampleFormat::I16 => self.build::<i16>(renderer, &failure)?,
            SampleFormat::I24 => self.build::<cpal::I24>(renderer, &failure)?,
            SampleFormat::I32 => self.build::<i32>(renderer, &failure)?,
            SampleFormat::U16 => self.build::<u16>(renderer, &failure)?,
            other => return Err(OutputError::UnsupportedFormat(other.to_string())),
        };
        stream.play()?;
        Ok(Box::new(CpalStream {
            _stream: stream,
            failure,
        }))
    }
}

impl CpalDevice {
    /// A stream writing `T` samples, converted from what `renderer` gives, and silence when it
    /// has nothing.
    fn build<T>(
        &self,
        mut renderer: Renderer,
        failure: &Arc<Mutex<Option<String>>>,
    ) -> Result<cpal::Stream, OutputError>
    where
        T: SizedSample + FromSample<f32> + Send + 'static,
    {
        let channels = usize::from(self.config.channels.max(1));
        let mut scratch = vec![0.0_f32; SCRATCH_FRAMES * channels];
        let data = move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            for chunk in data.chunks_mut(scratch.len()) {
                let samples = renderer.render(&mut scratch[..chunk.len()]) * channels;
                for (out, sample) in chunk.iter_mut().zip(&scratch[..samples]) {
                    *out = T::from_sample(*sample);
                }
                for out in &mut chunk[samples..] {
                    *out = T::EQUILIBRIUM;
                }
            }
        };
        let failure = Arc::clone(failure);
        let error = move |error: cpal::Error| match error.kind() {
            // Glitches and reroutes the stream survives.
            ErrorKind::Xrun | ErrorKind::RealtimeDenied | ErrorKind::DeviceChanged => {
                tracing::debug!(%error, "audio stream");
            }
            _ => {
                tracing::warn!(%error, "the audio stream failed");
                *failure.lock().unwrap_or_else(PoisonError::into_inner) = Some(error.to_string());
            }
        };
        Ok(self
            .device
            .build_output_stream(self.config, data, error, None)?)
    }
}

struct CpalStream {
    _stream: cpal::Stream,
    failure: Arc<Mutex<Option<String>>>,
}

impl OutputStream for CpalStream {
    fn failure(&self) -> Option<String> {
        self.failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}
