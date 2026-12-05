// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The scan workload: a full scan of a folder source holding copies of the audio fixtures, in
//! album folders of twelve.

use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use anyhow::Context as _;
use sap_core::ports::CancelToken;
use sap_library::LibraryDb;
use sap_library::Scanner;
use sap_library::scanner::ScanMode;
use sap_library::sources::{FOLDER_KIND, FolderSource};

use super::{Options, Report};

/// Scans `files` copies of the fixtures, `options.repeat` times.
pub(super) fn run(name: &'static str, files: usize, options: &Options) -> anyhow::Result<Report> {
    std::fs::create_dir_all(&options.scratch)
        .with_context(|| format!("can't create {}", options.scratch.display()))?;
    let dir = tempfile::Builder::new()
        .prefix("sap-scan-")
        .tempdir_in(&options.scratch)
        .context("can't make the scan's directory")?;
    let music = dir.path().join("music");
    lay_out(&music, files)?;
    let mut db = LibraryDb::open(&dir.path().join("library.db"))?;
    let source = {
        let write = db.write()?;
        let source = write.add_source(
            FOLDER_KIND,
            "Scan",
            &music.to_string_lossy(),
            SystemTime::UNIX_EPOCH,
        )?;
        write.commit()?;
        source
    };
    let provider = FolderSource::new(&music);
    let scanner = Scanner::new();
    let mut report = Report::new(name, files);
    for _ in 0..options.repeat.max(1) {
        let start = Instant::now();
        let done = scanner.scan(
            &mut db,
            source,
            &provider,
            ScanMode::Full,
            &CancelToken::new(),
            &mut |_| {},
        )?;
        report.add_scan(
            start.elapsed(),
            done.added + done.updated,
            done.failed.len(),
        );
    }
    Ok(report)
}

/// Puts `files` of the audio fixtures, round and round, in album folders under `music`: hard
/// links where it can, copies where it can't.
fn lay_out(music: &Path, files: usize) -> anyhow::Result<()> {
    // The workspace's `tests/fixtures/audio`; sap-fixtures has it too, but sap is published and
    // it isn't.
    let audio = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/audio");
    let mut fixtures: Vec<PathBuf> = std::fs::read_dir(&audio)
        .with_context(|| format!("can't list {}", audio.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_file())
        .collect();
    fixtures.sort();
    anyhow::ensure!(!fixtures.is_empty(), "no fixtures in {}", audio.display());
    for index in 0..files {
        let fixture = &fixtures[index % fixtures.len()];
        let album = music.join(format!("Album {:05}", index / 12));
        if index % 12 == 0 {
            std::fs::create_dir_all(&album)
                .with_context(|| format!("can't create {}", album.display()))?;
        }
        let name = fixture.file_name().unwrap_or_default().to_string_lossy();
        let file = album.join(format!("{:02} {name}", index % 12 + 1));
        if std::fs::hard_link(fixture, &file).is_err() {
            std::fs::copy(fixture, &file).with_context(|| {
                format!("can't copy {} to {}", fixture.display(), file.display())
            })?;
        }
    }
    Ok(())
}
