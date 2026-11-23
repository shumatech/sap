// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Reading what a file holds, for File info (DESIGN.md §3.6c).

use crate::model::{FileInfo, Locator};

/// Why a file couldn't be inspected, as one line to show: the file and the cause.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct InspectError(pub String);

/// Reads a file's format, tags and pictures. Implemented by `sap-library`'s tag reader, and
/// faked in tests. Called off the UI thread.
pub trait Inspector: Send + Sync {
    /// What the file at `locator` holds.
    ///
    /// # Errors
    ///
    /// The file can't be read, isn't audio, or can't be parsed.
    fn inspect(&self, locator: &Locator) -> Result<FileInfo, InspectError>;
}
