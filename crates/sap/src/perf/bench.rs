// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Prepared states for the instruction-count benchmarks (`cargo xtask perf`, DESIGN.md §7.7):
//! the set-up happens before the measured call, so only the call is counted.
//!
//! The library is generated once, natively, and saved (`workload --save-library`); each
//! benchmark opens a copy of it, since generating it under Valgrind would take minutes.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use sap_core::model::{SourceId, Track};
use sap_library::TagReader;
use sap_library::fixture::{LibraryFixture, SyntheticArt};

use super::driver::Driver;
use super::{Options, scripts};

/// The environment variable naming the saved library the benchmarks run on.
pub const LIBRARY_ENV: &str = "SAP_PERF_LIBRARY";

/// What the app starts from: a copy of the saved library, and the covers.
pub struct Prepared {
    library: LibraryFixture,
    art: Arc<SyntheticArt>,
}

/// A copy of the saved library named by [`LIBRARY_ENV`], and the synthetic covers, which take
/// long enough to make that they're set-up too.
///
/// # Panics
///
/// [`LIBRARY_ENV`] isn't set, or the library can't be copied.
#[must_use]
pub fn prepared() -> Prepared {
    let path = std::env::var_os(LIBRARY_ENV)
        .unwrap_or_else(|| panic!("{LIBRARY_ENV} names no saved library"));
    Prepared {
        library: LibraryFixture::copy_of(Path::new(&path)),
        art: Arc::new(SyntheticArt::new()),
    }
}

/// The app with its first frame drawn, on the workloads' terminal (120×40, `blocks` artwork).
pub struct Session(Driver);

impl Session {
    /// Makes the app over the prepared library and draws its first frame.
    #[must_use]
    pub fn start(prepared: Prepared) -> Self {
        Self(Driver::new(
            prepared.library,
            &Options::default(),
            &prepared.art,
        ))
    }

    /// [`Session::start`], then `keys`.
    #[must_use]
    pub fn after(prepared: Prepared, keys: &str) -> Self {
        let mut session = Self::start(prepared);
        session.keys(keys);
        session
    }

    /// [`Session::start`] with `entries` of the library's tracks queued, showing the Queue.
    #[must_use]
    pub fn with_queue(prepared: Prepared, entries: usize) -> Self {
        let mut session = Self::start(prepared);
        let tracks = scripts::tracks(&mut session.0, entries);
        session.0.harness().queue(tracks);
        session.keys("2");
        session
    }

    /// Draws the whole screen again.
    pub fn redraw(&mut self) {
        self.0.redraw();
    }

    /// Presses `keys`, a frame after each.
    pub fn keys(&mut self, keys: &str) {
        self.0.keys(keys);
    }

    /// Lets `by` pass, then delivers the tick the run loop would wake for, and draws.
    pub fn wait(&mut self, by: Duration) {
        self.0.wait(by);
    }
}

/// One audio file, and a library to add it to: a scan's work for a file.
pub struct ScanFile {
    library: LibraryFixture,
    source: SourceId,
    file: PathBuf,
}

impl ScanFile {
    /// An empty library with a folder source, and the fixture `name` in `tests/fixtures/audio`.
    #[must_use]
    pub fn new(name: &str) -> Self {
        let mut library = LibraryFixture::new();
        let source = library.source("Music", "/music");
        let file = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/audio")
            .join(name);
        Self {
            library,
            source,
            file,
        }
    }

    /// Reads the file's tags and adds it to the library, as a scan does for each file.
    ///
    /// # Panics
    ///
    /// The fixture can't be read.
    pub fn read_and_add(&mut self) -> Track {
        let track = TagReader::new()
            .read(&self.file)
            .unwrap_or_else(|error| panic!("{}: {error}", self.file.display()));
        self.library.add(self.source, track.clone());
        track
    }
}
