// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Startup against a temporary home: where the config and log go, and how config problems are
//! reported. Without a terminal, each run stops where the UI would start.

use std::fs;
use std::path::Path;
use std::process::Output;

use assert_cmd::Command;

/// `sap` with `home` as `HOME` and none of the variables that would move its files elsewhere.
fn sap(home: &Path) -> Command {
    let mut command = Command::new(assert_cmd::cargo::cargo_bin!("sap"));
    command.env("HOME", home);
    for var in [
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "XDG_STATE_HOME",
        "XDG_CACHE_HOME",
        "SAP_CONFIG_DIR",
        "SAP_LOG",
    ] {
        command.env_remove(var);
    }
    command
}

fn run(command: &mut Command) -> Output {
    command
        .output()
        .unwrap_or_else(|error| panic!("can't run sap: {error}"))
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Startup got as far as the terminal UI, which a test has no terminal for: sap stops there
/// with one line, before opening the library or the audio device.
fn assert_started(output: &Output) {
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "");
    assert_eq!(
        text(&output.stderr),
        "sap: sap needs a terminal: run it in one, not with its input or output redirected\n"
    );
}

#[test]
fn first_run_writes_the_config_and_logs_under_home() {
    let home = tempfile::tempdir().unwrap();
    assert_started(&run(&mut sap(home.path())));

    let config = home.path().join(".config/sap/config.toml");
    assert!(
        fs::read_to_string(&config)
            .unwrap()
            .starts_with("# sap configuration")
    );
    let log_file = home.path().join(".local/state/sap/sap.log");
    let log = fs::read_to_string(&log_file).unwrap();
    assert!(log.contains("sap started"), "{log}");
    assert!(log.contains("wrote the default config"), "{log}");

    // The second run reads the file it wrote, and appends to the log.
    assert_started(&run(&mut sap(home.path())));
    let log = fs::read_to_string(&log_file).unwrap();
    assert_eq!(log.matches("sap started").count(), 2, "{log}");
    assert_eq!(log.matches("wrote the default config").count(), 1, "{log}");
}

#[test]
fn xdg_variables_move_the_files() {
    let home = tempfile::tempdir().unwrap();
    let config_home = home.path().join("cfg");
    let state_home = home.path().join("st");
    assert_started(&run(sap(home.path())
        .env("XDG_CONFIG_HOME", &config_home)
        .env("XDG_STATE_HOME", &state_home)));

    assert!(config_home.join("sap/config.toml").is_file());
    assert!(state_home.join("sap/sap.log").is_file());
    assert!(!home.path().join(".config").exists());
    assert!(!home.path().join(".local").exists());
}

#[test]
fn sap_config_dir_moves_the_config() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("dotfiles/sap");
    assert_started(&run(sap(home.path()).env("SAP_CONFIG_DIR", &dir)));
    assert!(dir.join("config.toml").is_file());
    assert!(!home.path().join(".config").exists());
}

#[test]
fn an_alternate_config_file_must_exist() {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("try.toml");
    let output = run(sap(home.path()).arg("--config").arg(&file));
    assert_eq!(output.status.code(), Some(1));
    let stderr = text(&output.stderr);
    assert!(stderr.contains("not found"), "{stderr}");
    assert!(!file.exists());

    fs::write(&file, "[ui]\ntheme = \"dusk\"\n").unwrap();
    assert_started(&run(sap(home.path()).arg("-c").arg(&file)));
    assert!(!home.path().join(".config/sap/config.toml").exists());
}

#[test]
fn unknown_keys_are_logged_and_ignored() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join(".config/sap");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("config.toml"), "[ui]\ncolour = \"red\"\n").unwrap();
    assert_started(&run(&mut sap(home.path())));

    let log = fs::read_to_string(home.path().join(".local/state/sap/sap.log")).unwrap();
    assert!(log.contains("WARN"), "{log}");
    assert!(
        log.contains(r#"unknown config key "ui.colour" ignored"#),
        "{log}"
    );
}

#[test]
fn a_bad_value_stops_startup_with_the_file_and_line() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join(".config/sap");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("config.toml"), "[ui]\n\nstart = \"sideways\"\n").unwrap();
    let output = run(&mut sap(home.path()));
    assert_eq!(output.status.code(), Some(1));
    let stderr = text(&output.stderr);
    assert!(stderr.starts_with("sap: in "), "{stderr}");
    assert!(stderr.contains("config.toml"), "{stderr}");
    assert!(stderr.contains("line 3"), "{stderr}");
}

#[test]
fn verbosity_and_sap_log() {
    let home = tempfile::tempdir().unwrap();
    let log_file = home.path().join(".local/state/sap/sap.log");

    assert_started(&run(&mut sap(home.path())));
    assert!(!fs::read_to_string(&log_file).unwrap().contains("DEBUG"));

    assert_started(&run(sap(home.path()).arg("-v")));
    assert!(fs::read_to_string(&log_file).unwrap().contains("DEBUG"));

    fs::remove_file(&log_file).unwrap();
    assert_started(&run(sap(home.path()).env("SAP_LOG", "sap=loud")));
    let log = fs::read_to_string(&log_file).unwrap();
    assert!(log.contains(r#"SAP_LOG="sap=loud" ignored"#), "{log}");
}

#[test]
fn a_dash_plays_the_paths_piped_in() {
    let home = tempfile::tempdir().unwrap();
    let song = sap_fixtures::path("audio/same-song.flac");
    // Read and found: it gets as far as the terminal.
    let output = run(sap(home.path())
        .arg("-")
        .write_stdin(format!("{}\n", song.display())));
    assert_started(&output);
    // What's wrong with them is said first, terminal or not.
    let output = run(sap(home.path())
        .arg("-")
        .write_stdin("/nowhere/a.flac\n\n/nowhere/b.flac\n"));
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        text(&output.stderr),
        "sap: /nowhere/a.flac: no such file or folder\n\
         sap: /nowhere/b.flac: no such file or folder\n\
         sap: nothing to play\n"
    );
    let output = run(sap(home.path()).arg("-").write_stdin(""));
    assert_eq!(
        text(&output.stderr),
        "sap: nothing to play: no paths on stdin\n"
    );
}
