// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Progress bars (DESIGN.md §3.4 *Progress bars*): one style for every bar in sap.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::widgets::Widget;

use crate::theme::{StyleKey, Theme};

/// How progress bars are drawn (`ui.progress_style`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProgressStyle {
    /// `━━━━●·····`: filled and empty differ in shape as well as color.
    #[default]
    Dots,
    /// `━━━━●─────`: a continuous track, like a GUI slider.
    Line,
    /// `█████░░░░░`: the knob is set apart by color alone.
    Blocks,
    /// `====O-----`: for limited fonts and wide-glyph terminals.
    Ascii,
}

impl ProgressStyle {
    /// The filled, knob and empty glyphs.
    #[must_use]
    pub const fn glyphs(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Dots => ("━", "●", "·"),
            Self::Line => ("━", "●", "─"),
            Self::Blocks => ("█", "█", "░"),
            Self::Ascii => ("=", "O", "-"),
        }
    }
}

/// A one-row bar across its area. With a knob (the player's position bar), the knob marks the
/// position and moves one cell at a time; without one (scan progress), the bar just fills.
#[derive(Debug, Clone, Copy)]
pub struct ProgressBar<'a> {
    ratio: f64,
    style: ProgressStyle,
    knob: bool,
    paused: bool,
    theme: &'a Theme,
}

impl<'a> ProgressBar<'a> {
    /// A bar `ratio` of the way (clamped to 0–1), without a knob.
    #[must_use]
    pub fn new(ratio: f64, style: ProgressStyle, theme: &'a Theme) -> Self {
        Self {
            ratio: if ratio.is_nan() {
                0.0
            } else {
                ratio.clamp(0.0, 1.0)
            },
            style,
            knob: false,
            paused: false,
            theme,
        }
    }

    /// With the knob at the position.
    #[must_use]
    pub const fn knob(mut self, knob: bool) -> Self {
        self.knob = knob;
        self
    }

    /// With the knob in its paused style.
    #[must_use]
    pub const fn paused(mut self, paused: bool) -> Self {
        self.paused = paused;
        self
    }

    /// How many cells are filled, and where the knob is, in a bar `width` cells wide.
    fn layout(&self, width: u16) -> (u16, Option<u16>) {
        let cells = f64::from(width);
        if self.knob && width > 0 {
            // Truncating keeps the knob on a cell until the position reaches the next one.
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "0 ≤ ratio × width ≤ width, which fits"
            )]
            let at = ((self.ratio * cells) as u16).min(width - 1);
            (at, Some(at))
        } else {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "0 ≤ ratio × width ≤ width, which fits"
            )]
            let filled = (self.ratio * cells).round() as u16;
            (filled, None)
        }
    }
}

impl Widget for ProgressBar<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.is_empty() {
            return;
        }
        let (filled_glyph, knob_glyph, empty_glyph) = self.style.glyphs();
        let (filled, knob) = self.layout(area.width);
        let knob_style = if self.paused {
            StyleKey::ProgressKnobPaused
        } else {
            StyleKey::ProgressKnob
        };
        for offset in 0..area.width {
            let (glyph, key) = if knob == Some(offset) {
                (knob_glyph, knob_style)
            } else if offset < filled {
                (filled_glyph, StyleKey::ProgressFilled)
            } else {
                (empty_glyph, StyleKey::ProgressEmpty)
            };
            let cell = &mut buf[(area.x + offset, area.y)];
            cell.set_symbol(glyph);
            cell.set_style(self.theme.style(key));
        }
    }
}
