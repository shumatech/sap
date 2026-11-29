// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The help overlay (DESIGN.md §3.12, A8): every binding for what has focus, then its parents'
//! up to the global ones. Typing narrows it, and `⏎` runs the highlighted command, so it doubles
//! as a command palette.
//!
//! ```text
//! ┏ Keys · Queue ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
//! ┃ Search ▏sel█                                         4 matches ┃
//! ┃ ────────────────────────────────────────────────────────────── ┃
//! ┃  Queue                                                         ┃
//! ┃▌   Ctrl-↑ Ctrl-↓  Extend selection up / down                   ┃
//! ┃    Ctrl-A         Select all                                   ┃
//! ┃                                                                ┃
//! ┃  ↑↓ choose   ⏎ run   Esc close                                 ┃
//! ┃ ────────────────────────────────────────────────────────────── ┃
//! ┃  sap 0.1.0 (1a2b3c4) · Copyright © 2026 Scott Shumate          ┃
//! ┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
//! ```

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use sap_core::text::{count_noun, ellipsize_end, fold, width};

use crate::component::{Component, Handled, ViewCtx};
use crate::keymap::{Action, HelpGroup, KeyChord, KeyContext, LabelStyle};
use crate::screen::key_label_in;
use crate::theme::StyleKey;
use crate::widgets::{Edit, OverlayFrame, TextField, centered};

/// The widest the box gets, frame included.
const MAX_WIDTH: u16 = 84;

/// The widest the keys column gets; longer keys are cut.
const MAX_KEYS: usize = 18;

/// The rows above the list (the search, a rule) and below it (a blank, the keys, a rule, the
/// version).
const CHROME: u16 = 6;

/// One line of the list: a group's title, or one of its bindings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Line {
    Title(usize),
    Row(usize, usize),
}

/// The help overlay for one context.
#[derive(Debug)]
pub struct HelpOverlay {
    /// What had focus when it opened: whose keys it lists, and what a command runs on.
    under: KeyContext,
    groups: Vec<HelpGroup>,
    /// The rows that match, by group and row, in order.
    matches: Vec<(usize, usize)>,
    /// The match the cursor is on.
    cursor: usize,
    /// The first list line in view.
    scroll: usize,
    search: TextField,
    outcome: Option<HelpOutcome>,
}

/// How the overlay finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelpOutcome {
    /// `Esc`.
    Closed,
    /// `⏎` on a command: run it on what's under the overlay.
    Run(Action),
}

impl HelpOverlay {
    /// The overlay for `under`'s keys, as `ctx`'s keymap has them.
    #[must_use]
    pub fn new(under: KeyContext, ctx: &ViewCtx<'_>) -> Self {
        let style = match ctx.ui.keys {
            LabelStyle::Ascii => LabelStyle::Ascii,
            LabelStyle::Long | LabelStyle::Short => LabelStyle::Long,
        };
        let mut groups = ctx.keymap.help_overlay(under, style);
        if !ctx.commands.any() {
            // No track or album command: `Ctrl-T` does nothing (DESIGN.md §3.6b).
            for group in &mut groups {
                group.rows.retain(|row| row.action != Action::RunCommand);
            }
            groups.retain(|group| !group.rows.is_empty());
        }
        let mut overlay = Self {
            under,
            groups,
            matches: Vec::new(),
            cursor: 0,
            scroll: 0,
            search: TextField::new(),
            outcome: None,
        };
        overlay.narrow();
        overlay
    }

    /// Whose keys it lists.
    #[must_use]
    pub const fn under(&self) -> KeyContext {
        self.under
    }

    /// How it finished, once it has; taking it.
    pub const fn take_outcome(&mut self) -> Option<HelpOutcome> {
        self.outcome.take()
    }

    /// The command the cursor is on.
    #[must_use]
    pub fn highlighted(&self) -> Option<Action> {
        let &(group, row) = self.matches.get(self.cursor)?;
        Some(self.groups[group].rows[row].action)
    }

    /// Keeps the rows that have every word of the search in their keys or what they do.
    fn narrow(&mut self) {
        let terms: Vec<String> = self.search.value().split_whitespace().map(fold).collect();
        let terms = &terms;
        self.matches = self
            .groups
            .iter()
            .enumerate()
            .flat_map(|(group, help)| {
                help.rows.iter().enumerate().filter_map(move |(row, line)| {
                    let text = fold(&format!("{} {}", line.keys, line.about));
                    terms
                        .iter()
                        .all(|term| text.contains(term.as_str()))
                        .then_some((group, row))
                })
            })
            .collect();
        self.cursor = 0;
        self.scroll = 0;
    }

    /// The list's lines: each group with a match, its title and then its matching rows.
    fn lines(&self) -> Vec<Line> {
        let mut lines = Vec::new();
        let mut last = None;
        for &(group, row) in &self.matches {
            if last != Some(group) {
                lines.push(Line::Title(group));
                last = Some(group);
            }
            lines.push(Line::Row(group, row));
        }
        lines
    }
}

impl Component for HelpOverlay {
    fn context(&self) -> KeyContext {
        KeyContext::HelpOverlay
    }

    fn handle(&mut self, action: Action, _ctx: &ViewCtx<'_>) -> Handled {
        let count = self.matches.len();
        match action {
            Action::Up if count > 0 => self.cursor = (self.cursor + count - 1) % count,
            Action::Down if count > 0 => self.cursor = (self.cursor + 1) % count,
            Action::Up | Action::Down => {}
            Action::Back => self.outcome = Some(HelpOutcome::Closed),
            Action::Submit => {
                if let Some(action) = self.highlighted() {
                    self.outcome = Some(HelpOutcome::Run(action));
                }
            }
            _ => match self.search.apply(action) {
                Edit::Changed => self.narrow(),
                Edit::Moved => {}
                Edit::Unchanged => return Handled::Ignored,
            },
        }
        Handled::Consumed
    }

    fn key(&mut self, chord: KeyChord, _ctx: &ViewCtx<'_>) -> Handled {
        if self.search.handle(chord) == Edit::Changed {
            self.narrow();
        }
        Handled::Consumed
    }

    /// Draws the box floating over `area` (the manager area), like the error view.
    fn render(&mut self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        let outer = centered(
            area,
            area.width.saturating_sub(8).min(MAX_WIDTH),
            area.height.saturating_sub(2),
        );
        let title = format!("Keys · {}", self.under.title());
        frame.render_widget(&OverlayFrame::new(&title, ctx.theme), outer);
        let inner = OverlayFrame::inner(outer);
        if inner.width < 12 || inner.height <= CHROME {
            return;
        }
        let more = self.render_list(frame, inner, ctx);
        render_keys(frame, inner, ctx, more);
        render_version(frame, inner, ctx);
        self.render_search(frame, inner, ctx);
    }
}

impl HelpOverlay {
    /// The search on the first row, how many match on its right, and a rule under it.
    fn render_search(&self, frame: &mut Frame<'_>, inner: Rect, ctx: &ViewCtx<'_>) {
        let theme = ctx.theme;
        let columns = usize::from(inner.width - 2);
        let label = "Search ▏";
        let label_width = u16::try_from(width(label)).unwrap_or(0);
        let count = count_noun(self.matches.len() as u64, "match", "matches");
        let count_width = u16::try_from(width(&count)).unwrap_or(0);
        let count_x = inner.right().saturating_sub(count_width + 1);
        let buf = frame.buffer_mut();
        let text = theme.style(StyleKey::Text);
        buf.set_stringn(inner.x + 1, inner.y, label, columns, text);
        let dim = theme.style(StyleKey::TextDim);
        buf.set_stringn(count_x, inner.y, &count, columns, dim);
        let rule = "─".repeat(columns);
        let border = theme.style(StyleKey::Border);
        buf.set_stringn(inner.x + 1, inner.y + 1, &rule, columns, border);
        let field = Rect {
            x: inner.x + 1 + label_width,
            y: inner.y,
            width: count_x.saturating_sub(inner.x + 2 + label_width),
            height: 1,
        };
        frame.render_widget(self.search.widget(theme, ""), field);
        if !field.is_empty() {
            frame.set_cursor_position(self.search.cursor_position(field));
        }
    }

    /// The list, scrolled to keep the cursor's row in view. Returns whether there's more below.
    fn render_list(&mut self, frame: &mut Frame<'_>, inner: Rect, ctx: &ViewCtx<'_>) -> bool {
        let theme = ctx.theme;
        let columns = usize::from(inner.width - 2);
        let lines = self.lines();
        let rows = usize::from(inner.height - CHROME);
        let cursor_line = self
            .matches
            .get(self.cursor)
            .and_then(|&(group, row)| lines.iter().position(|&line| line == Line::Row(group, row)));
        if let Some(at) = cursor_line {
            // Its group's title too, when it's the group's first row.
            let top = if at > 0 && matches!(lines[at - 1], Line::Title(_)) {
                at - 1
            } else {
                at
            };
            self.scroll = self.scroll.min(top).max((at + 1).saturating_sub(rows));
        }
        let keys_width = self
            .matches
            .iter()
            .map(|&(group, row)| width(&self.groups[group].rows[row].keys))
            .max()
            .unwrap_or(0)
            .min(MAX_KEYS);
        let list_y = inner.y + 2;
        let buf = frame.buffer_mut();
        if lines.is_empty() {
            let dim = theme.style(StyleKey::TextDim);
            buf.set_stringn(inner.x + 2, list_y, "No keys match.", columns - 1, dim);
        }
        for (line, y) in lines.iter().skip(self.scroll).zip(list_y..).take(rows) {
            match *line {
                Line::Title(group) => {
                    let title = self.groups[group].context.title();
                    let style = theme.style(StyleKey::PaneTitle);
                    buf.set_stringn(inner.x + 2, y, title, columns - 1, style);
                }
                Line::Row(group, row) => {
                    let help = &self.groups[group].rows[row];
                    let selected = self.matches.get(self.cursor) == Some(&(group, row));
                    let base = if selected {
                        theme.style(StyleKey::ListSelected)
                    } else {
                        theme.style(StyleKey::Text)
                    };
                    buf.set_style(Rect::new(inner.x, y, inner.width, 1), base);
                    if selected {
                        buf.set_stringn(inner.x, y, "▌", 1, theme.style(StyleKey::ListGutter));
                    }
                    let keys = ellipsize_end(&help.keys, keys_width);
                    // On the cursor's row, the row's colors: `help.key`'s is often the
                    // selection's background.
                    let key_style = if selected {
                        base.add_modifier(Modifier::BOLD)
                    } else {
                        base.patch(theme.style(StyleKey::HelpKey))
                    };
                    buf.set_stringn(inner.x + 4, y, &keys, columns.saturating_sub(3), key_style);
                    let about_x = inner.x + 4 + u16::try_from(keys_width + 2).unwrap_or(0);
                    let about_room = usize::from(inner.right().saturating_sub(about_x + 1));
                    buf.set_stringn(about_x, y, help.about, about_room, base);
                }
            }
        }
        lines.len() > self.scroll + rows
    }
}

/// The keys line above the version, with `↓ more` on its right when there's more below.
fn render_keys(frame: &mut Frame<'_>, inner: Rect, ctx: &ViewCtx<'_>, more: bool) {
    let columns = usize::from(inner.width - 2);
    let label = |action| key_label_in(ctx, KeyContext::HelpOverlay, action);
    let keys = format!(
        "{}{} choose   {} run   {} close",
        label(Action::Up),
        label(Action::Down),
        label(Action::Submit),
        label(Action::Back),
    );
    let dim = ctx.theme.style(StyleKey::TextDim);
    let buf = frame.buffer_mut();
    let keys_y = inner.bottom() - 3;
    buf.set_stringn(inner.x + 2, keys_y, &keys, columns - 1, dim);
    if more {
        let more = "↓ more";
        let x = inner.right() - 1 - u16::try_from(width(more)).unwrap_or(0);
        if usize::from(x - inner.x) > width(&keys) + 3 {
            buf.set_stringn(x, keys_y, more, columns, dim);
        }
    }
}

/// A rule, and sap's version and copyright under it on the last row.
fn render_version(frame: &mut Frame<'_>, inner: Rect, ctx: &ViewCtx<'_>) {
    let theme = ctx.theme;
    let columns = usize::from(inner.width - 2);
    let buf = frame.buffer_mut();
    let rule = "─".repeat(columns);
    let border = theme.style(StyleKey::Border);
    buf.set_stringn(inner.x + 1, inner.bottom() - 2, &rule, columns, border);
    let line = format!("sap {} · Copyright © 2026 Scott Shumate", ctx.version);
    let dim = theme.style(StyleKey::TextDim);
    buf.set_stringn(inner.x + 2, inner.bottom() - 1, &line, columns - 1, dim);
}

#[cfg(test)]
mod tests;
