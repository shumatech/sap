// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The work budgets' allocation counts (DESIGN.md §7.7): `dhat` in its testing mode is this
//! binary's global allocator, so it's a test binary of its own, and one test, since `dhat`
//! allows one profiler a process.

// Test code throughout: its helpers panic as its tests do.
#![allow(clippy::unwrap_used)]

use sap::perf::{self, Art, Options, Report};

#[global_allocator]
static ALLOCATOR: dhat::Alloc = dhat::Alloc;

/// The heap blocks allocated so far.
fn blocks() -> u64 {
    dhat::HeapStats::get().total_blocks
}

fn run(name: &str, tracks: usize) -> Report {
    let options = Options {
        tracks: Some(tracks),
        art: Art::Blocks,
        allocations: Some(blocks),
        ..Options::default()
    };
    perf::run(perf::workload(name).unwrap(), &options).unwrap()
}

/// Each frame's allocations in `steps`.
fn per_frame(report: &Report, steps: &[&str]) -> Vec<(&'static str, Vec<u64>)> {
    report
        .by_step()
        .into_iter()
        .filter(|(step, _)| steps.contains(step))
        .map(|(step, frames)| {
            let counts = frames
                .iter()
                .map(|frame| frame.counts.allocations)
                .collect();
            (step, counts)
        })
        .collect()
}

/// The most a frame of `steps` allocates.
fn most(report: &Report, steps: &[&str]) -> u64 {
    per_frame(report, steps)
        .into_iter()
        .flat_map(|(_, counts)| counts)
        .max()
        .unwrap_or(0)
}

#[test]
fn allocation_budgets() {
    let _profiler = dhat::Profiler::builder().testing().build();
    // What doesn't depend on the library's size: moving within a loaded list, paging, a tick.
    // A frame's allocations vary with what it shows (names' lengths, what's cut off), so twice
    // the library may cost a little more, but work over the whole library would cost double.
    let same_at_any_size = [
        ("browse", &["tracks down", "page down"][..]),
        ("playing", &["ticks"][..]),
        ("queue", &["down", "select", "page down"][..]),
    ];
    for (name, steps) in same_at_any_size {
        // Big enough that the scripts' moves don't wrap around a list to its *All* entry.
        let small = run(name, 4_000);
        let large = run(name, 8_000);
        let (small_most, large_most) = (most(&small, steps), most(&large, steps));
        assert!(
            large_most <= small_most + small_most / 4,
            "{name}: {small_most} allocations a frame at 4k tracks, {large_most} at 8k\n{:?}",
            per_frame(&large, steps)
        );
        insta::assert_snapshot!(format!("allocations_{name}"), large.counts_table(true));
    }
}
