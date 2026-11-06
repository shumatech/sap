// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The pre-commit gate (`cargo xtask ci`) and the coverage report.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};

use crate::headers;

/// An external command run as one step of the gate.
struct Step {
    name: &'static str,
    program: &'static str,
    args: &'static [&'static str],
}

const STEPS_BEFORE_HEADERS: &[Step] = &[
    Step {
        name: "format",
        program: "cargo",
        args: &["fmt", "--all", "--check"],
    },
    Step {
        name: "clippy",
        program: "cargo",
        args: &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--all-features",
            "--",
            "-D",
            "warnings",
        ],
    },
    Step {
        name: "tests",
        program: "cargo",
        args: &["nextest", "run", "--workspace", "--all-features"],
    },
    Step {
        name: "doc tests",
        program: "cargo",
        args: &["test", "--workspace", "--all-features", "--doc"],
    },
];

const STEPS_AFTER_HEADERS: &[Step] = &[
    Step {
        name: "spelling",
        program: "typos",
        args: &[],
    },
    Step {
        name: "dependencies",
        program: "cargo",
        args: &["deny", "--all-features", "check"],
    },
];

/// Runs every check in order and stops at the first failure.
pub(crate) fn run(root: &Path) -> Result<()> {
    for step in STEPS_BEFORE_HEADERS {
        run_step(root, step)?;
    }
    banner("headers");
    headers::run(root)?;
    for step in STEPS_AFTER_HEADERS {
        run_step(root, step)?;
    }
    println!("\nAll checks passed.");
    Ok(())
}

/// Prints a coverage summary. Informational only, so it isn't part of the gate.
///
/// Without rustup there's no `llvm-tools-preview` component, so the system's `llvm-cov` and
/// `llvm-profdata` are used when they're on `PATH` (they must match rustc's LLVM version).
pub(crate) fn coverage(root: &Path) -> Result<()> {
    let step = Step {
        name: "coverage",
        program: "cargo",
        args: &[
            "llvm-cov",
            "nextest",
            "--workspace",
            "--all-features",
            "--summary-only",
        ],
    };
    let mut command = Command::new(step.program);
    for (variable, tool) in [("LLVM_COV", "llvm-cov"), ("LLVM_PROFDATA", "llvm-profdata")] {
        if std::env::var_os(variable).is_none()
            && let Some(path) = find_in_path(tool)
        {
            command.env(variable, path);
        }
    }
    run_command(root, &step, command)
}

fn run_step(root: &Path, step: &Step) -> Result<()> {
    run_command(root, step, Command::new(step.program))
}

fn run_command(root: &Path, step: &Step, mut command: Command) -> Result<()> {
    banner(step.name);
    let status = command
        .args(step.args)
        .current_dir(root)
        .status()
        .with_context(|| format!("couldn't run `{}` (is it installed?)", step.program))?;
    if !status.success() {
        bail!("step `{}` failed ({status})", step.name);
    }
    Ok(())
}

/// Finds an executable on `PATH`.
fn find_in_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

fn banner(name: &str) {
    println!("\n==> {name}");
}
