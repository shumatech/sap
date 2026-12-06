// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! sap, the Simple Audio Player: the composition root. `main` parses the command line and calls
//! [`run`]; everything else lives here so it can be tested.

pub mod app;
pub mod bootstrap;
pub mod cli;
pub mod commands;
pub mod config;
#[cfg(feature = "dist")]
pub mod dist;
// The scenario tests' harness (DESIGN.md §7.4). The performance workloads use part of it, and a
// test harness may panic.
#[cfg(any(test, feature = "perf"))]
#[cfg_attr(not(test), allow(dead_code))]
#[allow(clippy::expect_used)]
mod harness;
pub mod input;
pub mod media;
#[cfg(feature = "perf")]
pub mod perf;
pub mod play_names;
pub mod play_paths;
pub mod run;
pub mod session;
pub mod timing;

/// Runs sap with parsed arguments.
///
/// # Errors
///
/// A startup failure, to print before exiting.
pub fn run(cli: &cli::Cli) -> anyhow::Result<()> {
    timing::mark_launch();
    let startup = bootstrap::start(cli, &bootstrap::Env::current())?;
    run::run_tui(&startup, cli)
}
