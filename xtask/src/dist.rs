// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The release tarball (`cargo xtask dist`, DESIGN.md §6.4): the release build, the shell
//! completions and man page, and the license and README, in
//! `target/dist/sap-<version>-<target>.tar.gz` with its checksum beside it.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};
use sha2::{Digest as _, Sha256};

use crate::ci::banner;

/// The workspace's version, which is sap's.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What goes in a tarball, besides the license and README from the workspace.
pub(crate) struct Inputs<'a> {
    /// The `sap` binary.
    pub(crate) binary: &'a Path,
    /// The directory `dist-assets` wrote: `completions/` and `man/`.
    pub(crate) assets: &'a Path,
}

/// What `assemble` made.
#[derive(Debug)]
pub(crate) struct Tarball {
    pub(crate) path: PathBuf,
    pub(crate) checksum: PathBuf,
}

/// Builds sap and its assets in release and writes the tarball and its checksum into
/// `target/dist`.
pub(crate) fn run(root: &Path) -> Result<()> {
    let target = host_target(root)?;
    let target_dir = root.join("target");
    // One build for both, so sap's library is compiled once. The binary doesn't use `dist`, and
    // the linker leaves it out.
    banner("release build");
    cargo(
        root,
        &[
            "build",
            "--release",
            "--locked",
            "--package",
            "sap",
            "--features",
            "dist",
            "--bin",
            "sap",
            "--example",
            "dist-assets",
        ],
    )?;
    let release = target_dir.join("release");
    let out = target_dir.join("dist");
    fs::create_dir_all(&out).with_context(|| format!("can't create {}", out.display()))?;
    let assets = tempfile::tempdir_in(&out).context("can't make a staging directory")?;

    banner("completions and man page");
    let status = Command::new(release.join("examples").join("dist-assets"))
        .arg(assets.path())
        .status()
        .context("couldn't run dist-assets")?;
    if !status.success() {
        bail!("dist-assets failed ({status})");
    }

    banner("tarball");
    let inputs = Inputs {
        binary: &release.join("sap"),
        assets: assets.path(),
    };
    let tarball = assemble(root, &inputs, &out, VERSION, &target)?;
    println!("{}\n{}", tarball.path.display(), tarball.checksum.display());
    Ok(())
}

/// Writes `out/sap-<version>-<target>.tar.gz`, holding `sap-<version>-<target>/` with the binary,
/// the license, the README, `completions/` and `man/`, and its checksum beside it, as
/// `sha256sum` writes it. `root` has the license and README.
pub(crate) fn assemble(
    root: &Path,
    inputs: &Inputs<'_>,
    out: &Path,
    version: &str,
    target: &str,
) -> Result<Tarball> {
    let name = format!("sap-{version}-{target}");
    let staging = tempfile::tempdir_in(out).context("can't make a staging directory")?;
    let top = staging.path().join(&name);
    fs::create_dir(&top)?;
    copy(inputs.binary, &top.join("sap"))?;
    for file in ["LICENSE", "README.md"] {
        copy(&root.join(file), &top.join(file))?;
    }
    for dir in ["completions", "man"] {
        let from = inputs.assets.join(dir);
        let to = top.join(dir);
        fs::create_dir(&to)?;
        for entry in
            fs::read_dir(&from).with_context(|| format!("can't read {}", from.display()))?
        {
            let entry = entry?;
            copy(&entry.path(), &to.join(entry.file_name()))?;
        }
    }

    let file_name = format!("{name}.tar.gz");
    let path = out.join(&file_name);
    let status = Command::new("tar")
        .args([
            "--create",
            "--gzip",
            "--owner=0",
            "--group=0",
            "--numeric-owner",
            "--sort=name",
        ])
        .arg("--file")
        .arg(&path)
        .arg("--directory")
        .arg(staging.path())
        .arg(&name)
        .status()
        .context("couldn't run tar")?;
    if !status.success() {
        bail!("tar failed ({status})");
    }

    let bytes = fs::read(&path).with_context(|| format!("can't read {}", path.display()))?;
    let checksum = out.join(format!("{file_name}.sha256"));
    fs::write(&checksum, format!("{}  {file_name}\n", sha256_hex(&bytes)))
        .with_context(|| format!("can't write {}", checksum.display()))?;
    Ok(Tarball { path, checksum })
}

/// Copies a file, keeping its permissions, naming it when it fails.
fn copy(from: &Path, to: &Path) -> Result<()> {
    fs::copy(from, to).with_context(|| format!("can't copy {}", from.display()))?;
    Ok(())
}

/// SHA-256 as lowercase hex.
fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            // Writing to a String can't fail.
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

/// rustc's host triple, which the release build is for.
fn host_target(root: &Path) -> Result<String> {
    let output = Command::new("rustc")
        .arg("-vV")
        .current_dir(root)
        .output()
        .context("couldn't run rustc")?;
    if !output.status.success() {
        bail!("rustc -vV failed ({})", output.status);
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .map(str::to_owned)
        .context("rustc -vV printed no host")
}

fn cargo(root: &Path, args: &[&str]) -> Result<()> {
    let status = Command::new(env!("CARGO"))
        .args(args)
        .current_dir(root)
        .status()
        .context("couldn't run cargo")?;
    if !status.success() {
        bail!("cargo {} failed ({status})", args.join(" "));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;
    use std::process::Command;

    use super::{Inputs, assemble, sha256_hex};

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// `tar --list --verbose`'s lines for the tarball: the mode, owner, and name.
    fn listing(tarball: &Path) -> Vec<(String, String, String)> {
        let output = Command::new("tar")
            .args(["--list", "--verbose", "--numeric-owner", "--file"])
            .arg(tarball)
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(|line| {
                let fields: Vec<_> = line.split_whitespace().collect();
                let name = fields.last().unwrap();
                (
                    fields[0].to_owned(),
                    fields[1].to_owned(),
                    (*name).to_owned(),
                )
            })
            .collect()
    }

    #[test]
    fn the_tarball_holds_the_binary_docs_completions_and_man_page() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        write(&root.join("LICENSE"), "MIT");
        write(&root.join("README.md"), "# sap");
        let binary = dir.path().join("build/sap");
        write(&binary, "binary");
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
        let assets = dir.path().join("assets");
        for name in [
            "completions/sap.bash",
            "completions/_sap",
            "completions/sap.fish",
            "man/sap.1",
        ] {
            write(&assets.join(name), name);
        }
        let out = dir.path().join("dist");
        fs::create_dir(&out).unwrap();

        let inputs = Inputs {
            binary: &binary,
            assets: &assets,
        };
        let tarball = assemble(&root, &inputs, &out, "1.2.3", "x86_64-unknown-linux-gnu").unwrap();

        let name = "sap-1.2.3-x86_64-unknown-linux-gnu.tar.gz";
        assert_eq!(tarball.path, out.join(name));
        let entries = listing(&tarball.path);
        let names: Vec<_> = entries.iter().map(|(_, _, name)| name.as_str()).collect();
        let top = "sap-1.2.3-x86_64-unknown-linux-gnu";
        assert_eq!(
            names,
            [
                format!("{top}/"),
                format!("{top}/LICENSE"),
                format!("{top}/README.md"),
                format!("{top}/completions/"),
                format!("{top}/completions/_sap"),
                format!("{top}/completions/sap.bash"),
                format!("{top}/completions/sap.fish"),
                format!("{top}/man/"),
                format!("{top}/man/sap.1"),
                format!("{top}/sap"),
            ]
        );
        assert!(
            entries.iter().all(|(_, owner, _)| owner == "0/0"),
            "{entries:?}"
        );
        let (mode, _, _) = entries.last().unwrap();
        assert_eq!(mode, "-rwxr-xr-x", "the binary stays executable");

        // Only the tarball and its checksum are left.
        let mut left: Vec<_> = fs::read_dir(&out)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(left, [name.to_owned(), format!("{name}.sha256")]);
        let bytes = fs::read(&tarball.path).unwrap();
        assert_eq!(
            fs::read_to_string(&tarball.checksum).unwrap(),
            format!("{}  {name}\n", sha256_hex(&bytes))
        );
    }

    #[test]
    fn the_checksum_is_sha256_in_hex() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn a_missing_asset_directory_is_an_error_naming_it() {
        let dir = tempfile::tempdir().unwrap();
        write(&dir.path().join("LICENSE"), "MIT");
        write(&dir.path().join("README.md"), "# sap");
        write(&dir.path().join("sap"), "binary");
        let inputs = Inputs {
            binary: &dir.path().join("sap"),
            assets: &dir.path().join("nothing"),
        };
        let error = assemble(dir.path(), &inputs, dir.path(), "1.2.3", "t").unwrap_err();
        assert!(
            format!("{error:#}").contains("nothing/completions"),
            "{error:#}"
        );
    }
}
