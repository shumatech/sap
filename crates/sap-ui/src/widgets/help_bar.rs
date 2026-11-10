// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The help bar (DESIGN.md §3.2): the keys for whatever has focus, from the keymap.
//!
//! ```text
//!  ↑↓ move  ←→ pane  ⏎ play  a append  A prepend  i play next  / find  c reveal  v view  d delete  ? help
//! ```
//!
//! When the items don't fit, the lowest-priority ones go first (the later one of a tie), and
//! help always stays. Below 60 columns only the top three stay (§3.13).

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::widgets::Widget;
use sap_core::text::width;

use crate::keymap::HelpItem;
use crate::theme::{StyleKey, Theme};

/// Below this width, the bar keeps at most [`NARROW_ITEMS`] items besides help.
pub const NARROW_WIDTH: u16 = 60;

/// How many items a narrow bar keeps besides help.
pub const NARROW_ITEMS: usize = 3;

/// The help bar.
#[derive(Debug, Clone, Copy)]
pub struct HelpBar<'a> {
    items: &'a [HelpItem],
    theme: &'a Theme,
}

impl<'a> HelpBar<'a> {
    /// The bar for `items` (from [`Keymap::help_bar`](crate::keymap::Keymap::help_bar)).
    #[must_use]
    pub const fn new(items: &'a [HelpItem], theme: &'a Theme) -> Self {
        Self { items, theme }
    }

    /// The items that fit in `columns`, in their order.
    #[must_use]
    pub fn fitting(&self, columns: u16) -> Vec<&'a HelpItem> {
        let mut shown: Vec<&HelpItem> = self.items.iter().collect();
        let kept = |item: &&HelpItem| item.priority == u8::MAX;
        if columns < NARROW_WIDTH {
            while shown.iter().filter(|item| !kept(item)).count() > NARROW_ITEMS {
                drop_lowest(&mut shown);
            }
        }
        while bar_width(&shown) > usize::from(columns) && shown.iter().any(|item| !kept(item)) {
            drop_lowest(&mut shown);
        }
        shown
    }
}

/// Removes the lowest-priority item that isn't kept: the last of a tie.
fn drop_lowest(shown: &mut Vec<&HelpItem>) {
    let lowest = shown
        .iter()
        .enumerate()
        .filter(|(_, item)| item.priority < u8::MAX)
        .min_by_key(|&(index, item)| (item.priority, std::cmp::Reverse(index)))
        .map(|(index, _)| index);
    if let Some(index) = lowest {
        shown.remove(index);
    }
}

/// An item's width: keys, a space and the label (or just the label for a hint).
fn item_width(item: &HelpItem) -> usize {
    if item.keys.is_empty() {
        width(item.label)
    } else {
        width(&item.keys) + 1 + width(item.label)
    }
}

/// A leading space, then items two spaces apart.
fn bar_width(items: &[&HelpItem]) -> usize {
    1 + items.iter().map(|item| item_width(item)).sum::<usize>() + 2 * items.len().saturating_sub(1)
}

impl Widget for HelpBar<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.is_empty() {
            return;
        }
        let key_style = self.theme.style(StyleKey::HelpKey);
        let text_style = self.theme.style(StyleKey::HelpText);
        let right = area.right();
        let mut x = area.x + 1;
        for (index, item) in self.fitting(area.width).into_iter().enumerate() {
            if index > 0 {
                x = x.saturating_add(2);
            }
            let room = |x: u16| usize::from(right.saturating_sub(x));
            if !item.keys.is_empty() {
                (x, _) = buf.set_stringn(x, area.y, &item.keys, room(x), key_style);
                x = x.saturating_add(1);
            }
            (x, _) = buf.set_stringn(x, area.y, item.label, room(x), text_style);
            if x >= right {
                break;
            }
        }
    }
}
