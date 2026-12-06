// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Writes the shell completions and man page into a directory, for `cargo xtask dist` and
//! packages (DESIGN.md §6.4):
//!
//! ```text
//! cargo run --release --features dist --example dist-assets -- DIR
//! ```
//!
//! `DIR/completions` gets `sap.bash`, `_sap` and `sap.fish`, and `DIR/man` gets `sap.1`.

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let (Some(dir), None) = (args.next(), args.next()) else {
        eprintln!("usage: dist-assets DIR");
        return ExitCode::from(2);
    };
    match sap::dist::write(&PathBuf::from(dir)) {
        Ok(files) => {
            for file in files {
                println!("{}", file.display());
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
