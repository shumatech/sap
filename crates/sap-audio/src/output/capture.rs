// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! A device for tests that records what it's given.

use std::ops::RangeInclusive;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::{DeviceFormat, DeviceInfo, OutputBackend, OutputDevice, OutputError, OutputStream};
use crate::output::Renderer;

#[cfg(test)]
mod tests;

/// Frames taken at a time.
const BLOCK: usize = 1024;

#[derive(Debug)]
struct Recorded {
    samples: Mutex<Vec<f32>>,
    /// Set by [`Capture::lose`]: the playing stream fails.
    failure: Mutex<Option<String>>,
    /// Frames the device may still take ([`Capture::hold`], [`Capture::allow`]); `usize::MAX`
    /// for no limit.
    allowance: AtomicUsize,
    /// Opens to refuse, then the rate of each open made.
    refuse: AtomicUsize,
    opens: Mutex<Vec<u32>>,
}

impl Default for Recorded {
    fn default() -> Self {
        Self {
            samples: Mutex::default(),
            failure: Mutex::default(),
            allowance: AtomicUsize::new(usize::MAX),
            refuse: AtomicUsize::new(0),
            opens: Mutex::default(),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A device that takes frames as fast as they arrive and records them, so a test sees exactly
/// what would have played, without waiting for it. Only frames from the ring are recorded:
/// nothing while the ring is empty or paused.
#[derive(Debug, Clone)]
pub struct CaptureOutput {
    format: DeviceFormat,
    default_rate: u32,
    /// The rates it plays besides its default.
    rates: Arc<[u32]>,
    recorded: Arc<Recorded>,
}

/// A test's view of a [`CaptureOutput`].
#[derive(Debug, Clone)]
pub struct Capture {
    recorded: Arc<Recorded>,
    channels: usize,
}

impl CaptureOutput {
    /// A capture device playing `format` and no other rate, and the handle to what it
    /// records.
    #[must_use]
    pub fn new(format: DeviceFormat) -> (Self, Capture) {
        Self::with_rates(format, &[])
    }

    /// A capture device playing `format`, or any of `rates` when asked for one.
    #[must_use]
    pub fn with_rates(format: DeviceFormat, rates: &[u32]) -> (Self, Capture) {
        let recorded = Arc::new(Recorded::default());
        let capture = Capture {
            recorded: Arc::clone(&recorded),
            channels: usize::from(format.channels.max(1)),
        };
        let output = Self {
            format,
            default_rate: format.sample_rate,
            rates: rates.into(),
            recorded,
        };
        (output, capture)
    }
}

impl Capture {
    /// Everything recorded, interleaved.
    #[must_use]
    pub fn samples(&self) -> Vec<f32> {
        lock(&self.recorded.samples).clone()
    }

    /// The number of frames recorded.
    #[must_use]
    pub fn frames(&self) -> usize {
        lock(&self.recorded.samples).len() / self.channels
    }

    /// Takes the recording, leaving it empty.
    #[must_use]
    pub fn take(&self) -> Vec<f32> {
        std::mem::take(&mut *lock(&self.recorded.samples))
    }

    /// Waits until at least `frames` frames are recorded; false if `timeout` passes first.
    #[must_use]
    pub fn wait_for(&self, frames: usize, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while self.frames() < frames {
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(1));
        }
        true
    }

    /// Stops the device taking frames (`true`) until released (`false`), so a test can act
    /// while the ring holds what the engine pushed.
    pub fn hold(&self, held: bool) {
        let allowance = if held { 0 } else { usize::MAX };
        self.recorded.allowance.store(allowance, Ordering::Release);
    }

    /// Lets the device take `frames` more frames, then holds it again.
    pub fn allow(&self, frames: usize) {
        self.recorded.allowance.store(frames, Ordering::Release);
    }

    /// Makes the playing stream fail with `reason`, as an unplugged device does.
    pub fn lose(&self, reason: &str) {
        *lock(&self.recorded.failure) = Some(reason.to_owned());
    }

    /// Makes the next `count` opens fail.
    pub fn refuse_opens(&self, count: usize) {
        self.recorded.refuse.store(count, Ordering::Release);
    }

    /// The number of times the device was opened.
    #[must_use]
    pub fn opens(&self) -> usize {
        lock(&self.recorded.opens).len()
    }

    /// The rate the device was opened at, each time.
    #[must_use]
    pub fn rates(&self) -> Vec<u32> {
        lock(&self.recorded.opens).clone()
    }
}

impl OutputBackend for CaptureOutput {
    fn devices(&self) -> Result<Vec<DeviceInfo>, OutputError> {
        Ok(vec![DeviceInfo {
            id: "capture".to_owned(),
            name: "Capture".to_owned(),
            is_default: true,
        }])
    }

    fn open(
        &self,
        _device: Option<&str>,
        rate: Option<u32>,
    ) -> Result<Box<dyn OutputDevice>, OutputError> {
        let refused = self
            .recorded
            .refuse
            .try_update(Ordering::AcqRel, Ordering::Acquire, |left| {
                left.checked_sub(1)
            })
            .is_ok();
        if refused {
            return Err(OutputError::NoDevice("capture".to_owned()));
        }
        let sample_rate = super::rate_for(&self.rates(), self.default_rate, rate);
        lock(&self.recorded.opens).push(sample_rate);
        // A new stream starts healthy.
        *lock(&self.recorded.failure) = None;
        Ok(Box::new(Self {
            format: DeviceFormat {
                sample_rate,
                ..self.format
            },
            ..self.clone()
        }))
    }
}

impl OutputDevice for CaptureOutput {
    fn format(&self) -> DeviceFormat {
        self.format
    }

    fn name(&self) -> &'static str {
        "Capture"
    }

    fn rates(&self) -> Vec<RangeInclusive<u32>> {
        std::iter::once(self.default_rate)
            .chain(self.rates.iter().copied())
            .map(|rate| rate..=rate)
            .collect()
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
        let recorded = Arc::clone(&self.recorded);
        let channels = renderer.channels();
        let thread = thread::Builder::new()
            .name("sap-capture-output".to_owned())
            .spawn(move || {
                let mut block = vec![0.0; BLOCK * channels];
                while !stopped.load(Ordering::Acquire) {
                    let allowance = recorded.allowance.load(Ordering::Acquire);
                    if allowance == 0 || lock(&recorded.failure).is_some() {
                        thread::sleep(Duration::from_millis(1));
                        continue;
                    }
                    let room = allowance.min(BLOCK) * channels;
                    let frames = renderer.render(&mut block[..room]);
                    if frames == 0 {
                        thread::sleep(Duration::from_millis(1));
                        continue;
                    }
                    lock(&recorded.samples).extend_from_slice(&block[..frames * channels]);
                    if allowance != usize::MAX {
                        // Only this thread lowers it, so a test's new allowance isn't lost
                        // unless it lands in between.
                        let _ = recorded.allowance.compare_exchange(
                            allowance,
                            allowance - frames,
                            Ordering::AcqRel,
                            Ordering::Acquire,
                        );
                    }
                }
            })
            .map_err(|error| {
                OutputError::HostUnavailable(format!("the capture device ({error})"))
            })?;
        Ok(Box::new(CaptureStream {
            stop,
            thread: Some(thread),
            recorded: Arc::clone(&self.recorded),
        }))
    }
}

struct CaptureStream {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    recorded: Arc<Recorded>,
}

impl OutputStream for CaptureStream {
    fn failure(&self) -> Option<String> {
        lock(&self.recorded.failure).clone()
    }
}

impl Drop for CaptureStream {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
