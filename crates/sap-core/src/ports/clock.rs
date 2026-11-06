// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Time, behind a port so tests can control it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

/// A source of time. Code that waits or shows times takes a `Clock` instead of calling
/// `Instant::now` or `SystemTime::now`, so tests can run it on a [`ManualClock`].
pub trait Clock: Send + Sync {
    /// Monotonic time, for timers and debouncing.
    fn now(&self) -> Instant;

    /// Wall-clock time, for timestamps and relative times.
    fn wall(&self) -> SystemTime;
}

/// The real clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn wall(&self) -> SystemTime {
        SystemTime::now()
    }
}

/// A clock that only moves when told to. Both times start where they were when it was created
/// and advance together.
#[derive(Debug)]
pub struct ManualClock {
    start: Instant,
    wall_start: SystemTime,
    elapsed_nanos: AtomicU64,
}

impl ManualClock {
    /// A clock stopped at the current time.
    #[must_use]
    pub fn new() -> Self {
        Self::at(SystemTime::now())
    }

    /// A clock stopped with its wall time at `wall`.
    #[must_use]
    pub fn at(wall: SystemTime) -> Self {
        Self {
            start: Instant::now(),
            wall_start: wall,
            elapsed_nanos: AtomicU64::new(0),
        }
    }

    /// Moves the clock forward.
    pub fn advance(&self, by: Duration) {
        let nanos = u64::try_from(by.as_nanos()).unwrap_or(u64::MAX);
        self.elapsed_nanos.fetch_add(nanos, Ordering::Relaxed);
    }

    fn elapsed(&self) -> Duration {
        Duration::from_nanos(self.elapsed_nanos.load(Ordering::Relaxed))
    }
}

impl Default for ManualClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Instant {
        self.start + self.elapsed()
    }

    fn wall(&self) -> SystemTime {
        self.wall_start + self.elapsed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manual_clock_moves_only_when_advanced() {
        let wall = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let clock = ManualClock::at(wall);
        let start = clock.now();
        assert_eq!(clock.now(), start);
        assert_eq!(clock.wall(), wall);
        clock.advance(Duration::from_millis(1500));
        assert_eq!(clock.now() - start, Duration::from_millis(1500));
        assert_eq!(clock.wall(), wall + Duration::from_millis(1500));
    }

    #[test]
    fn the_system_clock_moves_forward() {
        let clock = SystemClock;
        let before = clock.now();
        assert!(clock.now() >= before);
        assert!(clock.wall() > SystemTime::UNIX_EPOCH);
    }

    #[test]
    fn clocks_work_as_trait_objects() {
        let clock: Box<dyn Clock> = Box::new(ManualClock::default());
        let _ = clock.now();
    }
}
