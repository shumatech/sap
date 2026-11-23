// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Text for the terminal: display widths, ellipsis, wrapping, number and time formatting,
//! natural sort order, and several values of a tag shown as one.
//!
//! Widths are counted per grapheme cluster with `unicode-width`, the same way ratatui lays text
//! out, so a string shortened here takes exactly the columns ratatui gives it.

mod ellipsis;
mod format;
mod natural;
mod values;
mod wrap;

pub use ellipsis::{ELLIPSIS, ellipsize_end, ellipsize_middle, ellipsize_path, width};
pub use format::{
    count_noun, fmt_binary_bytes, fmt_bytes, fmt_count, fmt_duration, fmt_gain, fmt_relative_time,
    fmt_total,
};
pub use natural::{SortKey, fold, natural_cmp, without_article};
pub use values::{SHOWN_JOINED, more_values, shown_joined, shown_values, values_field};
pub use wrap::wrap;
