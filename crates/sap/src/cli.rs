// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Command-line interface definition.

use std::path::PathBuf;

use clap::{ArgAction, Parser};

/// Simple Audio Player: a terminal music player and library manager.
#[derive(Debug, Default, Parser)]
#[command(name = "sap", version, about)]
pub struct Cli {
    /// Files and folders to play (inline by default)
    #[arg(value_name = "PATH")]
    pub paths: Vec<PathBuf>,

    /// Start in full screen
    #[arg(short, long, conflicts_with = "inline")]
    pub fullscreen: bool,

    /// Start inline, under the prompt
    #[arg(short, long)]
    pub inline: bool,

    /// Override the theme for this run
    #[arg(long, value_name = "NAME")]
    pub theme: Option<String>,

    /// Disable artwork
    #[arg(long)]
    pub no_art: bool,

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

    #[test]
    fn paths_and_display_options() {
        let cli = Cli::parse_from([
            "sap", "-f", "--theme", "nord", "--no-art", "a.flac", "Music",
        ]);
        assert!(cli.fullscreen && !cli.inline && cli.no_art);
        assert_eq!(cli.theme.as_deref(), Some("nord"));
        assert_eq!(cli.paths, ["a.flac", "Music"].map(std::path::PathBuf::from));
        assert!(Cli::parse_from(["sap", "--inline"]).inline);
        assert!(
            Cli::try_parse_from(["sap", "-f", "-i"]).is_err(),
            "full screen and inline conflict"
        );
    }
}
