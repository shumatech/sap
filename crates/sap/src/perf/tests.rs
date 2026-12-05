// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Every workload runs, small, in the gate, so a change that breaks one is found then and not
//! when profiling.

use std::time::Duration;

use super::report::{percentile, short};
use super::*;

/// The size the gate runs the UI workloads at.
const SMOKE_TRACKS: usize = 10_000;

fn smoke(name: &str, tracks: usize) -> Report {
    let options = Options {
        tracks: Some(tracks),
        ..Options::default()
    };
    run(workload(name).unwrap(), &options).unwrap()
}

#[test]
fn startup_draws_one_frame() {
    let report = smoke("startup", SMOKE_TRACKS);
    assert!(report.frames() >= 1);
    assert!(report.bytes() > 0);
}

#[test]
fn browse_runs() {
    let report = smoke("browse", SMOKE_TRACKS);
    assert!(report.frames() > 150, "{report}");
}

#[test]
fn filter_runs() {
    let report = smoke("filter", SMOKE_TRACKS);
    assert!(report.frames() > 20, "{report}");
}

#[test]
fn quick_find_runs() {
    let report = smoke("quick-find", SMOKE_TRACKS);
    assert!(report.frames() > 5, "{report}");
}

#[test]
fn playing_runs() {
    let report = smoke("playing", SMOKE_TRACKS);
    assert!(report.frames() >= 60, "{report}");
}

#[test]
fn queue_runs() {
    let report = smoke("queue", SMOKE_TRACKS);
    assert!(report.frames() > 100, "{report}");
}

#[test]
fn display_runs() {
    let report = smoke("display", SMOKE_TRACKS);
    assert!(report.frames() > 10, "{report}");
}

#[test]
fn scan_runs() {
    let report = smoke("scan", 30);
    assert!(report.to_string().contains("30 files"), "{report}");
}

#[test]
fn kitty_artwork_is_encoded() {
    let options = Options {
        tracks: Some(2_000),
        art: Art::Kitty,
        ..Options::default()
    };
    let report = run(workload("startup").unwrap(), &options).unwrap();
    assert!(report.frames() >= 2, "a frame, then the artwork: {report}");
}

#[test]
fn workloads_are_found_by_name() {
    assert_eq!(workload("browse").unwrap().name, "browse");
    let error = workload("brows").unwrap_err().to_string();
    assert!(error.contains("startup, browse"), "{error}");
}

#[test]
fn percentiles_are_nearest_rank() {
    let values: Vec<u32> = (1..=10).collect();
    assert_eq!(percentile(&values, 50), 5);
    assert_eq!(percentile(&values, 90), 9);
    assert_eq!(percentile(&values, 100), 10);
    assert_eq!(percentile(&values, 0), 1);
    assert_eq!(percentile::<u32>(&[], 50), 0);
}

#[test]
fn durations_are_short() {
    assert_eq!(short(Duration::from_nanos(850)), "850ns");
    assert_eq!(short(Duration::from_nanos(12_345)), "12.3µs");
    assert_eq!(short(Duration::from_micros(4_560)), "4.56ms");
    assert_eq!(short(Duration::from_millis(1_200)), "1.20s");
}
