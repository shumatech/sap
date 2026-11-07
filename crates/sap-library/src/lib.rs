// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Music library for sap, the Simple Audio Player.
//!
//! SQLite schema and queries, source adapters and scanning, tag reading, duplicate resolution,
//! artwork lookup and the playlist store.

pub mod db;
#[cfg(any(test, feature = "test-support"))]
pub mod fixture;
mod read;
pub mod sources;
mod tags;

pub use db::{DbError, LibraryDb};
pub use read::ReadConn;
pub use tags::{TagError, TagReader};
