// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Pane frames (DESIGN.md §3.2 *Pane borders*): one or more panes side by side, framed the way
//! `ui.borders` says.
//!
//! ```text
//! full      ┌ Artists ─────── 196/318 ─┐┏ Albums ━━━━━━━━━━━━━━━┓
//!           │ …                        │┃ …                     ┃
//!           └──────────────────────────┘┗ /fl▏ ━━━━━━━━ 6 of 15 ━┛
//! minimal    Artists           196/318 │ Albums  /fl▏    6 of 15
//!            …                         │ …
//! ```
//!
//! With full borders the title is in the top border and the status in the bottom one, and the
//! focused pane's border is heavy. With minimal borders each pane starts with a header row, the
//! title on the left and the status on the right, the focused title bold in `border.focused`,
//! and neighbours are split by one line. A quick-find query goes at the bottom left with full
//! borders, after the title with minimal ones, in `pane.query`; when it's tight the status goes
//! first. Floating windows keep their borders either way: they
//! don't use this.

use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, BorderType, Widget};
use sap_core::text::{ellipsize_end, width};

use crate::theme::{StyleKey, Theme};

/// The title keeps this many columns (or all of a shorter one) before any status shows.
const TITLE_KEEPS: u16 = 10;

/// With minimal borders, the title keeps this many columns (or all of a shorter one) before a
/// quick-find query shows.
const QUERY_TITLE_KEEPS: u16 = 3;

/// How panes are framed (`ui.borders`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Borders {
    /// A box around every pane.
    #[default]
    Full,
    /// A header row per pane, and a line between neighbours.
    Minimal,
}

/// One pane of a [`PaneFrame`].
#[derive(Debug, Clone)]
pub struct Pane<'a> {
    /// The pane's name.
    pub title: &'a str,
    /// Its position or status (`196/318`, quick-find's count), drawn on the right.
    pub status: Line<'a>,
    /// Quick-find's query (`/fl▏`), drawn on the left in `pane.query`; empty when not narrowed.
    pub query: &'a str,
    /// Whether it has focus.
    pub focused: bool,
    /// Its share of the width.
    pub width: Constraint,
}

impl<'a> Pane<'a> {
    /// A pane called `title`, taking whatever width is left, with no status and no focus.
    #[must_use]
    pub fn new(title: &'a str) -> Self {
        Self {
            title,
            status: Line::default(),
            query: "",
            focused: false,
            width: Constraint::Fill(1),
        }
    }

    /// With `status` on the right.
    #[must_use]
    pub fn status(mut self, status: impl Into<Line<'a>>) -> Self {
        self.status = status.into();
        self
    }

    /// With quick-find's `query` on the left.
    #[must_use]
    pub const fn query(mut self, query: &'a str) -> Self {
        self.query = query;
        self
    }

    /// With focus, or without.
    #[must_use]
    pub const fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Taking `width` of the frame.
    #[must_use]
    pub const fn width(mut self, width: Constraint) -> Self {
        self.width = width;
        self
    }
}

/// Panes side by side, framed.
#[derive(Debug, Clone)]
pub struct PaneFrame<'a> {
    panes: Vec<Pane<'a>>,
    borders: Borders,
    theme: &'a Theme,
}

impl<'a> PaneFrame<'a> {
    /// `panes`, left to right, framed with `borders`.
    #[must_use]
    pub const fn new(panes: Vec<Pane<'a>>, borders: Borders, theme: &'a Theme) -> Self {
        Self {
            panes,
            borders,
            theme,
        }
    }

    /// Where each pane's content goes in `area`, left to right.
    #[must_use]
    pub fn inner(&self, area: Rect) -> Vec<Rect> {
        self.outer(area)
            .into_iter()
            .map(|outer| match self.borders {
                Borders::Full => Block::bordered().inner(outer),
                Borders::Minimal => Rect {
                    y: outer.y.saturating_add(1).min(outer.bottom()),
                    height: outer.height.saturating_sub(1),
                    ..outer
                },
            })
            .collect()
    }

    /// Each pane's whole area, frame included. With minimal borders the lines between them are
    /// left out.
    fn outer(&self, area: Rect) -> Vec<Rect> {
        let widths = self.panes.iter().map(|pane| pane.width);
        match self.borders {
            Borders::Full => Layout::horizontal(widths).split(area).to_vec(),
            Borders::Minimal => {
                let mut constraints = Vec::with_capacity(self.panes.len() * 2);
                for (index, width) in widths.enumerate() {
                    if index > 0 {
                        constraints.push(Constraint::Length(1));
                    }
                    constraints.push(width);
                }
                Layout::horizontal(constraints)
                    .split(area)
                    .iter()
                    .step_by(2)
                    .copied()
                    .collect()
            }
        }
    }

    fn style(&self, key: StyleKey) -> Style {
        self.theme.style(key)
    }

    fn render_full(&self, pane: &Pane<'_>, outer: Rect, buf: &mut Buffer) {
        let (border_type, border) = if pane.focused {
            (BorderType::Thick, StyleKey::BorderFocused)
        } else {
            (BorderType::Plain, StyleKey::Border)
        };
        Block::bordered()
            .border_type(border_type)
            .border_style(self.style(border))
            .render(outer, buf);
        if outer.width < 4 || outer.height < 2 {
            return;
        }
        // ` Title ` after the corner on the top border; ` status ` on the bottom one, with a line
        // each side of it.
        let room = outer.width - 2;
        let status_width = line_width(&pane.status);
        let mut status_room = if status_width == 0 || status_width + 4 > room {
            0
        } else {
            status_width + 2
        };
        // ` query ` after the bottom corner, with a line between it and the status.
        let query_width = text_width(pane.query);
        if query_width > 0 && status_room > 0 && query_width + 2 + 1 + status_room + 1 > room {
            status_room = 0;
        }
        if query_width > 0 && room >= 4 {
            let query = padded(pane.query, room - 1);
            buf.set_stringn(
                outer.x + 1,
                outer.bottom() - 1,
                &query,
                usize::from(room - 1),
                self.style(StyleKey::PaneQuery),
            );
        }
        let title_room = room;
        let title = padded(pane.title, title_room);
        buf.set_stringn(
            outer.x + 1,
            outer.y,
            &title,
            usize::from(title_room),
            self.style(StyleKey::PaneTitle),
        );
        if status_room > 0 {
            let x = outer.right() - 2 - status_room;
            let y = outer.bottom() - 1;
            let gap = Style::default();
            buf.set_stringn(x, y, " ", 1, gap);
            buf.set_line(x + 1, y, &pane.status, status_width);
            buf.set_stringn(x + 1 + status_width, y, " ", 1, gap);
        }
    }

    fn render_minimal(&self, pane: &Pane<'_>, outer: Rect, buf: &mut Buffer) {
        if outer.width < 2 || outer.height == 0 {
            return;
        }
        // A space each side of the header.
        let room = outer.width - 2;
        let status_width = line_width(&pane.status);
        let keeps = title_keeps(pane.title);
        let query_width = text_width(pane.query);
        // Two columns between the title and the query. The query matters more than the rest of
        // the title: it can cut the title to a few columns.
        let query_room =
            if query_width > 0 && keeps.min(QUERY_TITLE_KEEPS) + 2 + query_width <= room {
                query_width + 2
            } else {
                0
            };
        let shows_status = status_width > 0 && keeps + query_room + 1 + status_width <= room;
        let title_room = room
            .saturating_sub(query_room)
            .saturating_sub(if shows_status { status_width + 1 } else { 0 });
        let title_style = if pane.focused {
            self.style(StyleKey::PaneTitle)
                .patch(self.style(StyleKey::BorderFocused))
                .add_modifier(Modifier::BOLD)
        } else {
            self.style(StyleKey::TextDim)
        };
        let title = ellipsize_end(pane.title, usize::from(title_room));
        buf.set_stringn(
            outer.x + 1,
            outer.y,
            &title,
            usize::from(title_room),
            title_style,
        );
        if query_room > 0 {
            let x = outer.x + 1 + text_width(&title).min(title_room) + 2;
            buf.set_stringn(
                x,
                outer.y,
                pane.query,
                usize::from(query_width),
                self.style(StyleKey::PaneQuery),
            );
        }
        if shows_status {
            let x = outer.right() - 1 - status_width;
            buf.set_line(x, outer.y, &pane.status, status_width);
        }
    }

    /// The lines between neighbouring panes, with minimal borders.
    fn render_separators(&self, outer: &[Rect], buf: &mut Buffer) {
        let style = self.style(StyleKey::Border);
        for pair in outer.windows(2) {
            let x = pair[0].right();
            if x >= pair[1].x {
                continue;
            }
            for y in pair[0].top()..pair[0].bottom() {
                buf[(x, y)].set_symbol("│").set_style(style);
            }
        }
    }
}

impl Widget for &PaneFrame<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let area = area.intersection(buf.area);
        let outer = self.outer(area);
        for (pane, &rect) in self.panes.iter().zip(&outer) {
            if rect.is_empty() {
                continue;
            }
            match self.borders {
                Borders::Full => self.render_full(pane, rect, buf),
                Borders::Minimal => self.render_minimal(pane, rect, buf),
            }
        }
        if self.borders == Borders::Minimal {
            self.render_separators(&outer, buf);
        }
    }
}

fn text_width(text: &str) -> u16 {
    u16::try_from(width(text)).unwrap_or(u16::MAX)
}

/// How much of `title` is kept before a status shows.
fn title_keeps(title: &str) -> u16 {
    u16::try_from(width(title))
        .unwrap_or(u16::MAX)
        .min(TITLE_KEEPS)
}

/// `title` as ` title `, cut to `room` columns with an ellipsis.
fn padded(title: &str, room: u16) -> String {
    let room = usize::from(room);
    if room < 3 {
        return String::new();
    }
    format!(" {} ", ellipsize_end(title, room - 2))
}

fn line_width(line: &Line<'_>) -> u16 {
    u16::try_from(
        line.spans
            .iter()
            .map(|span| width(&span.content))
            .sum::<usize>(),
    )
    .unwrap_or(u16::MAX)
}
