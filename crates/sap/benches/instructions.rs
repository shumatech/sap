// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Instruction counts of sap's hot paths under Callgrind (`cargo xtask perf`, DESIGN.md §7.7),
//! on the saved library that `xtask perf` makes. On demand only: never in the gate or in CI.
//! Each benchmark's set-up (opening the library, getting to the view) isn't counted.

// Benchmark code: a failed set-up panics.
#![allow(clippy::unwrap_used, missing_docs)]
// The macros generate the benchmarks' public functions.
#![allow(clippy::must_use_candidate)]

use std::hint::black_box;
use std::time::Duration;

use gungraun::prelude::*;
use sap::perf::bench::{LIBRARY_ENV, Prepared, ScanFile, Session, prepared};

/// The benchmarks' set-up reads the saved library's path from the environment, which Gungraun
/// clears unless told.
fn config() -> LibraryBenchmarkConfig {
    let mut config = LibraryBenchmarkConfig::default();
    config.pass_through_env(LIBRARY_ENV);
    config
}

// Making the app and drawing its first frame: the Library's queries, artwork included.
#[library_benchmark(config = config())]
#[bench::library(setup = prepared)]
fn startup(prepared: Prepared) -> Session {
    black_box(Session::start(prepared))
}

fn showing(keys: &str) -> Session {
    Session::after(prepared(), keys)
}

fn queue() -> Session {
    Session::with_queue(prepared(), 5_000)
}

// A full frame of each view, redrawn.
#[library_benchmark(config = config())]
#[bench::library(setup = showing, args = ("1"))]
#[bench::queue(setup = queue)]
#[bench::playlists(setup = showing, args = ("3"))]
#[bench::sources(setup = showing, args = ("4"))]
#[bench::settings(setup = showing, args = ("5"))]
fn frame(mut session: Session) -> Session {
    session.redraw();
    black_box(session)
}

// One quick-find keystroke in the Tracks pane of every track.
#[library_benchmark(config = config())]
#[bench::every_track(setup = showing, args = ("home right home right / k a r o"))]
fn quick_find_key(mut session: Session) -> Session {
    session.keys("n");
    black_box(session)
}

// A filter typed in the filter bar, applied once the typing pauses: every Library query.
#[library_benchmark(config = config())]
#[bench::word(setup = showing, args = ("tab k a r o n"))]
#[bench::fields(setup = showing, args = ("tab g = r o c k space y > = 1 9 9 0"))]
fn filtered_refresh(mut session: Session) -> Session {
    session.wait(Duration::from_millis(200));
    black_box(session)
}

// Reading a file's tags and adding it to the library, as a scan does for each file.
#[library_benchmark]
#[bench::flac(setup = ScanFile::new, args = ("same-song.flac"))]
#[bench::mp3(setup = ScanFile::new, args = ("same-song-320.mp3"))]
fn scan_file(mut file: ScanFile) -> ScanFile {
    black_box(file.read_and_add());
    file
}

library_benchmark_group!(
    name = hot_paths;
    benchmarks = startup, frame, quick_find_key, filtered_refresh, scan_file
);

main!(library_benchmark_groups = hot_paths);
