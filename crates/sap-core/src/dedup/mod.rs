// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Duplicate tracks (DESIGN.md §3.10): when two files are the same track, and which copy the
//! Library shows. Pure, so every rule is tested without a database; `sap-library`'s
//! `Deduplicator` applies it after each scan.

mod identity;
mod quality;

pub use identity::{DURATION_TOLERANCE, TrackIdentity, edition_key, group, normalize};
pub use quality::{
    CODEC_FACTORS, Candidate, QualityScore, TIE_PERCENT, pick_preferred, tag_completeness,
};
