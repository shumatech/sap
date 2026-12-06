// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Project automation for sap, run as `cargo xtask <command>`.

mod ci;
mod dist;
mod fixtures;
mod fuzz;
mod headers;
mod perf;
mod profile;
mod sample;
mod tools;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Context as _;

const USAGE: &str = "\
Usage: cargo xtask <COMMAND>

Commands:
  ci              Run every check the project requires before a commit
  check-headers   Check that every file starts with the copyright and license header
  coverage        Print a test coverage summary (informational)
  dist            Build the release tarball for this machine, with completions and man page,
                  into target/dist with its checksum
  fixtures        Regenerate the committed test fixtures in tests/fixtures (needs ffmpeg)
  fuzz [TARGET] [--time SECONDS]
                  Fuzz one target, or each in turn, for 300 s each by default (needs nightly
                  and cargo-fuzz); the targets: filter, m3u, tags
  perf [--against REV] [--tracks N]
                  Count the benchmarks' instructions under Callgrind, the working tree against
                  REV (default HEAD), failing on growth over 2% (needs valgrind and
                  gungraun-runner; on demand, minutes at 100,000 tracks)
  profile [WORKLOAD [OPTIONS]]
                  Profile a performance workload under perf into target/profile/WORKLOAD.svg
                  (needs perf and cargo-flamegraph); without one, list the workloads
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
        ["dist"] => dist::run(&root),
        ["fixtures"] => fixtures::run(&root),
        ["fuzz", rest @ ..] => fuzz_command(&root, rest),
        ["profile", rest @ ..] => profile::run(&root, rest),
        ["perf", rest @ ..] => perf::parse(rest).and_then(|request| perf::run(&root, &request)),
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

/// `cargo xtask fuzz [TARGET] [--time SECONDS]`.
fn fuzz_command(root: &Path, args: &[&str]) -> anyhow::Result<()> {
    let mut seconds = fuzz::DEFAULT_SECONDS;
    let mut targets = Vec::new();
    let mut args = args.iter();
    while let Some(&arg) = args.next() {
        if arg == "--time" {
            let value = args.next().context("--time needs a number of seconds")?;
            seconds = value
                .parse()
                .ok()
                .filter(|&seconds| seconds > 0)
                .with_context(|| format!("--time {value}: expected a number of seconds"))?;
        } else {
            targets.push(fuzz::target(arg)?);
        }
    }
    if targets.is_empty() {
        targets = fuzz::TARGETS.iter().collect();
    }
    fuzz::run(root, &targets, seconds)
}

/// The workspace root, which is the parent of this crate's directory.
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}
