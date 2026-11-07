// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Command-line interface definition.

use std::path::PathBuf;

use clap::{ArgAction, Parser};

/// Simple Audio Player: a terminal music player and library manager.
#[derive(Debug, Default, Parser)]
#[command(name = "sap", version, about)]
pub struct Cli {
    /// Use an alternate config file
    #[arg(short, long, value_name = "FILE")]
    pub config: Option<PathBuf>,

    /// Increase log verbosity (to the log file)
    #[arg(short, long, action = ArgAction::Count)]
    pub verbose: u8,
}

#[cfg(test)]
mod tests {
    use super::Cli;
    use clap::{CommandFactory as _, Parser as _};

    #[test]
    fn cli_definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn options() {
        let cli = Cli::parse_from(["sap", "-vv", "--config", "/tmp/x.toml"]);
        assert_eq!(cli.verbose, 2);
        assert_eq!(
            cli.config.as_deref(),
            Some(std::path::Path::new("/tmp/x.toml"))
        );
        assert_eq!(Cli::parse_from(["sap"]).verbose, 0);
    }
}
