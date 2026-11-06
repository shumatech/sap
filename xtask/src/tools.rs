// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Finding and running external tools.

use std::ffi::OsStr;
use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context as _, Result, bail};

/// Finds an executable on `PATH`.
pub(crate) fn find_in_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

/// Fails, naming every missing tool, unless all of `names` are on `PATH`.
pub(crate) fn require(names: &[&str]) -> Result<()> {
    let missing: Vec<&str> = names
        .iter()
        .copied()
        .filter(|name| find_in_path(name).is_none())
        .collect();
    if !missing.is_empty() {
        bail!("missing required tools: {}", missing.join(", "));
    }
    Ok(())
}

/// Runs a program to completion and returns its standard output. Fails with its standard error
/// when it exits unsuccessfully.
pub(crate) fn output<I, S>(program: &str, args: I) -> Result<Vec<u8>>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let output = Command::new(program)
        .args(args)
        .output()
        .with_context(|| format!("couldn't run `{program}` (is it installed?)"))?;
    if !output.status.success() {
        bail!(
            "`{program}` failed ({}):\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim_end()
        );
    }
    Ok(output.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_programs_on_path() {
        assert!(find_in_path("cargo").is_some());
        assert!(find_in_path("no-such-program-for-sap").is_none());
    }

    #[test]
    fn require_names_every_missing_tool() {
        assert!(require(&["cargo"]).is_ok());
        let error = require(&["cargo", "no-such-a", "no-such-b"]).unwrap_err();
        assert_eq!(
            error.to_string(),
            "missing required tools: no-such-a, no-such-b"
        );
    }

    #[test]
    fn output_returns_stdout_and_reports_failures() {
        assert_eq!(output("cargo", ["--version"]).unwrap()[..6], *b"cargo ");
        let error = output("cargo", ["no-such-subcommand-for-sap"]).unwrap_err();
        assert!(error.to_string().starts_with("`cargo` failed"), "{error}");
        assert!(output("no-such-program-for-sap", [""; 0]).is_err());
    }
}
