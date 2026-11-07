// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Source kinds: the only module that knows what a source kind is (DESIGN.md §4.10). v1 has
//! folders.

mod folder;

pub use folder::{AUDIO_EXTENSIONS, FOLDER_KIND, FolderSource};
