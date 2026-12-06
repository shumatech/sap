// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Sets `SAP_VERSION` to the package's version, and in sap's own git checkout the commit it was
//! built from, marked when there are changes not committed: `0.1.0 (1a2b3c4-dirty)`.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let version = env!("CARGO_PKG_VERSION");
    let version = match commit() {
        Some(commit) => format!("{version} ({commit})"),
        None => version.to_owned(),
    };
    println!("cargo::rustc-env=SAP_VERSION={version}");
}

/// The commit checked out, `-dirty` when there are changes, asking cargo to run this again when
/// it could change.
fn commit() -> Option<String> {
    let top = PathBuf::from(git(&["rev-parse", "--show-toplevel"])?);
    // Only sap's own checkout: a source tarball built inside another repository (a package's,
    // such as an AUR checkout) would otherwise take that repository's commit.
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if top.canonicalize().ok()? != workspace.canonicalize().ok()? {
        return None;
    }
    let git_dir = PathBuf::from(git(&["rev-parse", "--absolute-git-dir"])?);
    let common_dir = PathBuf::from(git(&[
        "rev-parse",
        "--path-format=absolute",
        "--git-common-dir",
    ])?);
    // A new commit or branch, or a change staged.
    rerun_if_changed(&git_dir.join("HEAD"));
    rerun_if_changed(&git_dir.join("index"));
    rerun_if_changed(&common_dir.join("packed-refs"));
    rerun_if_changed(&common_dir.join("refs"));
    // An edit, which makes it dirty (a directory counts every file in it).
    for entry in git(&["-C", top.to_str()?, "ls-tree", "--name-only", "HEAD"])?.lines() {
        rerun_if_changed(&top.join(entry));
    }
    // No tag matches, so it's the commit alone.
    git(&["describe", "--always", "--dirty", "--exclude=*"])
}

/// What `git args` prints, trimmed, when it succeeds.
fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8(output.stdout).ok()?.trim().to_owned())
}

fn rerun_if_changed(path: &Path) {
    if path.exists() {
        println!("cargo::rerun-if-changed={}", path.display());
    }
}
