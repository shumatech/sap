// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! A track or album command (DESIGN.md §3.6b): the run loop is asked to hand the terminal over,
//! and what the runs did is reported once it's back.

use std::path::PathBuf;

use sap_core::queue::EntryId;
use sap_library::{Failed, LibraryCommand, RereadReport};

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

#[test]
fn the_files_run_on_are_read_again_once_the_runs_are_done_failed_or_not() {
    let mut harness = AppHarness::new();
    let mut plan = plan();
    plan.runs.push(Run {
        directory: PathBuf::from("/music/Rush/CD2"),
        files: vec![
            PathBuf::from("/music/Rush/CD2/01 YYZ.flac"),
            PathBuf::from("/music/Rush/CD2/02 Limelight.flac"),
        ],
        env: Vec::new(),
        label: "~/Rush/CD2 · 2 files".to_owned(),
    });
    harness.app_mut().run_commands(plan);
    assert_eq!(harness.library_commands(), [], "not until they've run");
    harness.event(AppEvent::CommandsRan(Outcome {
        planned: 2,
        ran: 1,
        failures: vec![Failure {
            label: "~/Rush/01 Tom Sawyer.flac".to_owned(),
            ended: Ended::Signal(2),
        }],
    }));
    let file = |path: &str| Locator::File(PathBuf::from(path));
    assert_eq!(
        harness.library_commands(),
        [LibraryCommand::Reread(vec![
            file("/music/Rush/01 Tom Sawyer.flac"),
            file("/music/Rush/CD2/01 YYZ.flac"),
            file("/music/Rush/CD2/02 Limelight.flac"),
        ])]
    );
    harness.event(AppEvent::CommandsRan(Outcome {
        planned: 1,
        ran: 1,
        failures: Vec::new(),
    }));
    assert_eq!(harness.library_commands(), [], "once");
}

#[test]
fn a_reread_loads_the_artwork_again_and_its_failures_go_to_the_error_view() {
    let mut harness = AppHarness::new();
    harness.event(AppEvent::Library(LibraryEvent::Reread(RereadReport {
        read: 2,
        failed: Vec::new(),
    })));
    assert_eq!(harness.take_effects(), [Effect::RefreshArt]);
    assert_eq!(harness.toast(), None, "the commands' toast stays");

    harness.event(AppEvent::Library(LibraryEvent::Reread(RereadReport {
        read: 0,
        failed: vec![Failed {
            location: "/music/Rush/01 Tom Sawyer.flac".to_owned(),
            error: "No such file or directory".to_owned(),
        }],
    })));
    assert_eq!(
        harness.take_effects(),
        [],
        "nothing read, no artwork to load"
    );
    assert_eq!(
        harness.toast(),
        Some(("Couldn't read 1 file again (press !)".to_owned(), true))
    );
    let error = harness.app().state().toasts.errors().next().unwrap();
    assert!(
        error
            .text
            .starts_with("Couldn't read /music/Rush/01 Tom Sawyer.flac again: No such"),
        "{}",
        error.text
    );
}

#[test]
fn new_replaygain_tags_take_effect_on_the_playing_and_next_tracks() {
    let mut config = Config::default();
    config.playback.replaygain = config::ReplayGain::Track;
    let mut harness = AppHarness::with_config(&config);
    let music = harness.library().source("Music", "/music");
    let tracks = [
        library_track("Rush", "Moving Pictures", 1, "Tom Sawyer"),
        library_track("Rush", "Moving Pictures", 2, "Red Barchetta"),
        library_track("Rush", "Moving Pictures", 3, "YYZ"),
    ];
    for track in &tracks {
        harness.library().add(music, track.clone());
    }
    harness.event(AppEvent::Library(LibraryEvent::Changed));
    harness.keys("enter");
    let current = harness.app().state().queue.current().unwrap();
    harness.engine(PlayerEvent::Started {
        entry: current,
        duration: None,
    });
    let entries: Vec<EntryId> = harness
        .app()
        .state()
        .queue
        .entries()
        .iter()
        .map(|entry| entry.id)
        .collect();
    let _ = harness.take_commands();
    let gains = |harness: &AppHarness| -> Vec<(EntryId, f32)> {
        harness
            .take_commands()
            .into_iter()
            .filter_map(|command| match command {
                PlayerCommand::SetGain { entry, gain } => Some((entry, gain)),
                _ => None,
            })
            .collect()
    };

    // Nothing new: nothing sent.
    harness.event(AppEvent::Library(LibraryEvent::Changed));
    assert_eq!(gains(&harness), []);

    // A command wrote ReplayGain to every track.
    for (track, db) in tracks.iter().zip([-6.0, -8.0, -3.0]) {
        let mut tagged = track.clone();
        tagged.replay_gain.track = Some(db);
        harness.library().add(music, tagged);
    }
    harness.event(AppEvent::Library(LibraryEvent::Changed));
    let factor = |db: f32| 10_f32.powf(db / 20.0);
    assert_eq!(
        gains(&harness),
        [(entries[0], factor(-6.0)), (entries[1], factor(-8.0))],
        "the playing track and the next, not the one after"
    );
}

/// Pink Floyd's *Animals* in the library, with `track_command` set. The Library starts on Pink
/// Floyd.
fn animals_with(track_command: &str) -> AppHarness {
    let mut config = Config::default();
    config.library.track_command = track_command.to_owned();
    let mut harness = AppHarness::with_config(&config);
    let music = harness.library().source("Music", "/music");
    harness.library().add(
        music,
        library_track("Pink Floyd", "Animals", 1, "Pigs on the Wing"),
    );
    harness
        .library()
        .add(music, library_track("Pink Floyd", "Animals", 2, "Dogs"));
    harness.event(AppEvent::Library(LibraryEvent::Changed));
    harness
}

#[test]
fn ctrl_t_in_edit_track_runs_the_track_command_at_once() {
    let mut harness = animals_with("tag \"$path\"");
    harness.keys("right right down e");
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("^T run tag"), "{screen}");
    harness.take_effects();
    harness.keys("ctrl-t");
    assert_eq!(harness.take_effects(), [Effect::RunCommands]);
    let plan = harness.app_mut().take_commands().unwrap();
    assert_eq!(plan.command, "tag \"$path\"");
    let labels: Vec<&str> = plan.runs.iter().map(|run| run.label.as_str()).collect();
    assert_eq!(labels, ["/music/Pink Floyd/Animals/02 Dogs.flac"]);
}

#[test]
fn ctrl_t_in_edit_album_asks_first_and_runs_on_yes() {
    let mut harness = animals_with("tag \"$path\"");
    harness.keys("right e ctrl-t");
    let screen = harness.snapshot(100, 30);
    assert!(
        screen.contains("Run tag on 2 tracks (2 files, 1 folder)?"),
        "{screen}"
    );
    harness.take_effects();
    harness.keys("n");
    assert_eq!(harness.take_effects(), [], "nothing run");
    assert_eq!(harness.app_mut().take_commands(), None);

    harness.keys("e ctrl-t y");
    assert_eq!(harness.take_effects(), [Effect::RunCommands]);
    let plan = harness.app_mut().take_commands().unwrap();
    assert_eq!(plan.runs.len(), 2);
    let screen = harness.snapshot(100, 30);
    assert!(!screen.contains("Run command?"), "closed\n{screen}");
}

#[test]
fn without_a_command_ctrl_t_does_nothing() {
    let mut harness = animals_with("");
    harness.keys("right e");
    let screen = harness.snapshot(100, 30);
    assert!(!screen.contains("^T"), "{screen}");
    harness.take_effects();
    harness.keys("ctrl-t");
    assert_eq!(harness.take_effects(), []);
    let screen = harness.snapshot(100, 30);
    assert!(screen.contains("Edit album"), "still open\n{screen}");
}
