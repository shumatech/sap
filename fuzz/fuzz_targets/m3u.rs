// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The M3U reader on arbitrary bytes: it never panics, and what it reads survives being written
//! and read again, with either path style.

#![no_main]

use std::path::Path;

use libfuzzer_sys::fuzz_target;
use sap_core::playlist::{PathStyle, read, write};

fuzz_target!(|data: &[u8]| {
    let dir = Path::new("/music/Playlists");
    let playlist = read(data, dir);
    for style in [PathStyle::Relative, PathStyle::Absolute] {
        let text = write(&playlist, dir, style);
        assert_eq!(
            read(text.as_bytes(), dir),
            playlist,
            "{style:?} wrote {text:?}"
        );
    }
});
