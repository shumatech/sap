// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The queue's rows (DESIGN.md §3.7): a table in one line, or the title and its details in two.
//!
//! ```text
//! one line   ▶ 3  On the Run           Pink Floyd    The Dark Side of the Mo…  1973  3:36
//! narrow     ▶ 3  On the Run                                                         3:36
//!                 Pink Floyd
//! two lines  ▶ 3  On the Run
//!                 Pink Floyd — The Dark Side of the Moon · 1973 · Progressive Rock · …
//! ```
//!
//! Each row starts with a mark: `▶` for the playing entry, `!` for a missing file, `›` for the
//! cursor inside a block selection. The table drops Album as the pane narrows, then Year, and
//! below [`TABLE_MIN_WIDTH`] it's Title and Time with the artist underneath.

use std::borrow::Cow;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use sap_core::queue::QueueEntry;
use sap_core::text::{ellipsize_end, fmt_duration, shown_joined, values_field, width};
use unicode_segmentation::UnicodeSegmentation;

use crate::theme::StyleKey;
use crate::views::LIST_GENRES;
use crate::widgets::{ListRow, RowContext, highlighted};

/// The pane width the table shows Album from.
pub(super) const ALBUM_MIN_WIDTH: u16 = 90;

/// The pane width the table shows Year from.
pub(super) const YEAR_MIN_WIDTH: u16 = 72;

/// The pane width the table shows Artist in a column from; narrower, it goes under the title.
pub(super) const TABLE_MIN_WIDTH: u16 = 60;

/// Columns between columns.
const GAP: u16 = 2;

/// How queue rows look (`v` toggles).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QueueStyle {
    /// A table, one line an entry.
    #[default]
    OneLine,
    /// The title, then its details.
    TwoLine,
}

/// A row's mark, before its number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mark {
    None,
    Playing,
    Missing,
    Cursor,
}

/// Where everything goes in a row, which starts after the list's gutter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Columns {
    style: QueueStyle,
    /// Title and Time, with the artist under the title.
    narrow: bool,
    number: u16,
    title: u16,
    artist: u16,
    album: u16,
    year: bool,
    time: u16,
    /// The row's width: the list may give it more, which stays clear.
    width: u16,
}

impl Columns {
    /// Rows `row_width` wide in a pane `pane_width` wide, for `len` entries whose longest time
    /// is `time` columns.
    pub(super) fn new(
        style: QueueStyle,
        pane_width: u16,
        row_width: u16,
        len: usize,
        time: u16,
    ) -> Self {
        let number = u16::try_from(len.max(1).to_string().len()).unwrap_or(u16::MAX);
        let time = time.max(4);
        let mut columns = Self {
            style,
            narrow: pane_width < TABLE_MIN_WIDTH,
            number,
            title: 0,
            artist: 0,
            album: 0,
            year: false,
            time,
            width: row_width,
        };
        let start = columns.title_x();
        if style == QueueStyle::TwoLine {
            columns.title = row_width.saturating_sub(start);
            return columns;
        }
        if columns.narrow {
            columns.title = row_width.saturating_sub(start + GAP + time);
            return columns;
        }
        let album = pane_width >= ALBUM_MIN_WIDTH;
        columns.year = pane_width >= YEAR_MIN_WIDTH;
        let fixed = start
            + GAP
            + time
            + GAP
            + if album { GAP } else { 0 }
            + if columns.year { 4 + GAP } else { 0 };
        let flex = row_width.saturating_sub(fixed);
        if album {
            columns.artist = flex * 3 / 10;
            columns.album = flex * 3 / 10;
        } else {
            columns.artist = flex * 2 / 5;
        }
        columns.title = flex - columns.artist - columns.album;
        columns
    }

    /// How tall each row is.
    pub(super) const fn height(&self) -> u16 {
        if self.narrow || matches!(self.style, QueueStyle::TwoLine) {
            2
        } else {
            1
        }
    }

    /// Whether there's a header row above the rows.
    pub(super) const fn has_header(&self) -> bool {
        matches!(self.style, QueueStyle::OneLine)
    }

    const fn title_x(&self) -> u16 {
        1 + self.number + GAP
    }

    /// The header row.
    pub(super) fn render_header(&self, area: Rect, buf: &mut Buffer, style: Style) {
        let cells = Cells {
            columns: self,
            area,
            y: area.y,
        };
        cells.number(buf, "#", style);
        cells.text(buf, 0, "Title", self.title, style);
        cells.table(buf, "Artist", "Album", "Year", style, style);
        cells.time(buf, "Time", style);
    }
}

/// Draws a row's cells.
struct Cells<'a> {
    columns: &'a Columns,
    area: Rect,
    y: u16,
}

impl Cells<'_> {
    /// Where the row's cells end.
    fn right(&self) -> u16 {
        self.area
            .right()
            .min(self.area.x.saturating_add(self.columns.width))
    }

    /// `text` at `offset` columns past the title's start, cut to `room`.
    fn text(&self, buf: &mut Buffer, offset: u16, text: &str, room: u16, style: Style) {
        let x = self.area.x + self.columns.title_x() + offset;
        put(buf, x, self.y, self.right(), text, room, style);
    }

    /// The title, with quick-find's matched graphemes at `highlights` in `matched`.
    fn title(
        &self,
        buf: &mut Buffer,
        title: &str,
        style: Style,
        highlights: &[u32],
        matched: Style,
    ) {
        if highlights.is_empty() {
            self.text(buf, 0, title, self.columns.title, style);
            return;
        }
        let x = self.area.x + self.columns.title_x();
        let room = self.columns.title.min(self.right().saturating_sub(x));
        if room == 0 {
            return;
        }
        let cut = ellipsize_end(title, usize::from(room));
        // A match past the cut isn't shown, and the ellipsis isn't a match.
        let shown: Vec<u32> = if cut == title {
            highlights.to_vec()
        } else {
            let kept =
                u32::try_from(cut.graphemes(true).count().saturating_sub(1)).unwrap_or(u32::MAX);
            highlights.iter().copied().filter(|&at| at < kept).collect()
        };
        let line = highlighted(&cut, &shown, style, matched);
        buf.set_line(x, self.y, &line, room);
    }

    fn number(&self, buf: &mut Buffer, number: &str, style: Style) {
        let room = self.columns.number;
        let pad = room.saturating_sub(text_width(number));
        put(
            buf,
            self.area.x + 1 + pad,
            self.y,
            self.right(),
            number,
            room,
            style,
        );
    }

    /// Artist, Album and Year, as the table has room for them.
    fn table(
        &self,
        buf: &mut Buffer,
        artist: &str,
        album: &str,
        year: &str,
        style: Style,
        secondary: Style,
    ) {
        let columns = self.columns;
        if columns.narrow {
            return;
        }
        let mut offset = columns.title + GAP;
        self.text(buf, offset, artist, columns.artist, style);
        offset += columns.artist + GAP;
        if columns.album > 0 {
            self.text(buf, offset, album, columns.album, style);
            offset += columns.album + GAP;
        }
        if columns.year {
            self.text(buf, offset, year, 4, secondary);
        }
    }

    /// The time, against the right edge.
    fn time(&self, buf: &mut Buffer, time: &str, style: Style) {
        let width = text_width(time).min(self.columns.time);
        let x = self.right().saturating_sub(width);
        put(buf, x, self.y, self.right(), time, width, style);
    }
}

/// One queue entry.
pub(super) struct QueueRow<'a> {
    pub(super) entry: &'a QueueEntry,
    /// Its title, or its file name if it has none: what quick-find matches.
    pub(super) title: Cow<'a, str>,
    /// Its place in the queue, from 1.
    pub(super) number: usize,
    pub(super) mark: Mark,
    pub(super) columns: Columns,
    /// Whether every album's edition is shown (`library.show_editions`).
    pub(super) show_editions: bool,
}

impl QueueRow<'_> {
    /// `Artist — Album · 1973 · Progressive Rock · MP3-VBR/~245 · 3:36`, without what's
    /// missing.
    fn details(&self) -> String {
        let track = &self.entry.track;
        let album = track.shown_album(self.show_editions);
        let artist = track.artist.as_deref().map(shown_joined);
        let credit = match (artist.as_deref(), album.as_deref()) {
            (Some(artist), Some(album)) => Some(format!("{artist} — {album}")),
            (Some(one), None) | (None, Some(one)) => Some(one.to_owned()),
            (None, None) => None,
        };
        [
            credit,
            track.year.map(|year| year.to_string()),
            values_field(&track.genres, LIST_GENRES),
            Some(track.audio.short()),
            track.duration.map(fmt_duration),
        ]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
    }
}

impl ListRow for QueueRow<'_> {
    fn height(&self) -> u16 {
        self.columns.height()
    }

    fn render(&self, area: Rect, buf: &mut Buffer, context: &RowContext<'_>) {
        let theme = context.theme;
        let track = &self.entry.track;
        let (text, secondary) = match self.mark {
            Mark::Playing => (StyleKey::ListPlaying, StyleKey::ListPlaying),
            _ if !self.entry.available => (StyleKey::TextDim, StyleKey::TextDim),
            _ => (StyleKey::Text, StyleKey::ListSecondary),
        };
        let (text, secondary) = (theme.style(text), theme.style(secondary));
        let columns = &self.columns;
        let first = Cells {
            columns,
            area,
            y: area.y,
        };
        let (mark, mark_style) = match self.mark {
            Mark::None => ("", text),
            Mark::Playing => (context.icons.playing, text),
            Mark::Missing => (context.icons.missing, theme.style(StyleKey::TextError)),
            Mark::Cursor => (context.icons.cursor, text),
        };
        put(buf, area.x, area.y, area.right(), mark, 1, mark_style);
        first.number(buf, &self.number.to_string(), secondary);
        first.title(
            buf,
            &self.title,
            text,
            context.highlights,
            theme.style(StyleKey::ListMatch),
        );
        let time = track.duration.map(fmt_duration).unwrap_or_default();
        match columns.style {
            QueueStyle::OneLine => {
                let album = track.shown_album(self.show_editions).unwrap_or_default();
                let year = track.year.map(|year| year.to_string()).unwrap_or_default();
                let artist = track
                    .artist
                    .as_deref()
                    .map(shown_joined)
                    .unwrap_or_default();
                first.table(buf, &artist, &album, &year, text, secondary);
                first.time(buf, &time, secondary);
                if columns.narrow && area.height > 1 {
                    let second = Cells {
                        y: area.y + 1,
                        ..first
                    };
                    second.text(buf, 0, &artist, columns.title, secondary);
                }
            }
            QueueStyle::TwoLine => {
                if area.height > 1 {
                    let second = Cells {
                        y: area.y + 1,
                        ..first
                    };
                    second.text(buf, 0, &self.details(), columns.title, secondary);
                }
            }
        }
    }

    fn search_text(&self) -> &str {
        &self.title
    }
}

fn text_width(text: &str) -> u16 {
    u16::try_from(width(text)).unwrap_or(u16::MAX)
}

/// Draws `text` at (`x`, `y`), cut to `room` columns (and to `right`) with an ellipsis.
fn put(buf: &mut Buffer, x: u16, y: u16, right: u16, text: &str, room: u16, style: Style) {
    let room = room.min(right.saturating_sub(x));
    if room == 0 || text.is_empty() {
        return;
    }
    let text = ellipsize_end(text, usize::from(room));
    buf.set_stringn(x, y, &text, usize::from(room), style);
}
