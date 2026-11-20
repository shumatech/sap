// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! sap, the Simple Audio Player: the composition root. `main` parses the command line and calls
//! [`run`]; everything else lives here so it can be tested.

pub mod app;
pub mod bootstrap;
pub mod cli;
pub mod commands;
pub mod config;
#[cfg(test)]
mod harness;
pub mod input;
pub mod media;
pub mod play_names;
pub mod play_paths;
pub mod run;
pub mod session;

/// Runs sap with parsed arguments.
///
/// # Errors
///
/// A startup failure, to print before exiting.
pub fn run(cli: &cli::Cli) -> anyhow::Result<()> {
    let startup = bootstrap::start(cli, &bootstrap::Env::current())?;
    run::run_tui(&startup, cli)
}
