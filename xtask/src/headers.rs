// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The copyright and license header check (`cargo xtask check-headers`).
//!
//! Every file that allows comments must start with:
//!
//! ```text
//! <comment> Copyright (c) <year or year range> Scott Shumate
//! <comment> SPDX-License-Identifier: MIT
//! ```
//!
//! A file type without a rule is reported as an error, so each new kind of file gets a deliberate
//! decision.

use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};

const OWNER: &str = "Scott Shumate";
const LICENSE: &str = "MIT";

/// How a file type writes comments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommentStyle {
    /// A line comment, such as `//` or `#`.
    Line(&'static str),
    /// A block comment on a single line, such as `<!-- ... -->`.
    Block {
        open: &'static str,
        close: &'static str,
    },
}

/// What the check does with a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rule {
    /// The file must start with the header, written in this comment style.
    Require(CommentStyle),
    /// The file is exempt: generated, binary, or exact-content test data.
    Skip,
}

/// Why a file failed the check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HeaderError {
    /// The copyright line is missing or malformed. Holds the line that was found instead.
    Copyright { found: String },
    /// The license line is missing or malformed. Holds the line that was found instead.
    License { found: String },
}

impl fmt::Display for HeaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Copyright { found } => {
                write!(
                    f,
                    "expected a `Copyright (c) <year> {OWNER}` line, found {found:?}"
                )
            }
            Self::License { found } => {
                write!(
                    f,
                    "expected a `SPDX-License-Identifier: {LICENSE}` line, found {found:?}"
                )
            }
        }
    }
}

/// Chooses the rule for a path relative to the workspace root. Returns `None` for an unknown file
/// type.
pub(crate) fn rule_for(path: &Path) -> Option<Rule> {
    const HASH: Rule = Rule::Require(CommentStyle::Line("#"));

    if is_fixture(path) || is_generated_dir(path) {
        return Some(Rule::Skip);
    }
    let name = path.file_name()?.to_str()?;
    match name {
        // Generated, or the license text itself (which carries its own copyright notice).
        "Cargo.lock" | "LICENSE" => return Some(Rule::Skip),
        // PKGBUILDs are bash.
        ".gitignore" | ".gitattributes" | "PKGBUILD" => return Some(HASH),
        _ => {}
    }
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "rs" => Some(Rule::Require(CommentStyle::Line("//"))),
        "toml" | "yml" | "yaml" | "sh" | "dict" => Some(HASH),
        "sql" => Some(Rule::Require(CommentStyle::Line("--"))),
        "md" => Some(Rule::Require(CommentStyle::Block {
            open: "<!--",
            close: "-->",
        })),
        // Generated snapshots, and binary media.
        "snap" | "png" | "jpg" | "jpeg" | "webp" | "gif" | "flac" | "mp3" | "m4a" | "ogg"
        | "opus" | "wav" | "aif" | "aiff" => Some(Rule::Skip),
        _ => None,
    }
}

/// Checks that `text` starts with the header in the given comment style.
pub(crate) fn check(style: CommentStyle, text: &str) -> Result<(), HeaderError> {
    let mut lines = text.lines();
    let mut first = lines.next().unwrap_or_default();
    // Scripts may start with a shebang, followed by the header.
    if matches!(style, CommentStyle::Line("#")) && first.starts_with("#!") {
        first = lines.next().unwrap_or_default();
    }
    let second = lines.next().unwrap_or_default();

    let copyright = comment_body(style, first)
        .and_then(|body| body.strip_prefix("Copyright (c) "))
        .and_then(|rest| rest.strip_suffix(&format!(" {OWNER}")))
        .is_some_and(is_year_or_range);
    if !copyright {
        return Err(HeaderError::Copyright {
            found: first.to_owned(),
        });
    }

    let license = comment_body(style, second)
        .and_then(|body| body.strip_prefix("SPDX-License-Identifier: "))
        .is_some_and(|id| id == LICENSE);
    if !license {
        return Err(HeaderError::License {
            found: second.to_owned(),
        });
    }
    Ok(())
}

/// Checks every file in the repository that git doesn't ignore.
pub(crate) fn run(root: &Path) -> Result<()> {
    let report = scan(root)?;
    for failure in &report.failures {
        eprintln!("{failure}");
    }
    if !report.failures.is_empty() {
        bail!(
            "{} of {} files failed the header check",
            report.failures.len(),
            report.checked
        );
    }
    println!(
        "{} files have valid headers ({} exempt files skipped).",
        report.checked - report.skipped,
        report.skipped
    );
    Ok(())
}

/// The outcome of checking a repository.
#[derive(Debug)]
struct Report {
    /// How many files were looked at, including skipped ones.
    checked: usize,
    /// How many of those are exempt from the check.
    skipped: usize,
    /// One `path: reason` message per failing file, sorted by path.
    failures: Vec<String>,
}

fn scan(root: &Path) -> Result<Report> {
    let files = repository_files(root)?;
    let mut failures = Vec::new();
    let mut skipped = 0;
    for path in &files {
        match rule_for(path) {
            Some(Rule::Skip) => skipped += 1,
            Some(Rule::Require(style)) => {
                let text = std::fs::read_to_string(root.join(path))
                    .with_context(|| format!("couldn't read {}", path.display()))?;
                if let Err(error) = check(style, &text) {
                    failures.push(format!("{}: {error}", path.display()));
                }
            }
            None => failures.push(format!(
                "{}: no header rule for this file type (add one in xtask/src/headers.rs)",
                path.display()
            )),
        }
    }
    Ok(Report {
        checked: files.len(),
        skipped,
        failures,
    })
}

/// Lists tracked and untracked files, excluding what `.gitignore` ignores and files deleted from
/// the working tree.
fn repository_files(root: &Path) -> Result<Vec<PathBuf>> {
    let output = Command::new("git")
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .current_dir(root)
        .output()
        .context("couldn't run `git ls-files`")?;
    if !output.status.success() {
        bail!(
            "`git ls-files` failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let listing = String::from_utf8(output.stdout).context("a file name isn't valid UTF-8")?;
    let mut files: Vec<PathBuf> = listing
        .split('\0')
        .filter(|name| !name.is_empty())
        .map(PathBuf::from)
        .filter(|path| root.join(path).is_file())
        .collect();
    files.sort();
    files.dedup();
    Ok(files)
}

/// proptest writes its saved failure seeds under `proptest-regressions/`, and rewrites the files.
fn is_generated_dir(path: &Path) -> bool {
    path.components()
        .any(|component| component.as_os_str() == "proptest-regressions")
}

/// Test fixtures (`tests/fixtures/` anywhere in the tree) must keep their exact contents.
fn is_fixture(path: &Path) -> bool {
    let components: Vec<Component<'_>> = path.components().collect();
    components
        .windows(2)
        .any(|pair| pair[0].as_os_str() == "tests" && pair[1].as_os_str() == "fixtures")
}

/// The text inside a comment, or `None` if the line isn't a comment in this style.
fn comment_body(style: CommentStyle, line: &str) -> Option<&str> {
    match style {
        CommentStyle::Line(marker) => line.strip_prefix(marker)?.strip_prefix(' '),
        CommentStyle::Block { open, close } => line
            .strip_prefix(open)?
            .strip_suffix(close)?
            .strip_prefix(' ')?
            .strip_suffix(' '),
    }
}

/// Accepts `2026` or an ascending range such as `2026-2028`.
fn is_year_or_range(text: &str) -> bool {
    let is_year = |part: &str| part.len() == 4 && part.bytes().all(|b| b.is_ascii_digit());
    match text.split_once('-') {
        None => is_year(text),
        Some((start, end)) => is_year(start) && is_year(end) && start < end,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUST: CommentStyle = CommentStyle::Line("//");
    const HASH: CommentStyle = CommentStyle::Line("#");
    const MARKDOWN: CommentStyle = CommentStyle::Block {
        open: "<!--",
        close: "-->",
    };

    #[test]
    fn accepts_rust_header() {
        let text = "// Copyright (c) 2026 Scott Shumate\n// SPDX-License-Identifier: MIT\n\nfn main() {}\n";
        assert_eq!(check(RUST, text), Ok(()));
    }

    #[test]
    fn accepts_hash_header() {
        let text =
            "# Copyright (c) 2026 Scott Shumate\n# SPDX-License-Identifier: MIT\n[package]\n";
        assert_eq!(check(HASH, text), Ok(()));
    }

    #[test]
    fn accepts_markdown_header() {
        let text = "<!-- Copyright (c) 2026 Scott Shumate -->\n<!-- SPDX-License-Identifier: MIT -->\n\n# Title\n";
        assert_eq!(check(MARKDOWN, text), Ok(()));
    }

    #[test]
    fn accepts_shebang_before_hash_header() {
        let text =
            "#!/bin/sh\n# Copyright (c) 2026 Scott Shumate\n# SPDX-License-Identifier: MIT\n";
        assert_eq!(check(HASH, text), Ok(()));
    }

    #[test]
    fn accepts_year_range() {
        let text = "// Copyright (c) 2026-2028 Scott Shumate\n// SPDX-License-Identifier: MIT\n";
        assert_eq!(check(RUST, text), Ok(()));
    }

    #[test]
    fn accepts_crlf_line_endings() {
        let text = "// Copyright (c) 2026 Scott Shumate\r\n// SPDX-License-Identifier: MIT\r\n";
        assert_eq!(check(RUST, text), Ok(()));
    }

    #[test]
    fn rejects_missing_header() {
        let text = "fn main() {}\n";
        assert_eq!(
            check(RUST, text),
            Err(HeaderError::Copyright {
                found: "fn main() {}".to_owned()
            })
        );
    }

    #[test]
    fn rejects_empty_file() {
        assert!(matches!(
            check(RUST, ""),
            Err(HeaderError::Copyright { .. })
        ));
    }

    #[test]
    fn rejects_wrong_owner() {
        let text = "// Copyright (c) 2026 Someone Else\n// SPDX-License-Identifier: MIT\n";
        assert!(matches!(
            check(RUST, text),
            Err(HeaderError::Copyright { .. })
        ));
    }

    #[test]
    fn rejects_bad_years() {
        for years in ["26", "20x6", "2028-2026", "2026-2026", "2026-"] {
            let text = format!(
                "// Copyright (c) {years} Scott Shumate\n// SPDX-License-Identifier: MIT\n"
            );
            assert!(
                matches!(check(RUST, &text), Err(HeaderError::Copyright { .. })),
                "accepted {years:?}"
            );
        }
    }

    #[test]
    fn rejects_missing_license_line() {
        let text = "// Copyright (c) 2026 Scott Shumate\n\nfn main() {}\n";
        assert_eq!(
            check(RUST, text),
            Err(HeaderError::License {
                found: String::new()
            })
        );
    }

    #[test]
    fn rejects_wrong_license() {
        let text = "// Copyright (c) 2026 Scott Shumate\n// SPDX-License-Identifier: Apache-2.0\n";
        assert!(matches!(
            check(RUST, text),
            Err(HeaderError::License { .. })
        ));
    }

    #[test]
    fn rejects_header_in_wrong_comment_style() {
        let text = "# Copyright (c) 2026 Scott Shumate\n# SPDX-License-Identifier: MIT\n";
        assert!(matches!(
            check(RUST, text),
            Err(HeaderError::Copyright { .. })
        ));
        assert!(matches!(
            check(MARKDOWN, text),
            Err(HeaderError::Copyright { .. })
        ));
    }

    #[test]
    fn rejects_header_that_is_not_at_the_top() {
        let text = "\n// Copyright (c) 2026 Scott Shumate\n// SPDX-License-Identifier: MIT\n";
        assert!(matches!(
            check(RUST, text),
            Err(HeaderError::Copyright { .. })
        ));
    }

    #[test]
    fn rejects_shebang_in_rust_files() {
        let text = "#!/usr/bin/env run-cargo-script\n// Copyright (c) 2026 Scott Shumate\n// SPDX-License-Identifier: MIT\n";
        assert!(matches!(
            check(RUST, text),
            Err(HeaderError::Copyright { .. })
        ));
    }

    #[test]
    fn chooses_rules_by_file_type() {
        let cases = [
            ("crates/sap/src/main.rs", Some(Rule::Require(RUST))),
            ("Cargo.toml", Some(Rule::Require(HASH))),
            (".cargo/config.toml", Some(Rule::Require(HASH))),
            (".gitignore", Some(Rule::Require(HASH))),
            (".gitattributes", Some(Rule::Require(HASH))),
            ("ci/check.yml", Some(Rule::Require(HASH))),
            ("scripts/run.sh", Some(Rule::Require(HASH))),
            ("packaging/aur/sap/PKGBUILD", Some(Rule::Require(HASH))),
            (
                "crates/sap-library/src/db/migrations/0001.sql",
                Some(Rule::Require(CommentStyle::Line("--"))),
            ),
            ("DESIGN.md", Some(Rule::Require(MARKDOWN))),
            ("README.MD", Some(Rule::Require(MARKDOWN))),
            ("Cargo.lock", Some(Rule::Skip)),
            ("LICENSE", Some(Rule::Skip)),
            (
                "crates/sap-ui/tests/snapshots/player.snap",
                Some(Rule::Skip),
            ),
            ("assets/generic-album.png", Some(Rule::Skip)),
            (
                "crates/sap-core/proptest-regressions/queue/proptests.txt",
                Some(Rule::Skip),
            ),
            ("Makefile", None),
            ("notes.txt", None),
        ];
        for (path, expected) in cases {
            assert_eq!(rule_for(Path::new(path)), expected, "{path}");
        }
    }

    #[test]
    fn skips_everything_under_test_fixtures() {
        for path in [
            "tests/fixtures/playlists/mixed.m3u",
            "tests/fixtures/audio/tone.rs",
            "crates/sap-library/tests/fixtures/notes.txt",
        ] {
            assert_eq!(rule_for(Path::new(path)), Some(Rule::Skip), "{path}");
        }
        assert_eq!(
            rule_for(Path::new("fixtures/tests/lib.rs")),
            Some(Rule::Require(RUST))
        );
    }

    /// Runs `git` in `dir`, panicking on failure.
    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .args(args)
            .current_dir(dir)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?} failed");
    }

    #[test]
    fn scans_tracked_and_untracked_files_but_not_ignored_or_deleted_ones() {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        let good = "// Copyright (c) 2026 Scott Shumate\n// SPDX-License-Identifier: MIT\n";
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(
            root.join(".gitignore"),
            "# Copyright (c) 2026 Scott Shumate\n# SPDX-License-Identifier: MIT\n/ignored/\n",
        )
        .unwrap();
        std::fs::write(root.join("src/good.rs"), good).unwrap();
        std::fs::write(root.join("src/tracked_bad.rs"), "fn main() {}\n").unwrap();
        std::fs::write(root.join("src/deleted.rs"), good).unwrap();
        std::fs::write(root.join("Cargo.lock"), "exempt\n").unwrap();
        git(root, &["init", "--quiet"]);
        git(root, &["add", "."]);
        std::fs::remove_file(root.join("src/deleted.rs")).unwrap();
        std::fs::write(root.join("src/untracked_bad.rs"), "fn main() {}\n").unwrap();
        std::fs::write(root.join("notes.txt"), "no rule\n").unwrap();
        std::fs::create_dir_all(root.join("ignored")).unwrap();
        std::fs::write(root.join("ignored/bad.rs"), "fn main() {}\n").unwrap();

        let report = scan(root).unwrap();

        // .gitignore, Cargo.lock, notes.txt, good.rs, tracked_bad.rs, untracked_bad.rs
        assert_eq!(report.checked, 6);
        assert_eq!(report.skipped, 1);
        assert_eq!(report.failures.len(), 3, "{:#?}", report.failures);
        assert!(report.failures[0].starts_with("notes.txt: no header rule"));
        assert!(report.failures[1].starts_with("src/tracked_bad.rs: expected a `Copyright"));
        assert!(report.failures[2].starts_with("src/untracked_bad.rs: expected a `Copyright"));
    }

    #[test]
    fn scan_fails_outside_a_git_repository() {
        let dir = tempfile::tempdir().unwrap();
        let error = scan(dir.path()).unwrap_err();
        assert!(error.to_string().contains("git ls-files"), "{error:#}");
    }
}
