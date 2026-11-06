// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! sap, the Simple Audio Player: a terminal music player and library manager.

mod cli;

use clap::Parser as _;

fn main() {
    let _cli = cli::Cli::parse();
}
