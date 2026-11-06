// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Terminal artwork: what the terminal can draw, and the `blocks` text renderer.

mod caps;
mod probe;
mod text_art;

pub use caps::{
    Artwork, ArtworkSetting, CellSize, GraphicsCaps, ImageProtocol, ProbeOutcome, art_cols,
};
pub use probe::{PROBE_TIMEOUT, PROBE_TIMEOUT_ANSWERING, probe};
pub use text_art::{SAMPLE_HEIGHT, SAMPLE_WIDTH, SymbolSet, TextArt, TextCell};
