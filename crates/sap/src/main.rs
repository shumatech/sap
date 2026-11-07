// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! sap, the Simple Audio Player: a terminal music player and library manager.

use std::process::ExitCode;

use clap::Parser as _;

fn main() -> ExitCode {
    let cli = sap::cli::Cli::parse();
    match sap::run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("sap: {error:#}");
            ExitCode::FAILURE
        }
    }
}
