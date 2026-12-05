// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! What a workload cost: each frame's time in each phase and the bytes it wrote, grouped by the
//! script's steps, with percentiles.

use std::fmt;
use std::time::Duration;

/// Where a frame's time went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// `App::update` for the events since the last frame.
    Update,
    /// `App::render`: building the frame's buffer.
    Render,
    /// ratatui's diff of the buffer against the last one, and writing the escape sequences.
    Flush,
    /// Decoding and encoding artwork. sap does this on a worker thread, so it's apart from the
    /// UI thread's time.
    Art,
}

impl Phase {
    /// Every phase, in the order a frame goes through them.
    pub const ALL: [Self; 4] = [Self::Update, Self::Render, Self::Flush, Self::Art];

    fn name(self) -> &'static str {
        match self {
            Self::Update => "update",
            Self::Render => "render",
            Self::Flush => "flush",
            Self::Art => "art",
        }
    }
}

/// One frame: its step, its phases' times, and the work done since the frame before (its
/// update included).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Frame {
    pub(crate) step: &'static str,
    pub(crate) times: [Duration; 4],
    pub(crate) bytes: u64,
    pub(crate) counts: Counts,
}

/// Work counted, the same on any machine (DESIGN.md §7.7, *Work budgets*).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// SQL statements run.
    pub statements: u64,
    /// Pictures decoded.
    pub decodes: u64,
    /// Artwork encodings made.
    pub encodes: u64,
    /// Cells that differ from the last frame's.
    pub cells: u64,
    /// The rows those cells are on.
    pub rows: u64,
    /// Heap allocations, when the run has an allocation probe.
    pub allocations: u64,
}

impl std::ops::Add for Counts {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            statements: self.statements + other.statements,
            decodes: self.decodes + other.decodes,
            encodes: self.encodes + other.encodes,
            cells: self.cells + other.cells,
            rows: self.rows + other.rows,
            allocations: self.allocations + other.allocations,
        }
    }
}

impl Frame {
    pub(crate) fn time(&self, phase: Phase) -> Duration {
        self.times[phase as usize]
    }

    /// The UI thread's time: everything but the artwork.
    fn ui(&self) -> Duration {
        self.time(Phase::Update) + self.time(Phase::Render) + self.time(Phase::Flush)
    }
}

/// A workload's results.
#[derive(Debug)]
pub struct Report {
    name: &'static str,
    tracks: usize,
    runs: usize,
    frames: Vec<Frame>,
    /// The scan's time, each run.
    scans: Vec<Duration>,
    /// The last scan's tracks read, and files that couldn't be.
    scanned: (usize, usize),
}

impl Report {
    pub(crate) fn new(name: &'static str, tracks: usize) -> Self {
        Self {
            name,
            tracks,
            runs: 0,
            frames: Vec::new(),
            scans: Vec::new(),
            scanned: (0, 0),
        }
    }

    pub(crate) fn add_run(&mut self, frames: Vec<Frame>) {
        self.runs += 1;
        self.frames.extend(frames);
    }

    pub(crate) fn add_scan(&mut self, took: Duration, read: usize, failed: usize) {
        self.runs += 1;
        self.scans.push(took);
        self.scanned = (read, failed);
    }

    /// How many frames were drawn.
    #[must_use]
    pub fn frames(&self) -> usize {
        self.frames.len()
    }

    /// The bytes all the frames wrote.
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.frames.iter().map(|frame| frame.bytes).sum()
    }

    /// Each step's frames, in the order the steps first came.
    #[must_use]
    pub fn by_step(&self) -> Vec<(&'static str, Vec<StepFrame>)> {
        self.steps()
            .into_iter()
            .map(|step| {
                let frames = self
                    .frames
                    .iter()
                    .filter(|frame| frame.step == step)
                    .map(|frame| StepFrame {
                        bytes: frame.bytes,
                        counts: frame.counts,
                    })
                    .collect();
                (step, frames)
            })
            .collect()
    }

    /// The work each step did, in all, as a table that's the same on any machine: for the work
    /// budgets' snapshots. Allocations are left out unless `allocations`.
    #[must_use]
    pub fn counts_table(&self, allocations: bool) -> String {
        use std::fmt::Write as _;
        let mut out = format!(
            "{} · {} tracks · {} {}\n{:<18} {:>6} {:>10} {:>7} {:>7} {:>7} {:>7} {:>8}",
            self.name,
            self.tracks,
            self.runs,
            if self.runs == 1 { "run" } else { "runs" },
            "step",
            "frames",
            "statements",
            "decodes",
            "encodes",
            "cells",
            "rows",
            "bytes"
        );
        if allocations {
            let _ = write!(out, " {:>11}", "allocations");
        }
        for (step, frames) in self.by_step() {
            let total = frames
                .iter()
                .fold(Counts::default(), |total, frame| total + frame.counts);
            let bytes: u64 = frames.iter().map(|frame| frame.bytes).sum();
            let _ = write!(
                out,
                "\n{step:<18} {:>6} {:>10} {:>7} {:>7} {:>7} {:>7} {bytes:>8}",
                frames.len(),
                total.statements,
                total.decodes,
                total.encodes,
                total.cells,
                total.rows
            );
            if allocations {
                let _ = write!(out, " {:>11}", total.allocations);
            }
        }
        out
    }

    /// The steps, in the order they first came.
    fn steps(&self) -> Vec<&'static str> {
        let mut steps: Vec<&'static str> = Vec::new();
        for frame in &self.frames {
            if !steps.contains(&frame.step) {
                steps.push(frame.step);
            }
        }
        steps
    }
}

/// One frame of a step, for checking budgets: the bytes it wrote and the work it did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepFrame {
    /// Bytes written to the terminal.
    pub bytes: u64,
    /// The work counted.
    pub counts: Counts,
}

/// The `p`th percentile (0–100) of sorted `values`, nearest rank.
pub(crate) fn percentile<T: Copy + Default>(sorted: &[T], p: usize) -> T {
    if sorted.is_empty() {
        return T::default();
    }
    let rank = (sorted.len() * p).div_ceil(100).clamp(1, sorted.len());
    sorted[rank - 1]
}

/// A duration in a few characters: `850ns`, `12.3µs`, `4.56ms`, `1.20s`.
pub(crate) fn short(duration: Duration) -> String {
    let nanos = duration.as_nanos();
    if nanos < 1_000 {
        format!("{nanos}ns")
    } else if nanos < 1_000_000 {
        format!("{:.1}µs", duration.as_secs_f64() * 1e6)
    } else if nanos < 1_000_000_000 {
        format!("{:.2}ms", duration.as_secs_f64() * 1e3)
    } else {
        format!("{:.2}s", duration.as_secs_f64())
    }
}

/// `p50/p90/max` of a phase over some frames.
fn spread(frames: &[&Frame], time: impl Fn(&Frame) -> Duration) -> String {
    let mut times: Vec<Duration> = frames.iter().map(|frame| time(frame)).collect();
    times.sort_unstable();
    format!(
        "{}/{}/{}",
        short(percentile(&times, 50)),
        short(percentile(&times, 90)),
        short(percentile(&times, 100))
    )
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let runs = if self.runs == 1 { "run" } else { "runs" };
        if !self.scans.is_empty() {
            let total: Duration = self.scans.iter().sum();
            let per_run = total / u32::try_from(self.scans.len()).unwrap_or(1);
            let per_file = per_run / u32::try_from(self.tracks.max(1)).unwrap_or(1);
            let (read, failed) = self.scanned;
            return writeln!(
                f,
                "{} · {} files ({read} read, {failed} not audio) · {} {runs} · {} a scan · {} a \
                 file",
                self.name,
                self.tracks,
                self.runs,
                short(per_run),
                short(per_file)
            );
        }
        let ui: Duration = self.frames.iter().map(Frame::ui).sum();
        writeln!(
            f,
            "{} · {} tracks · {} {runs} · {} frames · {} on the UI thread",
            self.name,
            self.tracks,
            self.runs,
            self.frames.len(),
            short(ui)
        )?;
        writeln!(
            f,
            "times are p50/p90/max; art is encoded off the UI thread in sap"
        )?;
        write!(f, "{:<18} {:>6}", "step", "frames")?;
        for phase in Phase::ALL {
            write!(f, "  {:<26}", phase.name())?;
        }
        writeln!(f, "  {:>14}", "bytes p50/max")?;
        let mut rows: Vec<(&str, Vec<&Frame>)> = self
            .steps()
            .into_iter()
            .map(|step| {
                let frames = self
                    .frames
                    .iter()
                    .filter(|frame| frame.step == step)
                    .collect();
                (step, frames)
            })
            .collect();
        rows.push(("all", self.frames.iter().collect()));
        for (step, frames) in rows {
            write!(f, "{step:<18} {:>6}", frames.len())?;
            for phase in Phase::ALL {
                write!(f, "  {:<26}", spread(&frames, |frame| frame.time(phase)))?;
            }
            let mut bytes: Vec<u64> = frames.iter().map(|frame| frame.bytes).collect();
            bytes.sort_unstable();
            writeln!(
                f,
                "  {:>14}",
                format!("{}/{}", percentile(&bytes, 50), percentile(&bytes, 100))
            )?;
        }
        Ok(())
    }
}
