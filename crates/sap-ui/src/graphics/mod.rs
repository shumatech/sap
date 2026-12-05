// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Terminal artwork (DESIGN.md §4.4): what the terminal can draw, the encoders, and the cache
//! and painter the views use.
//!
//! At startup, [`probe`] finds what the terminal can do, and an [`ArtworkSetting`] resolves it to
//! an [`Artwork`] mode, which configures the [`ArtworkCache`]. Each frame draws through an
//! [`ArtPainter`], then hands what it drew to [`ArtworkCache::update`].

mod cache;
mod caps;
mod encoder;
mod generic;
mod painter;
mod probe;
mod text_art;

/// The fake artwork and caches the cache's tests use, for other modules' tests.
#[cfg(test)]
pub(crate) use cache::tests as testing;
pub use cache::{ArtRequest, ArtworkCache, DEFAULT_CAPACITY, Lookup, decodes, encodes};
pub use caps::{
    Artwork, ArtworkSetting, CellSize, CellWatch, GraphicsCaps, ImageProtocol, ProbeOutcome,
    art_cols,
};
pub use encoder::{EncodedArt, ImageRenderer};
pub use generic::generic_image;
pub use painter::ArtPainter;
pub use probe::{PROBE_TIMEOUT, PROBE_TIMEOUT_ANSWERING, probe, window_cell};
pub use text_art::{SAMPLE_HEIGHT, SAMPLE_WIDTH, SymbolSet, TextArt, TextCell};
