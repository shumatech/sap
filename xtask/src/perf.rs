// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! `cargo xtask perf`: the instruction-count benchmarks (DESIGN.md §7.7), the working tree
//! against a git revision, under Callgrind with Gungraun. On demand only: never in the gate.
//!
//! The revision is checked out in a worktree under `target/perf/`. Each side saves its own
//! generated library (with its own generator and schema), then runs the benchmarks: the
//! revision saves a baseline, and the working tree compares with it, failing when a benchmark's
//! instructions grow by more than [`LIMIT`]. Both share one target directory, so the
//! dependencies are built once.

use std::path::Path;
use std::process::Command;

use anyhow::{Context as _, Result, bail};

/// Where everything goes, under the workspace root.
const PERF_DIR: &str = "target/perf";

/// The growth in instructions that counts as a regression.
const LIMIT: &str = "ir=2%";

/// The baseline's name in Gungraun's home.
const BASELINE: &str = "against";

/// The library size unless told otherwise (DESIGN.md §7.7).
const DEFAULT_TRACKS: usize = 100_000;

/// What `cargo xtask perf` was asked for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Request {
    against: String,
    tracks: usize,
}

/// `[--against REV] [--tracks N]`.
pub(crate) fn parse(args: &[&str]) -> Result<Request> {
    let mut request = Request {
        against: "HEAD".to_owned(),
        tracks: DEFAULT_TRACKS,
    };
    let mut args = args.iter();
    while let Some(&arg) = args.next() {
        let mut value = || {
            args.next()
                .copied()
                .with_context(|| format!("{arg} needs a value"))
        };
        match arg {
            "--against" => value()?.clone_into(&mut request.against),
            "--tracks" => {
                let text = value()?;
                request.tracks = text
                    .parse()
                    .ok()
                    .filter(|&tracks| tracks > 0)
                    .with_context(|| format!("--tracks {text}: expected a number of tracks"))?;
            }
            other => bail!("unknown argument {other} (expected --against REV or --tracks N)"),
        }
    }
    Ok(request)
}

/// Runs the benchmarks on `request.against`, then on the working tree against it.
pub(crate) fn run(root: &Path, request: &Request) -> Result<()> {
    check_tools()?;
    let dir = root.join(PERF_DIR);
    std::fs::create_dir_all(&dir).with_context(|| format!("can't create {}", dir.display()))?;
    let worktree = dir.join("worktree");
    remove_worktree(root, &worktree);
    crate::ci::banner(&format!(
        "check out {} in {}",
        request.against,
        worktree.display()
    ));
    let added = Command::new("git")
        .args(["worktree", "add", "--detach"])
        .arg(&worktree)
        .arg(&request.against)
        .current_dir(root)
        .status()
        .context("couldn't run git")?;
    if !added.success() {
        bail!("couldn't check out {} ({added})", request.against);
    }
    let result = side(
        &dir,
        &Side {
            name: &request.against,
            label: "against",
            tree: &worktree,
            args: vec![format!("--save-baseline={BASELINE}")],
        },
        request.tracks,
    )
    .and_then(|()| {
        side(
            &dir,
            &Side {
                name: "the working tree",
                label: "current",
                tree: root,
                args: vec![
                    format!("--baseline={BASELINE}"),
                    format!("--callgrind-limits={LIMIT}"),
                ],
            },
            request.tracks,
        )
    });
    remove_worktree(root, &worktree);
    result
}

/// Valgrind, and Gungraun's runner of the library's version.
fn check_tools() -> Result<()> {
    let found = |program: &str| {
        Command::new(program)
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success())
    };
    if !found("valgrind") {
        bail!("the benchmarks need valgrind (Arch: the `valgrind` package)");
    }
    if !found("gungraun-runner") {
        bail!(
            "the benchmarks need Gungraun's runner: `cargo install gungraun-runner --version \
             0.20.1` (the version of the gungraun crate)"
        );
    }
    Ok(())
}

/// One side of the comparison.
struct Side<'a> {
    /// What it is, for the banners.
    name: &'a str,
    /// Its library's file name.
    label: &'a str,
    /// Its source tree.
    tree: &'a Path,
    /// Gungraun's arguments: save the baseline, or compare with it.
    args: Vec<String>,
}

/// Saves the side's library and runs its benchmarks.
fn side(dir: &Path, side: &Side<'_>, tracks: usize) -> Result<()> {
    let Side {
        name,
        label,
        tree,
        args,
    } = side;
    let library = dir.join(format!("library-{label}.db"));
    crate::ci::banner(&format!("{name}: the library of {tracks} tracks"));
    let status = cargo(dir, tree)
        .args([
            "run",
            "--quiet",
            "--release",
            "-p",
            "sap",
            "--features",
            "perf",
        ])
        .args(["--example", "workload", "--", "--save-library"])
        .arg(&library)
        .args(["--tracks", &tracks.to_string()])
        .status()
        .context("couldn't run the workload runner")?;
    if !status.success() {
        bail!("{name}: couldn't save the library ({status}); has it the benchmarks?");
    }
    crate::ci::banner(&format!("{name}: the benchmarks"));
    let status = cargo(dir, tree)
        .args([
            "bench",
            "-p",
            "sap",
            "--features",
            "perf",
            "--bench",
            "instructions",
            "--",
        ])
        .args(args)
        .env("SAP_PERF_LIBRARY", &library)
        .status()
        .context("couldn't run the benchmarks")?;
    if !status.success() {
        bail!(
            "{name}: the benchmarks failed, or a benchmark's instructions grew by more than 2% \
             ({status})"
        );
    }
    Ok(())
}

/// Cargo in `tree`, building into the shared target directory with the symbols Callgrind needs
/// to tell the benchmarks apart, and Gungraun keeping its results under `dir`.
fn cargo(dir: &Path, tree: &Path) -> Command {
    let mut command = Command::new("cargo");
    command
        .current_dir(tree)
        .env("CARGO_TARGET_DIR", dir.join("build"))
        .env("GUNGRAUN_HOME", dir.join("gungraun"))
        .env("CARGO_PROFILE_BENCH_STRIP", "none")
        .env("CARGO_PROFILE_BENCH_DEBUG", "line-tables-only");
    command
}

/// Removes the worktree, if there's one, and git's record of it.
fn remove_worktree(root: &Path, worktree: &Path) {
    let _ = Command::new("git")
        .args(["worktree", "remove", "--force"])
        .arg(worktree)
        .current_dir(root)
        .output();
    let _ = Command::new("git")
        .args(["worktree", "prune"])
        .current_dir(root)
        .output();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_head_and_100k_tracks() {
        assert_eq!(
            parse(&[]).unwrap(),
            Request {
                against: "HEAD".to_owned(),
                tracks: 100_000
            }
        );
    }

    #[test]
    fn a_revision_and_a_size() {
        assert_eq!(
            parse(&["--tracks", "10000", "--against", "main~3"]).unwrap(),
            Request {
                against: "main~3".to_owned(),
                tracks: 10_000
            }
        );
    }

    #[test]
    fn bad_arguments_are_refused() {
        assert!(parse(&["--tracks", "0"]).is_err());
        assert!(parse(&["--tracks"]).is_err());
        assert!(parse(&["--fast"]).is_err());
    }
}
