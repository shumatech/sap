// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The performance workloads (DESIGN.md §7.7): scenarios a user would go through, run headless
//! on a generated library, for profiling (`cargo xtask profile`) and, later, the work budgets.
//!
//! A UI workload is the real [`App`](crate::app::App) in the scenario-test harness, reading a
//! [`LibraryFixture::synthetic`] library through the real `ReadConn`. Each event it delivers is
//! followed by a frame, as in the run loop, drawn through ratatui's crossterm backend into a
//! byte counter, so the escape sequences are made and counted as a terminal would get them.
//! The scan workload scans copies of the audio fixtures.
//!
//! ```text
//! let report = perf::run(perf::workload("browse")?, &Options::default())?;
//! println!("{report}");
//! ```

pub mod bench;
#[cfg(test)]
mod budgets;
mod driver;
mod report;
mod scan;
mod scripts;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::bail;
use ratatui::layout::Size;
use sap_library::fixture::{LibraryFixture, SyntheticArt};

use self::driver::Driver;
pub use self::report::{Counts, Phase, Report, StepFrame};

/// A scenario.
#[derive(Debug)]
pub struct Workload {
    /// Its name, as `cargo xtask profile` takes it.
    pub name: &'static str,
    /// What it does, in a line.
    pub about: &'static str,
    /// How many tracks it runs on unless told otherwise: the library's, or for the scan the
    /// files'.
    pub default_tracks: usize,
    kind: Kind,
}

#[derive(Debug)]
enum Kind {
    /// The app, driven by a script.
    Ui(fn(&mut Driver)),
    /// Scanning a folder source.
    Scan,
}

/// Every workload.
pub const WORKLOADS: [Workload; 8] = [
    Workload {
        name: "startup",
        about: "Make the app and draw the first Library frame",
        default_tracks: 100_000,
        kind: Kind::Ui(scripts::startup),
    },
    Workload {
        name: "browse",
        about: "Move through artists, albums and tracks, page, change entry styles",
        default_tracks: 100_000,
        kind: Kind::Ui(scripts::browse),
    },
    Workload {
        name: "filter",
        about: "Type a filter word by word in the filter bar, then clear it",
        default_tracks: 100_000,
        kind: Kind::Ui(scripts::filter),
    },
    Workload {
        name: "quick-find",
        about: "Quick-find five characters in the Tracks pane of every track, then Esc",
        default_tracks: 100_000,
        kind: Kind::Ui(scripts::quick_find),
    },
    Workload {
        name: "playing",
        about: "A minute of progress ticks while playing, with a toast",
        default_tracks: 100_000,
        kind: Kind::Ui(scripts::playing),
    },
    Workload {
        name: "queue",
        about: "A 5,000-entry queue: move, select a block and move it, undo, sort, page",
        default_tracks: 100_000,
        kind: Kind::Ui(scripts::queue),
    },
    Workload {
        name: "display",
        about: "Resize through four sizes, switch inline and back, change the player layout",
        default_tracks: 100_000,
        kind: Kind::Ui(scripts::display),
    },
    Workload {
        name: "scan",
        about: "Scan copies of the audio fixtures in a folder source",
        default_tracks: 2_000,
        kind: Kind::Scan,
    },
];

/// The workload named `name`.
///
/// # Errors
///
/// There's no such workload.
pub fn workload(name: &str) -> anyhow::Result<&'static Workload> {
    if let Some(workload) = WORKLOADS.iter().find(|workload| workload.name == name) {
        return Ok(workload);
    }
    let names: Vec<_> = WORKLOADS.iter().map(|workload| workload.name).collect();
    bail!("no workload `{name}` (the workloads: {})", names.join(", "))
}

/// How a workload runs.
#[derive(Debug, Clone)]
pub struct Options {
    /// The library's tracks, or the scan's files; the workload's default when `None`.
    pub tracks: Option<usize>,
    /// The generated library's seed.
    pub seed: u64,
    /// The artwork drawn.
    pub art: Art,
    /// The terminal's size.
    pub size: Size,
    /// How many times the scenario runs, each on a new app over the same library.
    pub repeat: usize,
    /// Where the scan's files go.
    pub scratch: PathBuf,
    /// The heap allocations made so far, for counting each frame's (the allocations test
    /// gives one; nothing else needs a counting allocator).
    pub allocations: Option<fn() -> u64>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            tracks: None,
            seed: 1,
            art: Art::Blocks,
            size: Size::new(120, 40),
            repeat: 1,
            scratch: std::env::temp_dir(),
            allocations: None,
        }
    }
}

/// The artwork a UI workload draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Art {
    /// None: `ui.artwork = "off"`.
    Off,
    /// sap's own block and sextant art.
    Blocks,
    /// Images in kitty's protocol, encoded for real.
    Kitty,
}

impl std::str::FromStr for Art {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> anyhow::Result<Self> {
        Ok(match text {
            "off" => Self::Off,
            "blocks" => Self::Blocks,
            "kitty" => Self::Kitty,
            _ => bail!("no artwork `{text}` (off, blocks or kitty)"),
        })
    }
}

/// Runs `workload` with `options`.
///
/// # Errors
///
/// The scan's files can't be made, or the scan fails.
pub fn run(workload: &Workload, options: &Options) -> anyhow::Result<Report> {
    let tracks = options.tracks.unwrap_or(workload.default_tracks);
    match workload.kind {
        Kind::Ui(script) => {
            let mut library = LibraryFixture::synthetic(tracks, options.seed);
            let art = Arc::new(SyntheticArt::new());
            let mut report = Report::new(workload.name, tracks);
            for _ in 0..options.repeat.max(1) {
                let mut driver = Driver::new(library, options, &art);
                script(&mut driver);
                library = driver.finish(&mut report);
            }
            Ok(report)
        }
        Kind::Scan => scan::run(workload.name, tracks, options),
    }
}
