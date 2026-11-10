// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Floating windows (DESIGN.md §3.12): menus, dialogs and the help overlay, each a heavy box
//! centered over what's behind it. They keep their borders with `ui.borders = "minimal"`.
//!
//! ```text
//! ┏ Sort queue ━━━━━━━━━━━━━━━━┓
//! ┃  a  Artist                 ┃
//! ┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
//! ```

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::widgets::{Block, BorderType, Clear, Widget};
use sap_core::text::ellipsize_end;

use crate::theme::{StyleKey, Theme};

/// A box `width` × `height` (frame included) centered in `area`, cut to fit it.
#[must_use]
pub fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
}

/// An overlay's frame: it clears its area, draws the box and the title in the top border.
#[derive(Debug, Clone, Copy)]
pub struct OverlayFrame<'a> {
    title: &'a str,
    theme: &'a Theme,
}

impl<'a> OverlayFrame<'a> {
    /// A frame called `title`.
    #[must_use]
    pub const fn new(title: &'a str, theme: &'a Theme) -> Self {
        Self { title, theme }
    }

    /// Where the content goes in `area`.
    #[must_use]
    pub fn inner(area: Rect) -> Rect {
        Block::bordered().inner(area)
    }
}

impl Widget for &OverlayFrame<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        Clear.render(area, buf);
        Block::bordered()
            .border_type(BorderType::Thick)
            .border_style(self.theme.style(StyleKey::OverlayBorder))
            .style(self.theme.style(StyleKey::Text))
            .render(area, buf);
        // ` Title ` after the corner, with a line before the other corner.
        let room = usize::from(area.width.saturating_sub(3));
        if room >= 3 {
            let title = format!(" {} ", ellipsize_end(self.title, room - 2));
            buf.set_stringn(
                area.x + 1,
                area.y,
                title,
                room,
                self.theme.style(StyleKey::OverlayTitle),
            );
        }
    }
}
