// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! A throwaway proof of concept for terminal artwork (IMPLEMENTATION.md step 3).
//!
//! It answers the questions in step 3 and is deleted in step 5. It shows a fake player and a
//! scrolling album list with cover art, in full screen and inline, with every protocol, and it
//! measures probing, encoding and embedded-art extraction.

// Pixel and cell arithmetic converts between small integer and float types all over the place.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

mod app;
mod bench;
mod blocks;
mod cache;
mod caps;
mod library;
mod ui;

use std::path::PathBuf;

use anyhow::Result;
use clap::Parser;

use crate::caps::{ArtMode, ProbeKind};

/// Command-line options.
#[derive(Debug, Parser)]
#[command(about = "Artwork proof of concept for sap")]
struct Args {
    /// Start in inline mode instead of full screen.
    #[arg(long)]
    inline: bool,
    /// Artwork protocol, instead of the detected one.
    #[arg(long, value_enum, default_value_t = ArtMode::Auto)]
    art: ArtMode,
    /// How many albums to load from `testdata/covers`.
    #[arg(long, default_value_t = 30)]
    albums: usize,
    /// Print what terminal probing finds, then exit.
    #[arg(long)]
    probe: bool,
    /// Which terminal probe to use.
    #[arg(long, value_enum, default_value_t = ProbeKind::Owned)]
    probe_with: ProbeKind,
    /// Print encoding and extraction timings, then exit.
    #[arg(long)]
    bench: bool,
    /// Cell size in pixels for `--bench`, such as `10x20` (default: probed).
    #[arg(long, value_parser = parse_cell_size)]
    cell: Option<(u16, u16)>,
    /// Extra audio files for the `--bench` embedded-art timings.
    #[arg(long)]
    extract: Vec<PathBuf>,
}

fn parse_cell_size(text: &str) -> Result<(u16, u16), String> {
    let (width, height) = text
        .split_once('x')
        .ok_or_else(|| format!("expected WIDTHxHEIGHT, got {text:?}"))?;
    let parse = |part: &str| {
        part.parse::<u16>()
            .ok()
            .filter(|&n| n > 0)
            .ok_or_else(|| format!("invalid size {text:?}"))
    };
    Ok((parse(width)?, parse(height)?))
}

/// Runs the proof of concept with the process's arguments.
///
/// # Errors
///
/// Fails if the terminal can't be set up or the sample covers can't be read.
pub fn main() -> Result<()> {
    let args = Args::parse();
    let albums = library::albums(args.albums);
    let kind = args.probe_with;
    if args.bench {
        return bench::run(&albums, args.cell, &args.extract, kind);
    }
    let probe = caps::probe(kind);
    if args.probe {
        for line in probe.report() {
            println!("{line}");
        }
        return Ok(());
    }
    app::run(albums, probe, kind, args.art, args.inline)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cell_sizes() {
        assert_eq!(parse_cell_size("10x20"), Ok((10, 20)));
        assert!(parse_cell_size("10").is_err());
        assert!(parse_cell_size("0x20").is_err());
        assert!(parse_cell_size("ax20").is_err());
    }

    #[test]
    fn the_arguments_are_consistent() {
        use clap::CommandFactory;
        Args::command().debug_assert();
    }
}
