// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! File info (DESIGN.md §3.6c): what a file holds, read from the file, after the General section
//! `mediainfo` prints, with its embedded cover at the expanded player's size. It only shows.
//!
//! ```text
//! ┏ File info ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
//! ┃ ~/Music/Oingo Boingo/Boi-Ngo/01 Home Again.m4a                             ┃
//! ┃                                                                            ┃
//! ┃ ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   Format      MPEG-4 · Apple audio with iTunes info        ┃
//! ┃ ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   Audio       AAC-LC · 266 kbps · 48 kHz · Stereo          ┃
//! ┃ ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   …                                                        ┃
//! ┃                    ↑↓ scroll   Esc close                         ▼ 19 more ┃
//! ┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
//! ```
//!
//! The cover stays at the top left while the rows scroll beside it.

mod rows;

use std::path::PathBuf;

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use sap_core::model::{ArtKey, FileInfo, Locator};
use sap_core::text::{ellipsize_end, width, wrap};

use self::rows::{Row, rows};
use super::tilde;
use crate::component::{Component, Handled, ViewCommand, ViewCtx};
use crate::keymap::{Action, KeyContext};
use crate::mouse::{Mouse, MouseKind};
use crate::screen::key_label_in;
use crate::theme::StyleKey;
use crate::widgets::{OverlayFrame, PlayerLayout, centered};

/// The widest the box gets, frame included.
const MAX_WIDTH: u16 = 100;

/// The narrowest the box gets, frame included, when there's room.
const MIN_WIDTH: u16 = 50;

/// The widest the label column gets; a longer label (an item's key) gets a line of its own.
const MAX_LABEL: usize = 16;

/// Columns between a label and its value.
const LABEL_GAP: usize = 2;

/// Columns between the cover and the rows.
const ART_GAP: u16 = 3;

/// Below this many columns inside the box, the cover is left out.
const ART_MIN_INNER: u16 = 58;

/// What a changed file's footer says.
const STALE: &str = "Changed since the last scan: the Library shows older tags. Rescan to update.";

/// What the dialog shows.
#[derive(Debug, Clone)]
enum State {
    /// The file is being read.
    Reading,
    /// What it holds, and whether it changed since the last scan.
    Ready { info: Box<FileInfo>, stale: bool },
    /// Why it couldn't be read.
    Failed(String),
}

/// One line of the body: a label column and a value.
#[derive(Debug, Clone)]
struct Line {
    label: String,
    label_style: StyleKey,
    value: String,
    value_style: StyleKey,
}

impl Line {
    fn value(value: String, style: StyleKey) -> Self {
        Self {
            label: String::new(),
            label_style: StyleKey::TextDim,
            value,
            value_style: style,
        }
    }
}

/// File info for one file, scrolled by lines.
#[derive(Debug, Clone)]
pub struct FileInfoDialog {
    locator: Locator,
    home: PathBuf,
    state: State,
    /// The first body line in view.
    scroll: usize,
    /// How many body lines the last draw showed, for paging.
    page: usize,
    /// How many body lines there were at the last draw.
    lines: usize,
    closed: bool,
}

impl FileInfoDialog {
    /// The dialog for the file at `locator` while it's read, `home` shown as `~` in its path.
    #[must_use]
    pub fn new(locator: Locator, home: PathBuf) -> Self {
        Self {
            locator,
            home,
            state: State::Reading,
            scroll: 0,
            page: 0,
            lines: 0,
            closed: false,
        }
    }

    /// The file it shows.
    #[must_use]
    pub const fn locator(&self) -> &Locator {
        &self.locator
    }

    /// Fills it in: what the file holds and whether it changed since the last scan, or why it
    /// couldn't be read.
    pub fn show(&mut self, read: Result<Box<FileInfo>, String>, stale: bool) {
        self.state = match read {
            Ok(info) => State::Ready { info, stale },
            Err(why) => State::Failed(why),
        };
        self.scroll = 0;
    }

    /// Fills it in from [`ViewCommand::FileInfo`] when that's about its file; another file's
    /// result (one asked for before) is dropped.
    pub fn answer(&mut self, command: ViewCommand) {
        if let ViewCommand::FileInfo {
            locator,
            read,
            stale,
        } = command
            && locator == self.locator
        {
            self.show(read, stale);
        }
    }

    /// Whether `Esc` or `I` closed it.
    #[must_use]
    pub const fn is_closed(&self) -> bool {
        self.closed
    }

    /// The furthest it scrolls: the last line at the bottom.
    const fn max_scroll(&self) -> usize {
        self.lines.saturating_sub(self.page)
    }

    /// The path, `~` for home.
    fn path(&self) -> String {
        self.locator
            .as_path()
            .map_or_else(|| self.locator.to_string(), |path| tilde(path, &self.home))
    }

    /// The cover's key and width, when it's drawn: the file has a picture and artwork shows as
    /// pictures.
    fn cover(&self, ctx: &ViewCtx<'_>) -> Option<(ArtKey, u16)> {
        let State::Ready { info, .. } = &self.state else {
            return None;
        };
        let painter = ctx.art.filter(|painter| painter.shows_pictures())?;
        (!info.pictures.is_empty()).then(|| {
            (
                ArtKey::Embedded(self.locator.clone()),
                painter.cols(PlayerLayout::Expanded.rows()),
            )
        })
    }

    /// The body's lines, `columns` wide, labels `label` wide.
    fn body(&self, rows: &[Row], label: usize, columns: usize) -> Vec<Line> {
        match &self.state {
            State::Reading => vec![Line::value("Reading…".to_owned(), StyleKey::TextDim)],
            State::Failed(why) => wrap(why, columns)
                .into_iter()
                .map(|line| Line::value(line, StyleKey::TextError))
                .collect(),
            State::Ready { .. } => lay_out(rows, label, columns),
        }
    }

    /// The keys line: `↑↓ scroll   Esc close`.
    fn keys(ctx: &ViewCtx<'_>) -> String {
        let label = |action| key_label_in(ctx, KeyContext::FileInfo, action);
        format!(
            "{}{} scroll   {} close",
            label(Action::Up),
            label(Action::Down),
            label(Action::Back)
        )
    }
}

/// The lines for `rows`: a label column `label` wide, then the value wrapped in what's left of
/// `columns`. A label wider than its column gets a line of its own, its value under it.
fn lay_out(rows: &[Row], label: usize, columns: usize) -> Vec<Line> {
    let value_columns = columns.saturating_sub(label + LABEL_GAP).max(1);
    let mut lines = Vec::new();
    for row in rows {
        match row {
            Row::Blank => lines.push(Line::value(String::new(), StyleKey::Text)),
            Row::Heading(heading) => lines.push(Line {
                label: (*heading).to_owned(),
                label_style: StyleKey::ListHeading,
                value: String::new(),
                value_style: StyleKey::Text,
            }),
            Row::Field { label: name, value } => {
                let mut name = Some(name.clone());
                if name.as_deref().is_some_and(|name| width(name) > label) {
                    lines.push(Line {
                        label: ellipsize_end(name.as_deref().unwrap_or_default(), columns)
                            .into_owned(),
                        label_style: StyleKey::TextDim,
                        value: String::new(),
                        value_style: StyleKey::Text,
                    });
                    name = None;
                }
                for value in wrap(value, value_columns) {
                    lines.push(Line {
                        label: name.take().unwrap_or_default(),
                        label_style: StyleKey::TextDim,
                        value,
                        value_style: StyleKey::Text,
                    });
                }
            }
        }
    }
    lines
}

impl Component for FileInfoDialog {
    fn context(&self) -> KeyContext {
        KeyContext::FileInfo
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
            Action::Back | Action::FileInfo => {
                self.closed = true;
                return Handled::Consumed;
            }
            // Global keys still work: playing, the volume.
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

    /// Draws the box over `area` (the manager area), as wide as its rows need up to
    /// [`MAX_WIDTH`], and as tall as they are up to the area.
    fn render(&mut self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        let Some(layout) = self.layout(area, ctx) else {
            return;
        };
        let wanted =
            layout.header() + layout.body.len().max(layout.art_rows()) + 1 + layout.footer() + 2;
        let height = u16::try_from(wanted)
            .unwrap_or(u16::MAX)
            .min(area.height.saturating_sub(2));
        let outer = centered(area, layout.inner_width + 2, height);
        frame.render_widget(&OverlayFrame::new("File info", ctx.theme), outer);
        let inner = OverlayFrame::inner(outer);
        let header = u16::try_from(layout.header()).unwrap_or(u16::MAX);
        let footer = u16::try_from(layout.footer()).unwrap_or(u16::MAX);
        if inner.height <= footer + header {
            return;
        }
        let body = Rect {
            x: inner.x + 1,
            y: inner.y + header,
            width: layout.inner_width - 2,
            height: inner.height - header - footer - 1,
        };
        self.page = usize::from(body.height);
        self.lines = layout.body.len();
        self.scroll = self.scroll.min(self.max_scroll());

        let buf = frame.buffer_mut();
        let text = ctx.theme.style(StyleKey::Text);
        for (line, y) in layout.path.iter().zip(inner.y..inner.y + header - 1) {
            buf.set_stringn(inner.x + 1, y, line, usize::from(body.width), text);
        }
        self.draw_body(&layout, body, buf, ctx);
        let mut y = inner.bottom() - footer;
        for line in &layout.stale {
            buf.set_stringn(inner.x + 1, y, line, usize::from(body.width), text);
            y += 1;
        }
        self.draw_keys(
            Rect {
                y,
                height: 1,
                ..inner
            },
            buf,
            ctx,
        );
    }
}

/// Where everything goes, worked out before drawing.
struct Layout {
    /// The box's width inside its frame.
    inner_width: u16,
    /// The cover's key and width, when it's drawn.
    cover: Option<(ArtKey, u16)>,
    /// The cover's width and the gap after it, or nothing.
    art_columns: u16,
    /// The label column's width, nothing for no labels.
    label: usize,
    /// The path's lines.
    path: Vec<String>,
    /// The body's lines.
    body: Vec<Line>,
    /// The changed-since-the-scan lines.
    stale: Vec<String>,
}

impl Layout {
    /// The path's rows and the gap under them.
    const fn header(&self) -> usize {
        self.path.len() + 1
    }

    /// The stale lines' rows and the keys'.
    const fn footer(&self) -> usize {
        self.stale.len() + 1
    }

    /// The rows the cover takes, if it's drawn.
    fn art_rows(&self) -> usize {
        self.cover
            .as_ref()
            .map_or(0, |_| usize::from(PlayerLayout::Expanded.rows()))
    }
}

impl FileInfoDialog {
    /// The box's layout in `area`: as wide as the rows need, the cover left out when there's
    /// no room for it. `None` when nothing fits.
    fn layout(&self, area: Rect, ctx: &ViewCtx<'_>) -> Option<Layout> {
        let rows = match &self.state {
            State::Ready { info, .. } => rows(info, ctx.wall),
            State::Reading | State::Failed(_) => Vec::new(),
        };
        let widest_inner = area
            .width
            .saturating_sub(4)
            .min(MAX_WIDTH)
            .saturating_sub(2);
        let cover = self.cover(ctx).filter(|_| widest_inner >= ART_MIN_INNER);
        let art_columns = cover.as_ref().map_or(0, |(_, columns)| columns + ART_GAP);
        let label = rows
            .iter()
            .filter_map(|row| match row {
                Row::Field { label, .. } => Some(width(label)),
                Row::Heading(heading) => Some(width(heading)),
                Row::Blank => None,
            })
            .filter(|&columns| columns <= MAX_LABEL)
            .max()
            .unwrap_or(0);
        let widest_value = match &self.state {
            State::Ready { .. } => rows
                .iter()
                .map(|row| match row {
                    Row::Field { value, .. } => width(value),
                    Row::Blank | Row::Heading(_) => 0,
                })
                .max()
                .unwrap_or(0),
            State::Reading => width("Reading…"),
            State::Failed(why) => width(why),
        };
        let label_columns = if label == 0 { 0 } else { label + LABEL_GAP };
        let path = self.path();
        let needed = width(&path).max(usize::from(art_columns) + label_columns + widest_value) + 2;
        let inner_width = u16::try_from(needed)
            .unwrap_or(u16::MAX)
            .clamp(MIN_WIDTH.saturating_sub(2).min(widest_inner), widest_inner);
        if inner_width < 4 {
            return None;
        }
        // A column of margin each side.
        let columns = usize::from(inner_width - 2);
        let stale = matches!(self.state, State::Ready { stale: true, .. });
        Some(Layout {
            inner_width,
            art_columns,
            label,
            body: self.body(
                &rows,
                label,
                columns - usize::from(art_columns).min(columns),
            ),
            path: wrap(&path, columns),
            stale: if stale {
                wrap(STALE, columns)
            } else {
                Vec::new()
            },
            cover,
        })
    }

    /// The cover at the top left of `area`, the lines in view beside it.
    fn draw_body(&self, layout: &Layout, area: Rect, buf: &mut Buffer, ctx: &ViewCtx<'_>) {
        // A box too short for the whole cover leaves it out: it's drawn at one size.
        let art_height = PlayerLayout::Expanded.rows();
        if let (Some((key, art_width)), Some(painter)) = (&layout.cover, ctx.art)
            && area.height >= art_height
        {
            let art = Rect {
                width: *art_width,
                height: art_height,
                ..area
            };
            painter.draw(art, buf, key);
        }
        let text_x = area.x + layout.art_columns;
        let text_columns = usize::from(area.width.saturating_sub(layout.art_columns));
        // Reading and failing have no labels, so no label column.
        let label_columns = if layout.label == 0 {
            0
        } else {
            layout.label + LABEL_GAP
        };
        let value_x = text_x + u16::try_from(label_columns).unwrap_or(0);
        let value_columns = text_columns.saturating_sub(label_columns);
        for (line, y) in layout
            .body
            .iter()
            .skip(self.scroll)
            .zip(area.y..area.bottom())
        {
            let label_style = ctx.theme.style(line.label_style);
            buf.set_stringn(text_x, y, &line.label, text_columns, label_style);
            if !line.value.is_empty() {
                let value_style = ctx.theme.style(line.value_style);
                buf.set_stringn(value_x, y, &line.value, value_columns, value_style);
            }
        }
    }

    /// The keys, centered in `row`, and `▼ N more` at its right when there's more below.
    fn draw_keys(&self, row: Rect, buf: &mut Buffer, ctx: &ViewCtx<'_>) {
        let dim = ctx.theme.style(StyleKey::TextDim);
        let keys = Self::keys(ctx);
        let keys_width = u16::try_from(width(&keys)).unwrap_or(u16::MAX);
        let keys_x = row.x + row.width.saturating_sub(keys_width) / 2;
        buf.set_stringn(keys_x, row.y, &keys, usize::from(row.width), dim);
        let below = self.lines.saturating_sub(self.scroll + self.page);
        if below > 0 {
            let more = format!("▼ {below} more");
            let x = row.right() - 1 - u16::try_from(width(&more)).unwrap_or(0);
            if x > keys_x + keys_width + 1 {
                buf.set_stringn(x, row.y, &more, usize::from(row.width), dim);
            }
        }
    }
}

#[cfg(test)]
mod tests;
