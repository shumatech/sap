// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! A track or album command (DESIGN.md §3.6b): the run loop is asked to hand the terminal over,
//! and what the runs did is reported once it's back.

use std::path::PathBuf;

use super::*;
use crate::app::command_plan::{CommandPlan, Run};
use crate::commands::{Ended, Failure, Outcome};

fn plan() -> CommandPlan {
    CommandPlan {
        command: "rsgain custom -s i \"$path\"".to_owned(),
        runs: vec![Run {
            directory: PathBuf::from("/music/Rush"),
            files: vec![PathBuf::from("/music/Rush/01 Tom Sawyer.flac")],
            env: Vec::new(),
            label: "~/Rush/01 Tom Sawyer.flac".to_owned(),
        }],
        tracks: 1,
        files: 1,
        directories: 1,
    }
}

#[test]
fn a_plan_asks_the_run_loop_to_hand_the_terminal_over_once() {
    let mut harness = AppHarness::new();
    let effects = harness.app_mut().run_commands(plan());
    assert_eq!(effects, [Effect::RunCommands]);
    assert_eq!(harness.app_mut().take_commands(), Some(plan()));
    assert_eq!(harness.app_mut().take_commands(), None, "taken");
}

#[test]
fn failures_go_to_the_error_view_and_a_toast_sums_them_up() {
    let mut harness = AppHarness::new();
    let failure = |label: &str, ended| Failure {
        label: label.to_owned(),
        ended,
    };
    harness.event(AppEvent::CommandsRan(Outcome {
        planned: 3,
        ran: 3,
        failures: vec![
            failure("~/Rush/01 Tom Sawyer.flac", Ended::Exit(2)),
            failure("~/Rush/02 Red Barchetta.flac", Ended::Exit(127)),
        ],
    }));
    assert_eq!(harness.take_effects(), [Effect::CommandsDone]);
    let errors: Vec<&str> = harness
        .app()
        .state()
        .toasts
        .errors()
        .map(|error| error.text.as_str())
        .collect();
    assert_eq!(
        errors,
        [
            "The command failed on ~/Rush/02 Red Barchetta.flac: exit 127: command not found",
            "The command failed on ~/Rush/01 Tom Sawyer.flac: exit 2",
        ]
    );
    assert_eq!(
        harness.toast(),
        Some(("Ran 3 times; 2 failed (press !)".to_owned(), true))
    );

    harness.event(AppEvent::CommandsRan(Outcome {
        planned: 1,
        ran: 1,
        failures: Vec::new(),
    }));
    assert_eq!(harness.take_effects(), [Effect::CommandsDone]);
    assert_eq!(harness.toast(), Some(("Ran once".to_owned(), false)));
    assert_eq!(harness.app().state().toasts.errors().len(), 2);
}
