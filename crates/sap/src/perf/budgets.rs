// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The work budgets (DESIGN.md §7.7): what the workloads may do, counted, so the checks give the
//! same answer on any machine. Invariants are asserted; each workload's totals are a snapshot,
//! which fails the gate on any change, better or worse, until it's reviewed.

use super::*;

/// The library size the budgets run at.
const TRACKS: usize = 10_000;

fn run_at(name: &str, tracks: usize, art: Art) -> Report {
    let options = Options {
        tracks: Some(tracks),
        art,
        ..Options::default()
    };
    run(workload(name).unwrap(), &options).unwrap()
}

/// The frames of `step`.
fn frames(report: &Report, step: &str) -> Vec<StepFrame> {
    report
        .by_step()
        .into_iter()
        .find(|(name, _)| *name == step)
        .unwrap_or_else(|| panic!("no step {step:?}"))
        .1
}

/// Each step's statements, in order.
fn statements(report: &Report) -> Vec<(&'static str, u64)> {
    report
        .by_step()
        .into_iter()
        .map(|(step, frames)| {
            (
                step,
                frames.iter().map(|frame| frame.counts.statements).sum(),
            )
        })
        .collect()
}

#[test]
fn moving_within_a_loaded_list_runs_no_statements() {
    let browse = run_at("browse", TRACKS, Art::Blocks);
    for step in [
        "to albums",
        "to tracks",
        "tracks down",
        "page down",
        "entry style",
    ] {
        for frame in frames(&browse, step) {
            assert_eq!(frame.counts.statements, 0, "browse, {step}");
        }
    }
    let queue = run_at("queue", TRACKS, Art::Blocks);
    for (step, frames) in queue.by_step() {
        if matches!(step, "startup" | "to the queue") {
            continue;
        }
        for frame in frames {
            assert_eq!(frame.counts.statements, 0, "queue, {step}");
        }
    }
}

#[test]
fn a_tick_while_playing_changes_one_row_and_nothing_else() {
    for art in [Art::Blocks, Art::Kitty] {
        let playing = run_at("playing", TRACKS, art);
        let ticks = frames(&playing, "ticks");
        assert_eq!(ticks.len(), 60, "{art:?}: a frame a second");
        for frame in ticks {
            let counts = frame.counts;
            assert_eq!(counts.statements, 0, "{art:?}");
            assert_eq!((counts.decodes, counts.encodes), (0, 0), "{art:?}");
            assert!(counts.rows <= 2, "{art:?}: {counts:?}");
        }
        // The key that adds to the queue (and shows a toast) doesn't touch the artwork either.
        for frame in frames(&playing, "add (toast)") {
            assert_eq!(
                (frame.counts.decodes, frame.counts.encodes),
                (0, 0),
                "{art:?}"
            );
        }
    }
}

#[test]
fn the_statements_dont_grow_with_the_library() {
    for name in ["browse", "playing", "queue", "quick-find"] {
        // Big enough that the scripts' moves don't wrap around a list to its *All* entry.
        let small = run_at(name, 5_000, Art::Off);
        let large = run_at(name, TRACKS, Art::Off);
        assert_eq!(statements(&small), statements(&large), "{name}");
    }
}

/// The totals of each UI workload, as a snapshot.
fn snapshot(name: &str) {
    let report = run_at(name, TRACKS, Art::Blocks);
    insta::assert_snapshot!(format!("budget_{name}"), report.counts_table(false));
}

#[test]
fn budget_startup() {
    snapshot("startup");
}

#[test]
fn budget_browse() {
    snapshot("browse");
}

#[test]
fn budget_filter() {
    snapshot("filter");
}

#[test]
fn budget_quick_find() {
    snapshot("quick-find");
}

#[test]
fn budget_playing() {
    snapshot("playing");
}

#[test]
fn budget_queue() {
    snapshot("queue");
}

#[test]
fn budget_display() {
    snapshot("display");
}
