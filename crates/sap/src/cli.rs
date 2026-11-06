// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Command-line interface definition.

use clap::Parser;

/// Simple Audio Player: a terminal music player and library manager.
#[derive(Debug, Parser)]
#[command(name = "sap", version, about)]
pub(crate) struct Cli {}

#[cfg(test)]
mod tests {
    use super::Cli;
    use clap::CommandFactory as _;

    #[test]
    fn cli_definition_is_consistent() {
        Cli::command().debug_assert();
    }
}
