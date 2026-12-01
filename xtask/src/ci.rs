// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The pre-commit gate (`cargo xtask ci`), the sample and bus tests, and the coverage report.

use std::path::Path;
use std::process::Command;

use anyhow::{Context as _, Result, bail};

use crate::{fuzz, headers};

/// An external command run as one step of the gate.
struct Step {
    name: &'static str,
    program: &'static str,
    args: &'static [&'static str],
}

const FORMAT: Step = Step {
    name: "format",
    program: "cargo",
    args: &["fmt", "--all", "--check"],
};

const CLIPPY: Step = Step {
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
};

const TESTS: Step = Step {
    name: "tests",
    program: "cargo",
    args: &["nextest", "run", "--workspace", "--all-features"],
};

const DOC_TESTS: Step = Step {
    name: "doc tests",
    program: "cargo",
    args: &["test", "--workspace", "--all-features", "--doc"],
};

const SPELLING: Step = Step {
    name: "spelling",
    program: "typos",
    args: &[],
};

const DEPENDENCIES: Step = Step {
    name: "dependencies",
    program: "cargo",
    args: &["deny", "--all-features", "check"],
};

const COVERAGE: Step = Step {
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

/// The tests that need a session bus of their own (MPRIS): ignored, and named `bus_…`.
const BUS_FILTER: &str = "test(/::bus_/)";

/// nextest's flags for also running the `#[ignore]`d tests that need the sample library: not the
/// bus tests, which would use the desktop's bus.
const WITH_SAMPLE_TESTS: &[&str] = &["--run-ignored", "all", "-E", "not test(/::bus_/)"];

/// The bus tests, on a private bus that `dbus-run-session` starts and stops.
const BUS_TESTS: Step = Step {
    name: "bus tests",
    program: "dbus-run-session",
    args: &[
        "--",
        "cargo",
        "nextest",
        "run",
        "--workspace",
        "--all-features",
        "--run-ignored",
        "only",
        "-E",
        BUS_FILTER,
    ],
};

/// Runs every check in order and stops at the first failure.
///
/// When the sample library exists, the tests step also runs the ignored tests that need it, when
/// `dbus-run-session` is installed, the bus tests run on a bus of their own, and when the nightly
/// toolchain and cargo-fuzz are installed, each fuzz target runs briefly.
pub(crate) fn run(root: &Path) -> Result<()> {
    run_step(root, &FORMAT, &[])?;
    run_step(root, &CLIPPY, &[])?;
    if sample_library_exists() {
        println!("\n(The sample library exists, so the sample tests run too.)");
        run_step(root, &TESTS, WITH_SAMPLE_TESTS)?;
    } else {
        run_step(root, &TESTS, &[])?;
    }
    if has_dbus_run_session() {
        run_step(root, &BUS_TESTS, &[])?;
    } else {
        println!("\n(No dbus-run-session, so the bus tests don't run.)");
    }
    if fuzz::available() {
        let targets: Vec<_> = fuzz::TARGETS.iter().collect();
        fuzz::run(root, &targets, fuzz::GATE_SECONDS)?;
    } else {
        println!("\n(No nightly toolchain or cargo-fuzz, so the fuzz targets don't run.)");
    }
    run_step(root, &DOC_TESTS, &[])?;
    banner("headers");
    headers::run(root)?;
    run_step(root, &SPELLING, &[])?;
    run_step(root, &DEPENDENCIES, &[])?;
    println!("\nAll checks passed.");
    Ok(())
}

/// Runs only the ignored tests, which need the sample library (`cargo xtask test --sample`).
pub(crate) fn sample_tests(root: &Path) -> Result<()> {
    if !sample_library_exists() {
        bail!(
            "no sample library in {}; build it with `cargo xtask sample-library`",
            sap_fixtures::testdata_dir().display()
        );
    }
    run_step(
        root,
        &TESTS,
        &["--run-ignored", "only", "-E", "not test(/::bus_/)"],
    )
}

/// Runs the tests that need a session bus, on a private one (`cargo xtask test --bus`).
pub(crate) fn bus_tests(root: &Path) -> Result<()> {
    if !has_dbus_run_session() {
        bail!("the bus tests need dbus-run-session (Arch: the `dbus` package)");
    }
    run_step(root, &BUS_TESTS, &[])
}

fn has_dbus_run_session() -> bool {
    Command::new("dbus-run-session")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success())
}

/// Prints a coverage summary. Informational only, so it isn't part of the gate.
///
/// `cargo-llvm-cov` uses the toolchain's `llvm-tools` component (see `rust-toolchain.toml`).
pub(crate) fn coverage(root: &Path) -> Result<()> {
    run_step(root, &COVERAGE, &[])
}

fn sample_library_exists() -> bool {
    sap_fixtures::testdata_dir()
        .join(sap_fixtures::SAMPLE_FILE)
        .is_file()
}

/// Runs a step's command with `extra` arguments after its own.
fn run_step(root: &Path, step: &Step, extra: &[&str]) -> Result<()> {
    banner(step.name);
    let status = Command::new(step.program)
        .args(step.args)
        .args(extra)
        .current_dir(root)
        .status()
        .with_context(|| format!("couldn't run `{}` (is it installed?)", step.program))?;
    if !status.success() {
        bail!("step `{}` failed ({status})", step.name);
    }
    Ok(())
}

pub(crate) fn banner(name: &str) {
    println!("\n==> {name}");
}
