// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Command-line interface definition.

use std::ffi::OsString;
use std::path::PathBuf;

use clap::{ArgAction, ArgMatches, CommandFactory as _, FromArgMatches as _, Parser};

/// Simple Audio Player: a terminal music player and library manager.
#[derive(Debug, Default, Parser)]
#[command(name = "sap", version, about)]
pub struct Cli {
    // `paths` and `playlists` are as clap parses them; the `parse_ordered` functions move them
    // into `items`, in order, leaving them empty.
    /// Files, folders and playlists to play (inline by default); "-" reads paths from stdin
    #[arg(value_name = "ITEM")]
    pub paths: Vec<PathBuf>,

    /// Play the playlist listed as NAME (repeatable)
    #[arg(short, long = "playlist", value_name = "NAME")]
    pub playlists: Vec<String>,

    /// The ITEMs and `-p` names, in the order they were given.
    #[arg(skip)]
    pub items: Vec<CliItem>,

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

/// What the command line asks to play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliItem {
    /// An ITEM: a path, or a listed playlist's name if no file or folder is there.
    Path(PathBuf),
    /// A `-p` name: a listed playlist's.
    Name(String),
}

impl Cli {
    /// The command line, its ITEMs and `-p` names in the order given. Exits, as clap does,
    /// when it's wrong or asks for help.
    #[must_use]
    pub fn parse_ordered() -> Self {
        Self::ordered(&Self::command().get_matches()).unwrap_or_else(|error| error.exit())
    }

    /// The command line `args`, its ITEMs and `-p` names in the order given.
    ///
    /// # Errors
    ///
    /// The arguments are wrong, or ask for help or the version.
    pub fn try_parse_ordered_from<I, T>(args: I) -> Result<Self, clap::Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<OsString> + Clone,
    {
        Self::ordered(&Self::command().try_get_matches_from(args)?)
    }

    fn ordered(matches: &ArgMatches) -> Result<Self, clap::Error> {
        let mut cli = Self::from_arg_matches(matches)?;
        let indices = |id: &str| matches.indices_of(id).into_iter().flatten();
        let mut items: Vec<(usize, CliItem)> = indices("paths")
            .zip(cli.paths.drain(..).map(CliItem::Path))
            .chain(indices("playlists").zip(cli.playlists.drain(..).map(CliItem::Name)))
            .collect();
        items.sort_by_key(|(index, _)| *index);
        cli.items = items.into_iter().map(|(_, item)| item).collect();
        Ok(cli)
    }
}

#[cfg(test)]
mod tests {
    use super::{Cli, CliItem};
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
        let cli = Cli::try_parse_ordered_from([
            "sap", "-f", "--theme", "nord", "--no-art", "a.flac", "Music",
        ])
        .unwrap();
        assert!(cli.fullscreen && !cli.inline && cli.no_art);
        assert_eq!(cli.theme.as_deref(), Some("nord"));
        assert_eq!(
            cli.items,
            [
                CliItem::Path("a.flac".into()),
                CliItem::Path("Music".into())
            ]
        );
        assert!(Cli::parse_from(["sap", "--inline"]).inline);
        assert!(
            Cli::try_parse_from(["sap", "-f", "-i"]).is_err(),
            "full screen and inline conflict"
        );
    }

    #[test]
    fn items_and_playlist_names_keep_the_order_given() {
        let cli = Cli::try_parse_ordered_from([
            "sap",
            "intro.flac",
            "-p",
            "Rock",
            "-v",
            "Rush",
            "--playlist=Road Trip",
            "-",
            "-pJazz",
            "outro.flac",
        ])
        .unwrap();
        assert_eq!(
            cli.items,
            [
                CliItem::Path("intro.flac".into()),
                CliItem::Name("Rock".into()),
                CliItem::Path("Rush".into()),
                CliItem::Name("Road Trip".into()),
                CliItem::Path("-".into()),
                CliItem::Name("Jazz".into()),
                CliItem::Path("outro.flac".into()),
            ]
        );
        assert_eq!(cli.verbose, 1);
        assert_eq!(Cli::try_parse_ordered_from(["sap"]).unwrap().items, []);
        assert!(
            Cli::try_parse_ordered_from(["sap", "-p"]).is_err(),
            "-p needs a name"
        );
    }
}
