// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Quick-find (DESIGN.md §3.6): `/` narrows the focused list as you type, fzf style.
//!
//! The query uses fzf's syntax (`'exact`, `^prefix`, `suffix$`, `!not`; spaces separate terms)
//! and case is smart: lowercase matches either case. Matches are ordered by score, with ties in
//! list order, and the matched characters are highlighted with `list.match`.
//!
//! The cursor goes to the best match as the query changes. Opening and closing keep it on the
//! same entry, so `/shine` `⏎` `Esc` leaves the full list on what was found.

use std::cell::RefCell;
use std::cmp::Reverse;

use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use ratatui::buffer::Buffer;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use sap_core::text::ellipsize_end;
use unicode_segmentation::UnicodeSegmentation;

use super::rich_list::{ListRow, ListState};
use super::text_field::{Edit, TextField};
use crate::keymap::{Action, KeyChord};

#[cfg(test)]
mod tests;

/// Quick-find on one list.
pub struct QuickFind {
    query: TextField,
    /// The query the matches are for.
    matched: String,
    pattern: Pattern,
    matcher: RefCell<Matcher>,
    /// Rows that match, best first; `None` while closed.
    matches: Option<Vec<usize>>,
    /// How many rows were searched.
    total: usize,
    /// Whether keys go to the query (until `⏎` keeps the narrowing).
    typing: bool,
}

impl Default for QuickFind {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for QuickFind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QuickFind")
            .field("query", &self.query.value())
            .field("matches", &self.matches.as_ref().map(Vec::len))
            .field("typing", &self.typing)
            .finish_non_exhaustive()
    }
}

impl QuickFind {
    /// Closed.
    #[must_use]
    pub fn new() -> Self {
        Self {
            query: TextField::new(),
            matched: String::new(),
            pattern: Pattern::default(),
            matcher: RefCell::new(Matcher::new(Config::DEFAULT)),
            matches: None,
            total: 0,
            typing: false,
        }
    }

    /// Whether the list is narrowed (typing or kept).
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.matches.is_some()
    }

    /// Whether keys go to the query.
    #[must_use]
    pub const fn is_typing(&self) -> bool {
        self.typing
    }

    /// The query field.
    #[must_use]
    pub const fn query(&self) -> &TextField {
        &self.query
    }

    /// The rows shown, best first, for [`RichList::view`](super::RichList::view); `None` while
    /// closed.
    #[must_use]
    pub fn matches(&self) -> Option<&[usize]> {
        self.matches.as_deref()
    }

    /// `/` pressed: starts (or goes back to) typing. A new search shows every row, with the
    /// cursor where it was.
    pub fn open<T: ListRow>(&mut self, rows: &[T], state: &mut ListState) {
        self.typing = true;
        if self.matches.is_none() {
            self.query.clear();
            self.matched.clear();
            self.pattern = Pattern::default();
            self.matches = Some((0..rows.len()).collect());
            self.total = rows.len();
            state.select(state.cursor(), rows.len());
        }
    }

    /// `⏎`: stops typing and keeps the narrowing.
    pub const fn keep(&mut self) {
        self.typing = false;
    }

    /// `Esc`: shows every row again, with the cursor on the entry it was on.
    pub fn close(&mut self, state: &mut ListState) {
        if let Some(matches) = self.matches.take()
            && let Some(&row) = matches.get(state.cursor())
        {
            state.select(row, self.total);
        }
        self.typing = false;
        self.query.clear();
        self.matched.clear();
    }

    /// A key typed into the query; the list is narrowed again if it changed.
    pub fn handle<T: ListRow>(
        &mut self,
        chord: KeyChord,
        rows: &[T],
        state: &mut ListState,
    ) -> Edit {
        let edit = self.query.handle(chord);
        self.refresh(edit, rows, state)
    }

    /// A keymap action on the query (`clear_line`, `delete_word`).
    pub fn apply<T: ListRow>(&mut self, action: Action, rows: &[T], state: &mut ListState) -> Edit {
        let edit = self.query.apply(action);
        self.refresh(edit, rows, state)
    }

    /// Pasted text.
    pub fn paste<T: ListRow>(&mut self, text: &str, rows: &[T], state: &mut ListState) -> Edit {
        let edit = self.query.paste(text);
        self.refresh(edit, rows, state)
    }

    fn refresh<T: ListRow>(&mut self, edit: Edit, rows: &[T], state: &mut ListState) -> Edit {
        if edit == Edit::Changed {
            self.search(rows);
            state.home();
        }
        edit
    }

    /// The row under the cursor: an index into the rows, whether narrowed or not.
    #[must_use]
    pub fn row_at(&self, state: &ListState) -> Option<usize> {
        match &self.matches {
            Some(matches) => matches.get(state.cursor()).copied(),
            None => Some(state.cursor()),
        }
    }

    /// Matches the rows again after they changed underneath. Indices into the old rows mean
    /// nothing now, so the caller finds the entry that was under the cursor ([`QuickFind::row_at`])
    /// in the new rows by its key, and passes its index as `keep`: the cursor stays on it if it
    /// still matches, else goes to the best match.
    pub fn rows_changed<T: ListRow>(
        &mut self,
        rows: &[T],
        state: &mut ListState,
        keep: Option<usize>,
    ) {
        if self.matches.is_none() {
            state.select(keep.unwrap_or(0), rows.len());
            return;
        }
        self.matched.clear();
        self.search(rows);
        let shown = self.matches().unwrap_or_default();
        let at = keep.and_then(|row| shown.iter().position(|&match_row| match_row == row));
        state.select(at.unwrap_or(0), shown.len());
    }

    /// Narrows `rows` to the query. A longer query only searches what the shorter one matched,
    /// unless it negates (`!`), which can match more.
    fn search<T: ListRow>(&mut self, rows: &[T]) {
        let query = self.query.value().to_owned();
        let narrower = !self.matched.is_empty()
            && query.starts_with(&self.matched)
            && !query.contains('!')
            && self.total == rows.len();
        let candidates: Vec<usize> = match (&self.matches, narrower) {
            (Some(matches), true) => {
                let mut previous = matches.clone();
                previous.sort_unstable();
                previous
            }
            _ => (0..rows.len()).collect(),
        };
        self.pattern
            .reparse(&query, CaseMatching::Smart, Normalization::Smart);
        let mut matcher = self.matcher.borrow_mut();
        let mut buffer = Vec::new();
        let mut scored: Vec<(usize, u32)> = candidates
            .into_iter()
            .filter_map(|row| {
                let text = haystack(rows[row].search_text(), &mut buffer);
                self.pattern
                    .score(text, &mut matcher)
                    .map(|score| (row, score))
            })
            .collect();
        // Stable, so ties keep list order.
        scored.sort_by_key(|&(_, score)| Reverse(score));
        self.matches = Some(scored.into_iter().map(|(row, _)| row).collect());
        self.total = rows.len();
        self.matched = query;
    }

    /// The matched character positions in `text` (graphemes, in order), for highlighting.
    #[must_use]
    pub fn highlights(&self, text: &str) -> Vec<u32> {
        if self.matched.is_empty() {
            return Vec::new();
        }
        let mut buffer = Vec::new();
        let mut indices = Vec::new();
        let _ = self.pattern.indices(
            haystack(text, &mut buffer),
            &mut self.matcher.borrow_mut(),
            &mut indices,
        );
        indices.sort_unstable();
        indices.dedup();
        indices
    }

    /// The query for the pane's border, `/fl▏` while typing and `/fl` once kept; `None` while
    /// closed.
    #[must_use]
    pub fn label(&self) -> Option<String> {
        self.matches.as_ref()?;
        let cursor = if self.typing { "▏" } else { "" };
        Some(format!("/{}{cursor}", self.query.value()))
    }

    /// The pane's status while narrowed: `6 of 318`; `None` while closed.
    #[must_use]
    pub fn count(&self) -> Option<String> {
        let matches = self.matches.as_ref()?;
        Some(format!(
            "{} of {}",
            sap_core::text::fmt_count(matches.len() as u64),
            sap_core::text::fmt_count(self.total as u64)
        ))
    }
}

/// `text` for the matcher: one char per grapheme, so match positions count graphemes.
///
/// `Utf32Str::new` (nucleo-matcher 0.3.1) has a bug: when every grapheme starts with an ASCII
/// character (`e` and a combining accent), it matches the original bytes instead, so positions
/// count bytes.
fn haystack<'a>(text: &'a str, buffer: &'a mut Vec<char>) -> Utf32Str<'a> {
    if text.is_ascii() {
        return Utf32Str::Ascii(text.as_bytes());
    }
    buffer.clear();
    buffer.extend(
        text.graphemes(true)
            .filter_map(|grapheme| grapheme.chars().next()),
    );
    Utf32Str::Unicode(buffer)
}

/// Draws `text` at (`x`, `y`) in `style`, cut with an ellipsis at `right`, with quick-find's
/// matched graphemes at `highlights` (counted from the start of `text`, which starts with the
/// row's search text) in `matched`. A match past the cut isn't shown, and the ellipsis isn't a
/// match.
#[expect(clippy::too_many_arguments, reason = "a cell, a text, and two styles")]
pub fn put_found(
    buf: &mut Buffer,
    x: u16,
    y: u16,
    right: u16,
    text: &str,
    style: Style,
    highlights: &[u32],
    matched: Style,
) {
    let room = usize::from(right.saturating_sub(x));
    if room == 0 || text.is_empty() {
        return;
    }
    if highlights.is_empty() {
        buf.set_stringn(x, y, ellipsize_end(text, room), room, style);
        return;
    }
    let cut = ellipsize_end(text, room);
    let shown: Vec<u32> = if cut == text {
        highlights.to_vec()
    } else {
        let kept = u32::try_from(cut.graphemes(true).count().saturating_sub(1)).unwrap_or(u32::MAX);
        highlights.iter().copied().filter(|&at| at < kept).collect()
    };
    let line = highlighted(&cut, &shown, style, matched);
    buf.set_line(x, y, &line, right.saturating_sub(x));
}

/// `text` as a line with the graphemes at `highlights` (sorted) in `matched`, patched over
/// `base`.
#[must_use]
pub fn highlighted<'a>(text: &'a str, highlights: &[u32], base: Style, matched: Style) -> Line<'a> {
    let lit = base.patch(matched);
    let mut spans: Vec<Span<'a>> = Vec::new();
    let mut start = 0;
    let mut current = false;
    for (index, (offset, _)) in text.grapheme_indices(true).enumerate() {
        let on = u32::try_from(index).is_ok_and(|index| highlights.binary_search(&index).is_ok());
        if on != current {
            if offset > start {
                spans.push(Span::styled(
                    &text[start..offset],
                    if current { lit } else { base },
                ));
            }
            start = offset;
            current = on;
        }
    }
    if start < text.len() || spans.is_empty() {
        spans.push(Span::styled(
            &text[start..],
            if current { lit } else { base },
        ));
    }
    Line::from(spans)
}
