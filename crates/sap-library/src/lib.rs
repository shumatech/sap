// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Music library for sap, the Simple Audio Player.
//!
//! SQLite schema and queries, source adapters and scanning, tag reading, duplicate resolution,
//! artwork lookup and the playlist store.

pub mod album;
pub mod art;
pub mod counters;
pub mod db;
mod dedup;
mod edit;
#[cfg(any(test, feature = "test-support"))]
pub mod fixture;
pub mod playlists;
pub mod query;
mod read;
pub mod scanner;
pub mod service;
pub mod sources;
mod tags;
mod write;

pub use db::{DbError, LibraryDb};
pub use edit::{RereadReport, TagsProgress, TagsReport, TrackEdits};
pub use read::ReadConn;
pub use scanner::{Failed, ScanError, ScanProgress, ScanReport, Scanner};
pub use service::{LibraryCommand, LibraryEvent, LibraryHandle, LibraryService, SourceSpec};
pub use tags::{TagError, TagReader, TagWriteError, TagWriter};
pub use write::{Stored, WriteConn};
