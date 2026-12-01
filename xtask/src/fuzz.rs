// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The fuzz targets in `fuzz/` (`cargo xtask fuzz`, and briefly in the gate): cargo-fuzz on the
//! nightly toolchain, seeded from the committed fixtures.

use std::path::Path;
use std::process::Command;

use anyhow::{Context as _, Result, bail};

/// A fuzz target: its name in `fuzz/Cargo.toml`, the committed inputs that seed it, and its
/// libFuzzer dictionary.
#[derive(Debug)]
pub(crate) struct Target {
    pub(crate) name: &'static str,
    seeds: &'static [&'static str],
    dict: Option<&'static str>,
}

pub(crate) const TARGETS: [Target; 3] = [
    Target {
        name: "filter",
        seeds: &[],
        dict: Some("fuzz/filter.dict"),
    },
    Target {
        name: "m3u",
        seeds: &["tests/fixtures/playlists"],
        dict: None,
    },
    Target {
        name: "tags",
        seeds: &["tests/fixtures/audio", "tests/fixtures/images"],
        dict: None,
    },
];

/// How long `cargo xtask fuzz` runs each target unless told otherwise, in seconds.
pub(crate) const DEFAULT_SECONDS: u32 = 300;

/// How long the gate runs each target, in seconds.
pub(crate) const GATE_SECONDS: u32 = 10;

/// Whether the nightly toolchain and cargo-fuzz are both installed.
pub(crate) fn available() -> bool {
    Command::new("cargo")
        .args(["+nightly", "fuzz", "--version"])
        .output()
        .is_ok_and(|output| output.status.success())
}

/// Runs `targets` for `seconds` each, stopping at the first that finds a failure.
pub(crate) fn run(root: &Path, targets: &[&Target], seconds: u32) -> Result<()> {
    if !available() {
        bail!(
            "fuzzing needs the nightly toolchain (`rustup toolchain install nightly`) and \
             cargo-fuzz (Arch: the `cargo-fuzz` package)"
        );
    }
    for target in targets {
        run_target(root, target, seconds)?;
    }
    Ok(())
}

/// The target named `name`.
pub(crate) fn target(name: &str) -> Result<&'static Target> {
    TARGETS
        .iter()
        .find(|target| target.name == name)
        .with_context(|| {
            let names: Vec<_> = TARGETS.iter().map(|target| target.name).collect();
            format!(
                "no fuzz target `{name}` (the targets: {})",
                names.join(", ")
            )
        })
}

fn run_target(root: &Path, target: &Target, seconds: u32) -> Result<()> {
    crate::ci::banner(&format!("fuzz {} ({seconds} s)", target.name));
    // The corpus grows with every run (`fuzz/corpus/` isn't committed); the seeds are only read.
    let corpus = Path::new("fuzz/corpus").join(target.name);
    std::fs::create_dir_all(root.join(&corpus))
        .with_context(|| format!("couldn't create {}", corpus.display()))?;
    let mut command = Command::new("cargo");
    command
        .args(["+nightly", "fuzz", "run", target.name])
        .arg(&corpus)
        .args(target.seeds)
        .arg("--")
        .arg(format!("-max_total_time={seconds}"));
    if let Some(dict) = target.dict {
        command.arg(format!("-dict={dict}"));
    }
    // The workspace's release profile is for shipping: thin LTO slows every fuzz build, and
    // stripped symbols leave a crash's backtrace unreadable.
    let status = command
        .env("CARGO_PROFILE_RELEASE_LTO", "false")
        .env("CARGO_PROFILE_RELEASE_STRIP", "none")
        .env("CARGO_PROFILE_RELEASE_DEBUG", "line-tables-only")
        .current_dir(root)
        .status()
        .context("couldn't run `cargo +nightly fuzz`")?;
    if !status.success() {
        bail!(
            "fuzz target `{}` failed ({status}); the input is in fuzz/artifacts/{}/",
            target.name,
            target.name
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("xtask is in the workspace")
    }

    #[test]
    fn the_targets_are_the_fuzz_crates_binaries() {
        let manifest = std::fs::read_to_string(root().join("fuzz/Cargo.toml")).unwrap();
        let manifest: toml::Table = manifest.parse().unwrap();
        let mut bins: Vec<&str> = manifest["bin"]
            .as_array()
            .unwrap()
            .iter()
            .map(|bin| bin["name"].as_str().unwrap())
            .collect();
        bins.sort_unstable();
        let names: Vec<&str> = TARGETS.iter().map(|target| target.name).collect();
        assert_eq!(names, bins);
    }

    #[test]
    fn the_seeds_and_dictionaries_exist() {
        for target in &TARGETS {
            for seeds in target.seeds {
                assert!(root().join(seeds).is_dir(), "{seeds}");
            }
            if let Some(dict) = target.dict {
                assert!(root().join(dict).is_file(), "{dict}");
            }
        }
    }

    #[test]
    fn targets_are_found_by_name() {
        assert_eq!(target("m3u").unwrap().name, "m3u");
        let error = target("mp3").unwrap_err().to_string();
        assert!(error.contains("filter, m3u, tags"), "{error}");
    }
}
