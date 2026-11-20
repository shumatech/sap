// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::ffi::OsString;
use std::fs::{self, File};
use std::path::Path;

use super::*;
use crate::app::command_plan::VARIABLES;

/// A run in `directory` on `files`, with `env` set and the other variables unset.
fn run(directory: &Path, files: &[&str], env: &[(&str, &str)]) -> Run {
    Run {
        directory: directory.to_owned(),
        files: files.iter().map(|file| directory.join(file)).collect(),
        env: VARIABLES
            .into_iter()
            .map(|name| {
                let value = env
                    .iter()
                    .find(|(set, _)| *set == name)
                    .map(|(_, value)| OsString::from(value));
                (name, value)
            })
            .collect(),
        label: files.first().copied().unwrap_or("folder").to_owned(),
    }
}

fn plan(command: &str, runs: Vec<Run>) -> CommandPlan {
    CommandPlan {
        command: command.to_owned(),
        files: runs.iter().map(|run| run.files.len()).sum(),
        tracks: runs.len(),
        directories: 1,
        runs,
    }
}

/// Runs `plan` with the commands' output to a file: the outcome, the lines before the runs, and
/// what the commands printed.
fn ran(plan: &CommandPlan) -> (Outcome, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("output");
    let file = File::create(&output).unwrap();
    let mut headers = Vec::new();
    let outcome = run_plan(plan, &mut headers, &|| {
        Ok([
            Stdio::null(),
            Stdio::from(file.try_clone()?),
            Stdio::from(file.try_clone()?),
        ])
    });
    let printed = fs::read_to_string(&output).unwrap();
    (outcome, String::from_utf8(headers).unwrap(), printed)
}

#[test]
fn a_run_gets_its_directory_files_and_variables_as_they_are() {
    let dir = tempfile::tempdir().unwrap();
    let album = dir.path().join("Album $(touch pwned)");
    fs::create_dir(&album).unwrap();
    let odd = "01 It's \"Odd\" $(touch pwned) `x`.flac";
    let command =
        r#"printf '[%s]\n' "$(pwd)" "$0" "$#" "$@" "$path" "$filename" "${title-unset}" "$album""#;
    let runs = vec![run(
        &album,
        &[odd, "02 Plain.flac"],
        &[
            ("path", &album.join(odd).to_string_lossy()),
            ("filename", odd),
            ("album", ""),
        ],
    )];
    let (outcome, _, printed) = ran(&plan(command, runs));
    assert_eq!(outcome.failures, []);
    let album_text = album.to_string_lossy();
    let expected = [
        album_text.to_string(),
        "sap".to_owned(),
        "2".to_owned(),
        format!("{album_text}/{odd}"),
        format!("{album_text}/02 Plain.flac"),
        format!("{album_text}/{odd}"),
        odd.to_owned(),
        "unset".to_owned(),
        String::new(),
    ]
    .map(|line| format!("[{line}]\n"))
    .concat();
    assert_eq!(printed, expected);
    assert!(
        !album.join("pwned").exists() && !dir.path().join("pwned").exists(),
        "no name ran as a command"
    );
}

#[test]
fn failures_say_how_each_run_ended_and_the_runs_go_on() {
    let dir = tempfile::tempdir().unwrap();
    let command = r#"case "$1" in *a) exit 2 ;; *c) no-such-command-for-sap ;; esac"#;
    let mut gone = run(dir.path(), &["d"], &[]);
    gone.directory = dir.path().join("gone");
    let runs = vec![
        run(dir.path(), &["a"], &[]),
        run(dir.path(), &["b"], &[]),
        run(dir.path(), &["c"], &[]),
        gone,
        run(dir.path(), &["e"], &[]),
    ];
    let (outcome, headers, printed) = ran(&plan(command, runs));
    assert_eq!(outcome.planned, 5);
    assert_eq!(outcome.ran, 5);
    let ended: Vec<(&str, &Ended)> = outcome
        .failures
        .iter()
        .map(|failure| (failure.label.as_str(), &failure.ended))
        .collect();
    assert_eq!(ended.len(), 3, "{ended:?}");
    assert_eq!(ended[0], ("a", &Ended::Exit(2)));
    assert_eq!(ended[1], ("c", &Ended::Exit(127)));
    assert_eq!(ended[2].0, "d");
    assert!(matches!(ended[2].1, Ended::NotStarted(_)), "{ended:?}");
    assert!(printed.contains("no-such-command-for-sap"), "{printed}");
    assert_eq!(Ended::Exit(127).to_string(), "exit 127: command not found");
    assert_eq!(outcome.summary(), "Ran 5 times; 3 failed.");
    assert_eq!(
        headers,
        [
            "\x1b[2m── 1/5 · a\x1b[0m\n",
            "\x1b[2m── 2/5 · b\x1b[0m\n",
            "\x1b[2m── 3/5 · c\x1b[0m\n",
            "\x1b[2m── 4/5 · d\x1b[0m\n",
            "\x1b[2m── 5/5 · e\x1b[0m\n",
        ]
        .concat()
    );
}

#[test]
fn a_run_killed_by_a_signal_stops_the_runs_after_it() {
    let dir = tempfile::tempdir().unwrap();
    let command = r#"case "$1" in *b) kill -KILL $$ ;; esac; echo "ran ${1##*/}""#;
    let runs = ["a", "b", "c"]
        .iter()
        .map(|file| run(dir.path(), &[file], &[]))
        .collect();
    let (outcome, headers, printed) = ran(&plan(command, runs));
    assert_eq!(printed, "ran a\n");
    assert_eq!(outcome.ran, 2);
    assert_eq!(
        outcome.failures,
        [Failure {
            label: "b".to_owned(),
            ended: Ended::Signal(9)
        }]
    );
    assert!(outcome.stopped());
    assert_eq!(outcome.summary(), "Stopped after 2 of 3.");
    assert!(!headers.contains("3/3"), "{headers}");
}

#[test]
fn the_summary_says_what_ran_and_what_failed() {
    let failure = |ended| Failure {
        label: "x".to_owned(),
        ended,
    };
    let outcome = |planned, ran, failures| Outcome {
        planned,
        ran,
        failures,
    };
    assert_eq!(outcome(1, 1, vec![]).summary(), "Ran once.");
    assert_eq!(outcome(12, 12, vec![]).summary(), "Ran 12 times.");
    assert_eq!(
        outcome(12, 12, vec![failure(Ended::Exit(2))]).summary(),
        "Ran 12 times; 1 failed (exit 2)."
    );
    assert_eq!(
        outcome(
            12,
            3,
            vec![failure(Ended::Exit(2)), failure(Ended::Signal(2))]
        )
        .summary(),
        "Stopped after 3 of 12; 1 failed (exit 2).",
        "the run that stopped them isn't counted again"
    );
    assert_eq!(
        outcome(3, 3, vec![failure(Ended::Signal(2))]).summary(),
        "Ran 3 times; 1 failed (stopped by SIGINT).",
        "the last run: nothing was left to stop"
    );
    assert_eq!(Ended::Signal(64).to_string(), "stopped by signal 64");
}

#[test]
fn while_commands_run_ctrl_c_stops_the_command_not_sap() {
    let dir = tempfile::tempdir().unwrap();
    let caught = Interrupts::catch();
    // The signal reaches sap too, as it shares the terminal: nothing happens.
    rustix::process::kill_process(rustix::process::getpid(), rustix::process::Signal::INT).unwrap();
    // The command isn't left ignoring it.
    let runs = vec![run(dir.path(), &["a"], &[])];
    let (outcome, _, printed) = ran(&plan("kill -INT $$; echo survived", runs));
    assert_eq!(printed, "");
    assert_eq!(outcome.failures[0].ended, Ended::Signal(2));
    drop(caught);
    assert!(
        default_action().load(Ordering::SeqCst),
        "SIGINT does what it always does again"
    );
}
