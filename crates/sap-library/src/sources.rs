// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Source kinds: the only module that knows what a source kind is (DESIGN.md §4.10). v1 has
//! folders.

mod folder;
mod nesting;

use std::path::PathBuf;

use sap_core::ports::SourceProvider;

pub use folder::{AUDIO_EXTENSIONS, FOLDER_KIND, FolderSource};
pub use nesting::{Placement, place_folder};

/// The provider for a source stored as `kind` at `location`, or `None` for a kind this sap
/// doesn't know (one added by a newer version).
#[must_use]
pub fn provider(kind: &str, location: &str) -> Option<Box<dyn SourceProvider>> {
    match kind {
        FOLDER_KIND => Some(Box::new(FolderSource::new(PathBuf::from(location)))),
        _ => None,
    }
}
