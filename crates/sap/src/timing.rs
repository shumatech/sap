// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Frame timings (DESIGN.md §7.7, *Profiling*): how long each frame took, in the real terminal,
//! logged under the `sap_timing` target when it's enabled at `debug`
//! (`SAP_LOG=info,sap_timing=debug`). Off by default.
//!
//! For each frame: the time `App::update` took for the events since the last frame, `render`,
//! the flush (ratatui's diff and writing the escape sequences), the bytes written, and how long
//! the oldest of those events waited, from being sent on the bus to the end of the flush. At
//! exit, a summary: percentiles of each, the time to the first frame, and the slowest frames.
//! With `sap_timing` at `trace`, each frame is logged too.
//!
//! Whether timings are on is read once, at startup ([`init`]). Off, a [`FrameClock`] is empty
//! and each of its calls is one check; the bus checks [`enabled`] once per event before
//! stamping it. On, the clock is read at each phase's ends, and the figures go into fixed-size
//! histograms made once, so no frame allocates.

use std::fmt;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The log target.
pub const TARGET: &str = "sap_timing";

/// Whether timings are on: read from the log filter at startup.
static ENABLED: AtomicBool = AtomicBool::new(false);

/// When sap started, for the time to the first frame.
static LAUNCHED: OnceLock<Instant> = OnceLock::new();

/// Notes when sap started. The first call counts.
pub fn mark_launch() {
    let _ = LAUNCHED.set(Instant::now());
}

/// Turns timings on if the log filter enables [`TARGET`] at `debug`. Called once logging is set
/// up.
pub fn init() {
    let on = tracing::enabled!(target: "sap_timing", tracing::Level::DEBUG);
    ENABLED.store(on, Ordering::Relaxed);
}

/// Whether frame timings are on.
#[must_use]
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// The time now, if timings are on: for stamping an event as it's sent.
#[must_use]
pub fn stamp() -> Option<Instant> {
    enabled().then(Instant::now)
}

/// Bits of a value kept below its leading one: each power of two is split in eight buckets, so
/// a percentile is within an eighth of the true value.
const SUB_BITS: u32 = 3;
const SUB: usize = 1 << SUB_BITS;
/// The largest power of two kept apart; anything larger counts in the last bucket.
const TOP_POWER: u32 = 40;
const BUCKETS: usize = SUB + (TOP_POWER - SUB_BITS + 1) as usize * SUB;

/// Counts of values in logarithmic buckets, with the exact maximum: microseconds or bytes.
#[derive(Clone)]
pub(crate) struct Histogram {
    counts: [u32; BUCKETS],
    count: u64,
    max: u64,
}

impl Histogram {
    pub(crate) const fn new() -> Self {
        Self {
            counts: [0; BUCKETS],
            count: 0,
            max: 0,
        }
    }

    fn bucket(value: u64) -> usize {
        let value = value.min((1 << (TOP_POWER + 1)) - 1);
        if value < SUB as u64 {
            return usize::try_from(value).unwrap_or(0);
        }
        let power = value.ilog2();
        let sub = (value >> (power - SUB_BITS)) & (SUB as u64 - 1);
        SUB + (power - SUB_BITS) as usize * SUB + usize::try_from(sub).unwrap_or(0)
    }

    /// The largest value bucket `index` holds.
    fn upper(index: usize) -> u64 {
        if index < SUB {
            return index as u64;
        }
        let power = (index - SUB) / SUB + SUB_BITS as usize;
        let sub = ((index - SUB) % SUB) as u64;
        ((SUB as u64 + sub + 1) << (power - SUB_BITS as usize)) - 1
    }

    pub(crate) fn record(&mut self, value: u64) {
        self.counts[Self::bucket(value)] += 1;
        self.count += 1;
        self.max = self.max.max(value);
    }

    pub(crate) fn count(&self) -> u64 {
        self.count
    }

    /// The `p`th percentile (0–100), nearest rank: its bucket's largest value (so within an
    /// eighth above the true one), but no more than the maximum.
    pub(crate) fn percentile(&self, p: u64) -> u64 {
        if self.count == 0 {
            return 0;
        }
        let rank = (self.count * p).div_ceil(100).clamp(1, self.count);
        let mut seen = 0;
        for (index, &count) in self.counts.iter().enumerate() {
            seen += u64::from(count);
            if seen >= rank {
                // The last bucket has no top: anything past it counts there.
                return if index == BUCKETS - 1 {
                    self.max
                } else {
                    Self::upper(index).min(self.max)
                };
            }
        }
        self.max
    }
}

/// One frame's figures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Frame {
    /// The event that began it (the oldest since the last frame), if one did.
    pub(crate) event: Option<&'static str>,
    pub(crate) update: Duration,
    pub(crate) render: Duration,
    pub(crate) flush: Duration,
    /// From that event being sent to the end of the flush.
    pub(crate) wait: Option<Duration>,
    pub(crate) bytes: u64,
}

impl Frame {
    /// What makes a frame slow: its event's wait, or else its own time.
    fn weight(&self) -> Duration {
        self.wait.unwrap_or(self.update + self.render + self.flush)
    }
}

/// How many of the slowest frames the summary lists.
const SLOWEST: usize = 10;

/// Every frame's figures, summed up.
pub(crate) struct Recorder {
    update: Histogram,
    render: Histogram,
    flush: Histogram,
    wait: Histogram,
    bytes: Histogram,
    slowest: [Option<Frame>; SLOWEST],
    first: Option<Duration>,
}

impl Recorder {
    pub(crate) const fn new() -> Self {
        Self {
            update: Histogram::new(),
            render: Histogram::new(),
            flush: Histogram::new(),
            wait: Histogram::new(),
            bytes: Histogram::new(),
            slowest: [None; SLOWEST],
            first: None,
        }
    }

    pub(crate) fn record(&mut self, frame: Frame, since_launch: Option<Duration>) {
        if self.first.is_none() {
            self.first = since_launch;
        }
        self.update.record(micros(frame.update));
        self.render.record(micros(frame.render));
        self.flush.record(micros(frame.flush));
        if let Some(wait) = frame.wait {
            self.wait.record(micros(wait));
        }
        self.bytes.record(frame.bytes);
        // Kept slowest first; a faster frame than the last kept one isn't.
        let at = self
            .slowest
            .iter()
            .position(|kept| kept.is_none_or(|kept| frame.weight() > kept.weight()));
        if let Some(at) = at {
            self.slowest[at..].rotate_right(1);
            self.slowest[at] = Some(frame);
        }
    }

    pub(crate) fn frames(&self) -> u64 {
        self.bytes.count()
    }
}

fn micros(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

/// Microseconds in a few characters: `850µs`, `4.6ms`, `1.20s`.
fn short(micros: u64) -> String {
    if micros < 1_000 {
        format!("{micros}µs")
    } else if micros < 1_000_000 {
        #[allow(clippy::cast_precision_loss)]
        let ms = micros as f64 / 1e3;
        format!("{ms:.1}ms")
    } else {
        #[allow(clippy::cast_precision_loss)]
        let s = micros as f64 / 1e6;
        format!("{s:.2}s")
    }
}

/// A line of the summary: its name, its figures, and how to show one.
type Row<'a> = (&'a str, &'a Histogram, fn(u64) -> String);

impl fmt::Display for Recorder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "frame timings: {} frames", self.frames())?;
        if let Some(first) = self.first {
            write!(f, ", the first {} after launch", short(micros(first)))?;
        }
        writeln!(f)?;
        // A percentile is the top of its bucket, which a reader could take for an exact figure.
        writeln!(
            f,
            "(p50, p90 and p99 are up to an eighth above the true value; max is exact)"
        )?;
        writeln!(
            f,
            "{:<14}{:>9}{:>9}{:>9}{:>9}",
            "", "p50", "p90", "p99", "max"
        )?;
        let rows: [Row<'_>; 5] = [
            ("update", &self.update, short),
            ("render", &self.render, short),
            ("flush", &self.flush, short),
            ("event→flush", &self.wait, short),
            ("bytes", &self.bytes, |bytes| bytes.to_string()),
        ];
        for (name, histogram, show) in rows {
            write!(f, "{name:<14}")?;
            for p in [50, 90, 99, 100] {
                write!(f, "{:>9}", show(histogram.percentile(p)))?;
            }
            writeln!(f)?;
        }
        write!(
            f,
            "slowest (event: event→flush; update/render/flush; bytes):"
        )?;
        for frame in self.slowest.iter().flatten() {
            write!(
                f,
                "\n  {}: {}; {}/{}/{}; {}",
                frame.event.unwrap_or("redraw"),
                frame
                    .wait
                    .map_or_else(|| "-".to_owned(), |wait| short(micros(wait))),
                short(micros(frame.update)),
                short(micros(frame.render)),
                short(micros(frame.flush)),
                frame.bytes
            )?;
        }
        Ok(())
    }
}

/// The run loop's frame clock: empty when timings are off, so each call is one check.
#[derive(Default)]
pub struct FrameClock(Option<Box<Clock>>);

struct Clock {
    recorder: Recorder,
    /// The updates since the last frame, and the oldest event among them.
    update: Duration,
    oldest: Option<(&'static str, Option<Instant>)>,
    /// When the frame being drawn started, and the bytes written before it.
    drawing: Option<(Instant, u64)>,
}

impl FrameClock {
    /// A clock that runs if timings are on.
    #[must_use]
    pub fn new() -> Self {
        Self(enabled().then(|| {
            Box::new(Clock {
                recorder: Recorder::new(),
                update: Duration::ZERO,
                oldest: None,
                drawing: None,
            })
        }))
    }

    /// The time now, if the clock runs: the start of an update or a render.
    #[must_use]
    pub fn now(&self) -> Option<Instant> {
        self.0.as_ref().map(|_| Instant::now())
    }

    /// An update of the event `kind`, sent at `sent`, that began at `start` has ended.
    pub fn updated(&mut self, kind: &'static str, sent: Option<Instant>, start: Option<Instant>) {
        let (Some(clock), Some(start)) = (&mut self.0, start) else {
            return;
        };
        clock.update += start.elapsed();
        if clock.oldest.is_none() {
            clock.oldest = Some((kind, sent));
        }
    }

    /// A frame begins, with `bytes` written to the terminal so far.
    pub fn drawing(&mut self, bytes: u64) {
        if let Some(clock) = &mut self.0 {
            clock.drawing = Some((Instant::now(), bytes));
        }
    }

    /// The frame has been flushed: `render` took what it took, and `bytes` have been written
    /// to the terminal in all.
    pub fn drawn(&mut self, render: Option<Duration>, bytes: u64) {
        let Some(clock) = &mut self.0 else { return };
        let Some((start, before)) = clock.drawing.take() else {
            return;
        };
        let end = Instant::now();
        let render = render.unwrap_or_default();
        let (event, sent) = clock.oldest.take().unzip();
        let frame = Frame {
            event,
            update: std::mem::take(&mut clock.update),
            render,
            flush: end.duration_since(start).saturating_sub(render),
            wait: sent.flatten().map(|sent| end.duration_since(sent)),
            bytes: bytes.saturating_sub(before),
        };
        tracing::trace!(
            target: "sap_timing",
            event = frame.event.unwrap_or("redraw"),
            update_us = micros(frame.update),
            render_us = micros(frame.render),
            flush_us = micros(frame.flush),
            wait_us = frame.wait.map(micros),
            bytes = frame.bytes,
            "frame"
        );
        let since_launch = LAUNCHED.get().map(|launched| end.duration_since(*launched));
        clock.recorder.record(frame, since_launch);
    }

    /// Whether the clock runs.
    #[must_use]
    pub fn runs(&self) -> bool {
        self.0.is_some()
    }
}

/// Logs the summary, if the clock ran and drew anything.
impl Drop for FrameClock {
    fn drop(&mut self) {
        if let Some(clock) = &self.0
            && clock.recorder.frames() > 0
        {
            tracing::debug!(target: "sap_timing", "{}", clock.recorder);
        }
    }
}

#[cfg(test)]
mod tests;
