// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The tag reader on arbitrary bytes: reading a track (the scan), inspecting a file (File info)
//! and reading its cover (artwork) never panic. Errors are expected; libFuzzer also reports an
//! input that takes too long or too much memory.
//!
//! The reader takes a path, so each input is written to one file, which is reused.

#![no_main]
// The harness can't go on without its input file, and a panic is how a fuzz target stops.
#![allow(clippy::expect_used)]

use std::fs::File;
use std::io::{Seek as _, Write as _};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock, PoisonError};

use libfuzzer_sys::fuzz_target;
use sap_library::TagReader;

/// The input file and the path that opens it.
struct Input {
    file: File,
    path: PathBuf,
}

impl Input {
    /// A file in memory, which goes away with the process.
    #[cfg(target_os = "linux")]
    fn new() -> Self {
        use std::os::fd::AsRawFd as _;
        let fd = rustix::fs::memfd_create("sap-fuzz-tags", rustix::fs::MemfdFlags::CLOEXEC)
            .expect("memfd_create");
        let file = File::from(fd);
        let path = PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
        Self { file, path }
    }

    /// A file in the temporary directory, named for the process.
    #[cfg(not(target_os = "linux"))]
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("sap-fuzz-tags-{}", std::process::id()));
        let file = File::create(&path).expect("create the input file");
        Self { file, path }
    }

    fn set(&mut self, data: &[u8]) {
        self.file.set_len(0).expect("truncate the input file");
        self.file.rewind().expect("rewind the input file");
        self.file.write_all(data).expect("write the input file");
    }
}

fuzz_target!(|data: &[u8]| {
    static INPUT: OnceLock<Mutex<Input>> = OnceLock::new();
    let mut input = INPUT
        .get_or_init(|| Mutex::new(Input::new()))
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    input.set(data);
    let reader = TagReader::new();
    let _ = reader.read(&input.path);
    let _ = reader.inspect(&input.path);
    let _ = reader.read_cover(&input.path);
});
