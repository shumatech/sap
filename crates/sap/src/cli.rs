// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Command-line interface definition.

use std::ffi::OsString;
use std::path::PathBuf;

use clap::error::ErrorKind;
use clap::{ArgAction, ArgMatches, CommandFactory as _, FromArgMatches as _, Parser};
use sap_core::queue::SortKey;
use sap_ui::intent::QueueSort;

/// The keys `--sort` takes, as its errors list them.
const SORT_KEYS: &str = "artist, album, title, track, year or genre (KEY:desc for high to low), \
                         or shuffle";

/// Simple Audio Player: a terminal music player and library manager.
#[derive(Debug, Default, Parser)]
#[command(name = "sap", version = env!("SAP_VERSION"), author, about)]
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

    /// Sort the queue once it's loaded: artist, album, title, track, year or genre (KEY:desc
    /// for high to low), or shuffle
    #[arg(short, long, value_name = "KEY", value_parser = parse_sort)]
    pub sort: Option<QueueSort>,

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
        if cli.sort.is_some() && cli.items.is_empty() {
            return Err(Self::command().error(
                ErrorKind::MissingRequiredArgument,
                "--sort needs files, folders or playlists to play",
            ));
        }
        Ok(cli)
    }
}

/// `--sort`'s KEY: a sort menu's key, any case, with `:desc` for high to low; or `shuffle`.
fn parse_sort(text: &str) -> Result<QueueSort, String> {
    let lower = text.to_ascii_lowercase();
    let (name, descending) = match lower.split_once(':') {
        Some((name, "desc")) => (name, true),
        Some(_) => return Err(format!("use KEY or KEY:desc, KEY being {SORT_KEYS}")),
        None => (lower.as_str(), false),
    };
    let key = match name {
        "artist" => SortKey::Artist,
        "album" => SortKey::Album,
        "title" => SortKey::Title,
        "track" => SortKey::TrackNumber,
        "year" => SortKey::Year,
        "genre" => SortKey::Genre,
        "shuffle" if descending => return Err("a shuffle has no direction".to_owned()),
        "shuffle" => return Ok(QueueSort::Shuffle),
        _ => return Err(format!("the keys are {SORT_KEYS}")),
    };
    Ok(QueueSort::By { key, descending })
}

#[cfg(test)]
mod tests {
    use super::{Cli, CliItem, QueueSort, SortKey, parse_sort};
    use clap::error::ErrorKind;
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

    #[test]
    fn sort_takes_the_menus_keys_with_desc_or_shuffle() {
        let by = |key, descending| Ok(QueueSort::By { key, descending });
        assert_eq!(parse_sort("artist"), by(SortKey::Artist, false));
        assert_eq!(parse_sort("album"), by(SortKey::Album, false));
        assert_eq!(parse_sort("title"), by(SortKey::Title, false));
        assert_eq!(parse_sort("track"), by(SortKey::TrackNumber, false));
        assert_eq!(parse_sort("Year:DESC"), by(SortKey::Year, true), "any case");
        assert_eq!(parse_sort("genre:desc"), by(SortKey::Genre, true));
        assert_eq!(parse_sort("SHUFFLE"), Ok(QueueSort::Shuffle));
        assert_eq!(
            parse_sort("shuffle:desc"),
            Err("a shuffle has no direction".to_owned())
        );
        assert!(
            parse_sort("yeer")
                .unwrap_err()
                .contains("artist, album, title")
        );
        assert!(
            parse_sort("year:up")
                .unwrap_err()
                .starts_with("use KEY or KEY:desc")
        );

        let cli = Cli::try_parse_ordered_from(["sap", "-s", "year:desc", "a.flac"]).unwrap();
        assert_eq!(cli.sort, by(SortKey::Year, true).ok());
        let cli = Cli::try_parse_ordered_from(["sap", "--sort=shuffle", "-p", "Rock"]).unwrap();
        assert_eq!(cli.sort, Some(QueueSort::Shuffle));
        let error = Cli::try_parse_ordered_from(["sap", "--sort", "yeer", "a.flac"]).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::ValueValidation);
        assert!(error.to_string().contains("the keys are artist"), "{error}");
    }

    #[test]
    fn sort_needs_something_to_play() {
        let error = Cli::try_parse_ordered_from(["sap", "--sort", "shuffle"]).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::MissingRequiredArgument);
        assert!(
            error
                .to_string()
                .contains("--sort needs files, folders or playlists to play"),
            "{error}"
        );
    }
}
