// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The error view (DESIGN.md §3.12): every error reported this session, newest first, in full.
//! A toast gives an error four seconds and one line; this keeps it. `!` opens and closes it.
//!
//! ```text
//! ┏ Errors · 2 ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
//! ┃ just now                                                        ┃
//! ┃   Couldn't play Black Dog — skipped (unsupported codec)         ┃
//! ┃                                                                 ┃
//! ┃ 5 minutes ago                                                   ┃
//! ┃   The scan of NAS stopped: /mnt/nas has no audio files now, so  ┃
//! ┃   its 4102 tracks were kept (is it mounted?)                    ┃
//! ┃                                                                 ┃
//! ┃ ↑↓ scroll   Esc close                                           ┃
//! ┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
//! ```

use ratatui::Frame;
use ratatui::layout::Rect;
use sap_core::text::{fmt_relative_time, width, wrap};

use crate::component::{Component, Handled, ViewCtx};
use crate::keymap::{Action, KeyContext};
use crate::mouse::{Mouse, MouseKind};
use crate::screen::key_label_in;
use crate::theme::StyleKey;
use crate::widgets::{OverlayFrame, centered};

/// The widest the box gets, frame included: long messages wrap rather than run across a wide
/// terminal.
const MAX_WIDTH: u16 = 100;

/// Columns the message is indented by, under its time.
const INDENT: usize = 2;

/// The error view, scrolled by lines.
#[derive(Debug, Clone, Default)]
pub struct ErrorsView {
    /// The first line in view.
    scroll: usize,
    /// How many lines the last draw showed, for paging.
    page: usize,
    /// How many lines there were to show at the last draw.
    lines: usize,
    closed: bool,
}

impl ErrorsView {
    /// The view, at the newest error.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether `Esc` or `!` closed it.
    #[must_use]
    pub const fn is_closed(&self) -> bool {
        self.closed
    }

    /// The furthest it scrolls: the last line at the bottom.
    const fn max_scroll(&self) -> usize {
        self.lines.saturating_sub(self.page)
    }

    /// The text lines for the errors, `columns` wide, with each line's style.
    fn text(ctx: &ViewCtx<'_>, columns: usize) -> Vec<(String, StyleKey)> {
        let mut lines = Vec::new();
        for error in ctx.toasts.errors() {
            if !lines.is_empty() {
                lines.push((String::new(), StyleKey::Text));
            }
            let when = error.at.map_or_else(
                || "just now".to_owned(),
                |at| fmt_relative_time(at, ctx.wall),
            );
            lines.push((when, StyleKey::TextDim));
            let indent = " ".repeat(INDENT);
            for line in wrap(&error.text, columns.saturating_sub(INDENT)) {
                lines.push((format!("{indent}{line}"), StyleKey::Text));
            }
        }
        if lines.is_empty() {
            lines.push((
                "Nothing has gone wrong since sap started.".to_owned(),
                StyleKey::TextDim,
            ));
        }
        lines
    }

    /// The keys line: `↑↓ scroll   Esc close`, with `↓ more` on the right when there is.
    fn keys(ctx: &ViewCtx<'_>) -> String {
        let label = |action| key_label_in(ctx, KeyContext::Errors, action);
        format!(
            "{}{} scroll   {} close",
            label(Action::Up),
            label(Action::Down),
            label(Action::Back)
        )
    }
}

impl Component for ErrorsView {
    fn context(&self) -> KeyContext {
        KeyContext::Errors
    }

    fn handle(&mut self, action: Action, _ctx: &ViewCtx<'_>) -> Handled {
        let page = self.page.max(1);
        self.scroll = match action {
            Action::Up => self.scroll.saturating_sub(1),
            Action::Down => self.scroll + 1,
            Action::PageUp => self.scroll.saturating_sub(page),
            Action::PageDown => self.scroll + page,
            Action::Top => 0,
            Action::Bottom => usize::MAX,
            Action::Back | Action::ShowErrors => {
                self.closed = true;
                return Handled::Consumed;
            }
            // Global keys still work: playing, the volume, switching modes.
            _ => return Handled::Ignored,
        }
        .min(self.max_scroll());
        Handled::Consumed
    }

    /// The wheel scrolls it.
    fn mouse(&mut self, mouse: Mouse, ctx: &ViewCtx<'_>) -> Handled {
        match mouse.kind {
            MouseKind::ScrollUp => self.handle(Action::Up, ctx),
            MouseKind::ScrollDown => self.handle(Action::Down, ctx),
            _ => Handled::Consumed,
        }
    }

    /// Draws the box floating over `area` (the manager area): inset from its edges, so the panes'
    /// borders show around it, and at most [`MAX_WIDTH`] wide.
    fn render(&mut self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        let outer = centered(
            area,
            area.width.saturating_sub(8).min(MAX_WIDTH),
            area.height.saturating_sub(2),
        );
        let count = ctx.toasts.errors().len();
        let title = if count == 0 {
            "Errors".to_owned()
        } else {
            format!("Errors · {count}")
        };
        frame.render_widget(&OverlayFrame::new(&title, ctx.theme), outer);
        let inner = OverlayFrame::inner(outer);
        if inner.width < 2 || inner.height < 2 {
            return;
        }
        // A column of margin each side, and the keys on the last row.
        let columns = usize::from(inner.width - 2);
        let text = Self::text(ctx, columns);
        self.page = usize::from(inner.height - 1);
        self.lines = text.len();
        self.scroll = self.scroll.min(self.max_scroll());
        let buf = frame.buffer_mut();
        for ((line, style), y) in text
            .iter()
            .skip(self.scroll)
            .zip(inner.y..inner.bottom() - 1)
        {
            buf.set_stringn(inner.x + 1, y, line, columns, ctx.theme.style(*style));
        }
        let keys_y = inner.bottom() - 1;
        let keys = Self::keys(ctx);
        buf.set_stringn(
            inner.x + 1,
            keys_y,
            &keys,
            columns,
            ctx.theme.style(StyleKey::TextDim),
        );
        if self.scroll < self.max_scroll() {
            let more = "↓ more";
            let x = inner.right() - 1 - u16::try_from(width(more)).unwrap_or(0);
            if usize::from(x - inner.x) > width(&keys) + 2 {
                buf.set_stringn(x, keys_y, more, columns, ctx.theme.style(StyleKey::TextDim));
            }
        }
    }
}

#[cfg(test)]
mod tests;
