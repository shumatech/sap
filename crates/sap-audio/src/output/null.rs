// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! A device that plays nothing, in real time.

use std::ops::RangeInclusive;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::{DeviceFormat, DeviceInfo, OutputBackend, OutputDevice, OutputError, OutputStream};
use crate::output::Renderer;

#[cfg(test)]
mod tests;

/// How often the null device takes frames.
const PERIOD: Duration = Duration::from_millis(10);

/// The rates it plays.
const RATES: RangeInclusive<u32> = 8_000..=384_000;

/// A device that takes frames at its rate and discards them, as a real one would play them.
#[derive(Debug, Clone, Copy)]
pub struct NullOutput {
    format: DeviceFormat,
    default_rate: u32,
}

impl NullOutput {
    /// A null device playing `format`, or any other rate it's asked for.
    #[must_use]
    pub fn new(format: DeviceFormat) -> Self {
        Self {
            format,
            default_rate: format.sample_rate,
        }
    }
}

impl OutputBackend for NullOutput {
    fn devices(&self) -> Result<Vec<DeviceInfo>, OutputError> {
        Ok(vec![DeviceInfo {
            id: "null".to_owned(),
            name: "Null".to_owned(),
            is_default: true,
        }])
    }

    fn open(
        &self,
        _device: Option<&str>,
        rate: Option<u32>,
    ) -> Result<Box<dyn OutputDevice>, OutputError> {
        let sample_rate = super::rate_for(&[RATES], self.default_rate, rate);
        Ok(Box::new(Self {
            format: DeviceFormat {
                sample_rate,
                ..self.format
            },
            ..*self
        }))
    }
}

impl OutputDevice for NullOutput {
    fn format(&self) -> DeviceFormat {
        self.format
    }

    fn name(&self) -> &'static str {
        "Null"
    }

    fn rates(&self) -> Vec<RangeInclusive<u32>> {
        vec![RATES]
    }

    fn default_rate(&self) -> u32 {
        self.default_rate
    }

    fn start(
        self: Box<Self>,
        mut renderer: Renderer,
    ) -> Result<Box<dyn OutputStream>, OutputError> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let rate = u64::from(self.format.sample_rate);
        let channels = renderer.channels();
        let thread = thread::Builder::new()
            .name("sap-null-output".to_owned())
            .spawn(move || {
                let start = Instant::now();
                let mut taken: u64 = 0;
                let mut scratch = vec![0.0; channels * 4096];
                while !stopped.load(Ordering::Acquire) {
                    thread::sleep(PERIOD);
                    let due =
                        u64::try_from(start.elapsed().as_micros() * u128::from(rate) / 1_000_000)
                            .unwrap_or(u64::MAX);
                    while taken < due {
                        let frames = usize::try_from(due - taken).unwrap_or(usize::MAX).min(4096);
                        renderer.render(&mut scratch[..frames * channels]);
                        // Frames the ring didn't have were silence: they still took time.
                        taken += frames as u64;
                    }
                }
            })
            .map_err(|error| OutputError::HostUnavailable(format!("the null device ({error})")))?;
        Ok(Box::new(NullStream {
            stop,
            thread: Some(thread),
        }))
    }
}

struct NullStream {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl OutputStream for NullStream {
    fn failure(&self) -> Option<String> {
        None
    }
}

impl Drop for NullStream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
