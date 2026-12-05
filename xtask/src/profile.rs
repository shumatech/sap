// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! `cargo xtask profile`: a performance workload (DESIGN.md §7.7) in a release build under
//! `perf`, as a flamegraph in `target/profile/`, with the workload's own report of where its
//! time went.

use std::path::Path;
use std::process::Command;

use anyhow::{Context as _, Result, bail};

/// Where the flamegraphs and the scan's files go.
const PROFILE_DIR: &str = "target/profile";

/// The workload runner's arguments for building it.
const EXAMPLE: [&str; 6] = ["-p", "sap", "--example", "workload", "--features", "perf"];

/// Lists the workloads (no arguments), or profiles one: `args` is the workload's name and the
/// runner's options, passed on as they are.
pub(crate) fn run(root: &Path, args: &[&str]) -> Result<()> {
    let Some((&workload, options)) = args.split_first() else {
        return list(root);
    };
    if workload.starts_with('-') {
        bail!("expected a workload before {workload}; `cargo xtask profile` lists them");
    }
    let tools: [(&str, &[&str], &str); 2] = [
        ("perf", &["--version"], "perf"),
        ("cargo", &["flamegraph", "--version"], "cargo-flamegraph"),
    ];
    for (program, args, package) in tools {
        let found = Command::new(program)
            .args(args)
            .output()
            .is_ok_and(|output| output.status.success());
        if !found {
            bail!("profiling needs `{package}` (Arch: the `{package}` package)");
        }
    }
    let dir = root.join(PROFILE_DIR);
    std::fs::create_dir_all(&dir).with_context(|| format!("can't create {}", dir.display()))?;
    let svg = dir.join(format!("{}.svg", file_stem(workload, options)));
    crate::ci::banner(&format!("profile {}", args.join(" ")));
    let status = release(Command::new("cargo"))
        .arg("flamegraph")
        // Frame pointers, not DWARF: perf loses DWARF stacks in SQLite's C code, and records
        // hundreds of times the data.
        .args(["--cmd", "record -F 1999 --call-graph fp -g"])
        .env("RUSTFLAGS", "-C force-frame-pointers=yes")
        .env("CFLAGS", "-fno-omit-frame-pointer")
        // Its own build, so these flags don't make the usual release build start over.
        .env("CARGO_TARGET_DIR", dir.join("build"))
        .args(EXAMPLE)
        .arg("--output")
        .arg(&svg)
        // The generated library and its covers are set-up, not the workload.
        .args([
            "--post-process",
            "grep -v -e LibraryFixture.::synthetic -e SyntheticArt.::new",
        ])
        .arg("--")
        .arg(workload)
        .args(options)
        .arg("--scratch")
        .arg(&dir)
        // `perf.data` goes in the working directory.
        .current_dir(&dir)
        .status()
        .context("couldn't run `cargo flamegraph`")?;
    if !status.success() {
        bail!(
            "profiling failed ({status}); if perf can't record, see \
             /proc/sys/kernel/perf_event_paranoid (2 or less lets it record your own processes)"
        );
    }
    println!("\nThe flamegraph: {}", svg.display());
    Ok(())
}

/// Prints the workloads.
fn list(root: &Path) -> Result<()> {
    let status = release(Command::new("cargo"))
        .args(["run", "--quiet", "--release"])
        .args(EXAMPLE)
        .current_dir(root)
        .status()
        .context("couldn't run the workload runner")?;
    if !status.success() {
        bail!("listing the workloads failed ({status})");
    }
    println!("\nProfile one with `cargo xtask profile <workload> [options]`; the options:");
    println!("  --tracks N  --seed N  --art off|blocks|kitty  --size COLSxROWS  --repeat N");
    Ok(())
}

/// A release build as sap ships, but with its symbols, so the profile can name functions.
fn release(mut command: Command) -> Command {
    command
        .env("CARGO_PROFILE_RELEASE_STRIP", "none")
        .env("CARGO_PROFILE_RELEASE_DEBUG", "line-tables-only");
    command
}

/// The flamegraph's name: the workload and its options, `browse--tracks-10000`.
fn file_stem(workload: &str, options: &[&str]) -> String {
    std::iter::once(workload)
        .chain(options.iter().copied())
        .collect::<Vec<_>>()
        .join("-")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flamegraphs_are_named_for_the_workload_and_its_options() {
        assert_eq!(file_stem("browse", &[]), "browse");
        assert_eq!(
            file_stem("browse", &["--tracks", "10000", "--size", "80x24"]),
            "browse---tracks-10000---size-80x24"
        );
        assert_eq!(
            file_stem("scan", &["--scratch", "/tmp/a b"]),
            "scan---scratch-_tmp_a_b"
        );
    }
}
