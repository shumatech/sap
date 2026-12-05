// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Runs a performance workload (DESIGN.md §7.7) and prints where its time went. `cargo xtask
//! profile` runs it under `perf`; it can also be run alone:
//!
//! ```text
//! cargo run --release --features perf --example workload -- browse --tracks 100000
//! ```

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use clap::Parser;
use ratatui::layout::Size;
use sap::perf::{self, Art, Options, WORKLOADS};
use sap_library::fixture::LibraryFixture;

#[derive(Debug, Parser)]
#[command(about = "Run a sap performance workload and print where its time went")]
struct Args {
    /// The workload; leave it out to list them.
    workload: Option<String>,
    /// The library's tracks (the scan's files); each workload has its own default.
    #[arg(long)]
    tracks: Option<usize>,
    /// The generated library's seed.
    #[arg(long, default_value_t = 1)]
    seed: u64,
    /// The artwork: off, blocks or kitty.
    #[arg(long, default_value = "blocks")]
    art: Art,
    /// The terminal's size, as `COLSxROWS`.
    #[arg(long, default_value = "120x40", value_parser = size)]
    size: Size,
    /// How many times to run the scenario, each on a new app over the same library.
    #[arg(long, default_value_t = 1)]
    repeat: usize,
    /// Where the scan puts its files.
    #[arg(long)]
    scratch: Option<PathBuf>,
    /// Instead of running a workload, generate the library (`--tracks`, default 100,000, and
    /// `--seed`) and save it here, for the instruction-count benchmarks.
    #[arg(long, value_name = "FILE")]
    save_library: Option<PathBuf>,
}

fn size(text: &str) -> Result<Size, String> {
    let (cols, rows) = text
        .split_once('x')
        .ok_or_else(|| format!("{text}: expected COLSxROWS, such as 120x40"))?;
    let number = |part: &str| {
        part.parse::<u16>()
            .ok()
            .filter(|&value| value > 0)
            .ok_or_else(|| format!("{text}: expected COLSxROWS, such as 120x40"))
    };
    Ok(Size::new(number(cols)?, number(rows)?))
}

fn main() -> ExitCode {
    let args = Args::parse();
    if let Some(path) = &args.save_library {
        let library = LibraryFixture::synthetic(args.tracks.unwrap_or(100_000), args.seed);
        let _ = std::fs::remove_file(path);
        library.save(path);
        return ExitCode::SUCCESS;
    }
    let Some(name) = args.workload else {
        for workload in &WORKLOADS {
            println!("{:<12} {}", workload.name, workload.about);
        }
        return ExitCode::SUCCESS;
    };
    let result = perf::workload(&name).and_then(|workload| {
        let options = Options {
            tracks: args.tracks,
            seed: args.seed,
            art: args.art,
            size: args.size,
            repeat: args.repeat,
            scratch: args.scratch.unwrap_or_else(std::env::temp_dir),
            allocations: None,
        };
        let start = Instant::now();
        let report = perf::run(workload, &options)?;
        print!("{report}");
        println!("\n{}", report.counts_table(false));
        println!(
            "{:.2} s in all, the library's generation included",
            start.elapsed().as_secs_f64()
        );
        Ok(())
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}
