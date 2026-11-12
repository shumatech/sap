// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The tab bar (DESIGN.md §3.2, A1): the modes with their keys, and a status area on the right.
//!
//! ```text
//!  sap  [1 Library]   2 Queue    3 Playlists    4 Sources            ↻ ~/Music ━━━━━━········ 42%
//! ```

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::Widget;
use sap_core::text::{ellipsize_end, width};

use super::progress::{ProgressBar, ProgressStyle};
use crate::theme::{Icons, StyleKey, Theme};

/// One mode's tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tab<'a> {
    /// The key that shows it (`1`).
    pub key: &'a str,
    /// Its name (`Library`).
    pub name: &'a str,
}

/// What the status area shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TabStatus<'a> {
    /// Nothing.
    None,
    /// A scan: the source, and how far it's got if the total is known.
    Scan {
        /// The source's name.
        label: &'a str,
        /// 0–1, if known.
        ratio: Option<f64>,
    },
    /// Quiet text, such as Sources' totals.
    Text(&'a str),
    /// A toast (shown for a few seconds, over any scan).
    Toast {
        /// The message.
        text: &'a str,
        /// Whether it reports an error.
        error: bool,
    },
}

/// A piece of the tab bar's text, and the tab it belongs to.
#[derive(Debug, Clone)]
struct Piece {
    text: String,
    style: Style,
    tab: Option<usize>,
}

/// The scan bar's width, as in the mockup.
const SCAN_BAR: u16 = 14;

/// Below this many columns, the status area is left out.
const MIN_STATUS: u16 = 8;

/// The tab bar.
#[derive(Debug, Clone, Copy)]
pub struct TabBar<'a> {
    tabs: &'a [Tab<'a>],
    active: usize,
    breadcrumb: Option<&'a str>,
    status: TabStatus<'a>,
    progress: ProgressStyle,
    theme: &'a Theme,
    icons: &'a Icons,
}

impl<'a> TabBar<'a> {
    /// `tabs`, with `active` showing.
    #[must_use]
    pub const fn new(
        tabs: &'a [Tab<'a>],
        active: usize,
        theme: &'a Theme,
        icons: &'a Icons,
    ) -> Self {
        Self {
            tabs,
            active,
            breadcrumb: None,
            status: TabStatus::None,
            progress: ProgressStyle::Dots,
            theme,
            icons,
        }
    }

    /// Showing only the active tab, followed by `crumb` (`4 Sources › Add source`), while the
    /// file picker is open over it.
    #[must_use]
    pub const fn breadcrumb(mut self, crumb: Option<&'a str>) -> Self {
        self.breadcrumb = crumb;
        self
    }

    /// With `status` on the right.
    #[must_use]
    pub const fn status(mut self, status: TabStatus<'a>) -> Self {
        self.status = status;
        self
    }

    /// Drawing the scan bar in `style`.
    #[must_use]
    pub const fn progress_style(mut self, style: ProgressStyle) -> Self {
        self.progress = style;
        self
    }

    /// The tabs as pieces: `[1 Library]` for the active one, ` 2 Queue ` for the others, or
    /// just their keys when `short`.
    fn pieces(&self, short: bool) -> Vec<Piece> {
        let piece = |text: String, style, tab| Piece { text, style, tab };
        let mut pieces = vec![piece(
            " sap ".to_owned(),
            self.theme.style(StyleKey::PaneTitle),
            None,
        )];
        if let (Some(crumb), Some(tab)) = (self.breadcrumb, self.tabs.get(self.active)) {
            pieces.push(piece("  ".to_owned(), Style::new(), None));
            pieces.push(piece(
                format!("{} {} › {crumb}", tab.key, tab.name),
                self.theme.style(StyleKey::TabActive),
                None,
            ));
            return pieces;
        }
        for (index, tab) in self.tabs.iter().enumerate() {
            let gap = if index == 0 { " " } else { "  " };
            pieces.push(piece(gap.to_owned(), Style::new(), None));
            let (text, key) = if index == self.active {
                (format!("[{} {}]", tab.key, tab.name), StyleKey::TabActive)
            } else if short {
                (format!(" {} ", tab.key), StyleKey::TabInactive)
            } else {
                (format!(" {} {} ", tab.key, tab.name), StyleKey::TabInactive)
            };
            pieces.push(piece(text, self.theme.style(key), Some(index)));
        }
        pieces
    }

    /// The pieces that fit `area`'s row, each with its column: the tabs' names give way to
    /// their keys when they and the status don't both fit.
    fn placed(&self, area: Rect) -> Vec<(u16, Piece)> {
        let tabs_width = |pieces: &[Piece]| {
            let cells: usize = pieces.iter().map(|piece| width(&piece.text)).sum();
            u16::try_from(cells).unwrap_or(u16::MAX)
        };
        // Tab names matter more than the scan bar, which goes first; then the names go. The
        // status has a space either side.
        let wanted = if self.status == TabStatus::None {
            0
        } else {
            self.status_width(false).max(MIN_STATUS) + 2
        };
        let mut pieces = self.pieces(false);
        if tabs_width(&pieces) + wanted > area.width {
            pieces = self.pieces(true);
        }
        let mut x = area.x;
        let mut placed = Vec::new();
        for piece in pieces {
            if x >= area.right() {
                break;
            }
            let cells = u16::try_from(width(&piece.text)).unwrap_or(u16::MAX);
            let at = x;
            x = x.saturating_add(cells).min(area.right());
            placed.push((at, piece));
        }
        placed
    }

    /// Where each tab is drawn in `area`, with its index: none while the picker's breadcrumb
    /// shows.
    #[must_use]
    pub fn tab_areas(&self, area: Rect) -> Vec<(Rect, usize)> {
        let area = Rect { height: 1, ..area };
        self.placed(area)
            .into_iter()
            .filter_map(|(x, piece)| {
                let cells = u16::try_from(width(&piece.text)).unwrap_or(u16::MAX);
                let rect = Rect::new(x, area.y, cells, 1).intersection(area);
                piece.tab.map(|tab| (rect, tab))
            })
            .collect()
    }

    /// The status area's natural width, with the scan bar or without.
    fn status_width(&self, with_bar: bool) -> u16 {
        let cells = match self.status {
            TabStatus::None => 0,
            TabStatus::Scan { label, ratio } => {
                let bar = if with_bar && ratio.is_some() {
                    usize::from(SCAN_BAR) + 5
                } else {
                    0
                };
                width(self.icons.scanning) + 1 + width(label) + bar
            }
            TabStatus::Toast { text, .. } | TabStatus::Text(text) => width(text),
        };
        u16::try_from(cells).unwrap_or(u16::MAX)
    }

    fn render_status(&self, area: Rect, buf: &mut Buffer) {
        let style = self.theme.style(StyleKey::TabStatus);
        match self.status {
            TabStatus::None => {}
            TabStatus::Text(text) => {
                let text = ellipsize_end(text, usize::from(area.width));
                let x = area.right() - u16::try_from(width(&text)).unwrap_or(area.width);
                buf.set_stringn(x, area.y, &text, usize::from(area.width), style);
            }
            TabStatus::Toast { text, error } => {
                let key = if error {
                    StyleKey::ToastError
                } else {
                    StyleKey::Toast
                };
                let text = ellipsize_end(text, usize::from(area.width));
                let x = area.right() - u16::try_from(width(&text)).unwrap_or(area.width);
                buf.set_stringn(
                    x,
                    area.y,
                    &text,
                    usize::from(area.width),
                    self.theme.style(key),
                );
            }
            TabStatus::Scan { label, ratio } => {
                // The bar goes first when there isn't room.
                let bar = ratio.filter(|_| area.width >= self.status_width(true));
                let tail = if bar.is_some() { SCAN_BAR + 5 } else { 0 };
                let room = usize::from(area.width - tail);
                let head = format!("{} {label}", self.icons.scanning);
                let head = ellipsize_end(&head, room);
                let head_width = u16::try_from(width(&head)).unwrap_or(0);
                let x = area.right() - tail - head_width;
                buf.set_stringn(x, area.y, &head, room, style);
                if let Some(ratio) = bar.map(|ratio| ratio.clamp(0.0, 1.0)) {
                    let bar_x = area.right() - tail + 1;
                    ProgressBar::new(ratio, self.progress, self.theme)
                        .render(Rect::new(bar_x, area.y, SCAN_BAR, 1), buf);
                    let percent = format!("{:>3}%", (ratio * 100.0).round());
                    buf.set_string(bar_x + SCAN_BAR, area.y, percent, style);
                }
            }
        }
    }
}

impl Widget for TabBar<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.is_empty() {
            return;
        }
        let area = Rect { height: 1, ..area };
        let mut x = area.x;
        for (at, piece) in self.placed(area) {
            let room = usize::from(area.right() - at);
            let (end, _) = buf.set_stringn(at, area.y, &piece.text, room, piece.style);
            x = end;
        }
        // A space after the tabs, and one at the right edge to match the one before `sap`.
        let left = area.right().saturating_sub(x);
        if left >= MIN_STATUS + 2 && self.status != TabStatus::None {
            let status = Rect::new(x + 1, area.y, left - 2, 1);
            self.render_status(status, buf);
        }
    }
}
