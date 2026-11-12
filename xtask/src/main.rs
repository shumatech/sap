// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Project automation for sap, run as `cargo xtask <command>`.

mod ci;
mod fixtures;
mod headers;
mod sample;
mod tools;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "\
Usage: cargo xtask <COMMAND>

Commands:
  ci              Run every check the project requires before a commit
  check-headers   Check that every file starts with the copyright and license header
  coverage        Print a test coverage summary (informational)
  fixtures        Regenerate the committed test fixtures in tests/fixtures (needs ffmpeg)
  sample-library  Build the local sample library in testdata/ from ~/Music (read-only)
  test --sample   Run the tests that need the sample library
  test --bus      Run the tests that need a session bus, on a private one (dbus-run-session)
  help            Print this message";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = workspace_root();
    let result = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["ci"] => ci::run(&root),
        ["check-headers"] => headers::run(&root),
        ["coverage"] => ci::coverage(&root),
        ["fixtures"] => fixtures::run(&root),
        ["sample-library"] => sample::run(&root),
        ["test", "--sample"] => ci::sample_tests(&root),
        ["test", "--bus"] => ci::bus_tests(&root),
        [] | ["help" | "-h" | "--help"] => {
            println!("{USAGE}");
            Ok(())
        }
        _ => {
            eprintln!("error: unknown arguments: {}\n\n{USAGE}", args.join(" "));
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

/// The workspace root, which is the parent of this crate's directory.
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}
