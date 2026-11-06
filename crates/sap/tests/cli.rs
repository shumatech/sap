// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! End-to-end tests of the `sap` command line.

use assert_cmd::Command;

fn sap() -> Command {
    Command::new(assert_cmd::cargo::cargo_bin!("sap"))
}

#[test]
fn version_flag_prints_name_and_version() {
    let output = sap().arg("--version").output().unwrap();

    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("sap {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn help_flag_describes_the_program() {
    let output = sap().arg("--help").output().unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("Simple Audio Player"),
        "unexpected help text:\n{stdout}"
    );
    assert!(
        stdout.contains("Usage: sap"),
        "unexpected help text:\n{stdout}"
    );
}

#[test]
fn unknown_flag_fails_with_usage_error() {
    let output = sap().arg("--no-such-flag").output().unwrap();

    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("--no-such-flag")
    );
}
