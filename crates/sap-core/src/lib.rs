// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Pure domain logic for sap, the Simple Audio Player.
//!
//! Models, the play queue, the filter language, the M3U codec, text formatting and the port
//! traits implemented by the other crates. No threads, no terminal and no database.

pub mod dedup;
pub mod filter;
pub mod model;
pub mod playlist;
pub mod ports;
pub mod queue;
pub mod status;
pub mod text;
