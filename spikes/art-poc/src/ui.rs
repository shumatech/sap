// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The spike's layouts: the 4- and 8-line player, the album list, and the status and help lines.

use std::cell::RefCell;

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Paragraph, Widget};
use ratatui_image::FontSize;
use ratatui_image::Image;

use crate::cache::{Art, ArtCache, Key, Lookup};
use crate::caps::{ArtMode, art_cols};
use crate::library::Album;

const ACCENT: Color = Color::Cyan;
const DIM: Style = Style::new().add_modifier(Modifier::DIM);

/// Lines per album entry in the list.
pub(crate) const ENTRY_ROWS: u16 = 3;

/// The player's two layouts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlayerLayout {
    Compact,
    Expanded,
}

impl PlayerLayout {
    pub(crate) fn rows(self) -> u16 {
        match self {
            Self::Compact => 4,
            Self::Expanded => 8,
        }
    }

    pub(crate) fn toggle(self) -> Self {
        match self {
            Self::Compact => Self::Expanded,
            Self::Expanded => Self::Compact,
        }
    }
}

/// Where artwork comes from while drawing one frame. Records the keys it wanted, so the misses
/// can be requested once the frame is out.
pub(crate) struct ArtSource<'a> {
    pub(crate) cache: &'a ArtCache,
    pub(crate) mode: ArtMode,
    pub(crate) font: FontSize,
    pub(crate) wanted: RefCell<Vec<Key>>,
}

impl<'a> ArtSource<'a> {
    pub(crate) fn new(cache: &'a ArtCache, mode: ArtMode, font: FontSize) -> Self {
        Self {
            cache,
            mode,
            font,
            wanted: RefCell::new(Vec::new()),
        }
    }

    /// The width of square artwork `rows` tall.
    pub(crate) fn cols(&self, rows: u16) -> u16 {
        art_cols(rows, self.font)
    }

    /// Draws album `album`'s art into `area`, which must be `cols(rows)` × `rows`.
    fn draw(&self, frame: &mut Frame<'_>, area: Rect, album: usize) {
        if self.mode == ArtMode::Ascii {
            frame.render_widget(AsciiArt, area);
            return;
        }
        let key = Key {
            album,
            cols: area.width,
            rows: area.height,
            mode: self.mode,
        };
        match self.cache.lookup(key) {
            Lookup::Ready(Art::Image(protocol)) => frame.render_widget(Image::new(protocol), area),
            Lookup::Ready(Art::Text(cells)) => frame.render_widget(cells, area),
            Lookup::Pending => {
                self.wanted.borrow_mut().push(key);
                frame.render_widget(Pending, area);
            }
            Lookup::Failed => frame.render_widget(AsciiArt, area),
        }
    }
}

/// sap's text placeholder: a rounded frame with a note in it.
struct AsciiArt;

impl Widget for AsciiArt {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width < 2 || area.height < 2 {
            return;
        }
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(DIM);
        let inner = block.inner(area);
        block.render(area, buf);
        if inner.width >= 2 && inner.height >= 1 {
            let note = Rect::new(
                inner.x + (inner.width - 2) / 2,
                inner.y + inner.height.saturating_sub(1) / 2,
                2,
                1,
            );
            Line::from("♪♫").style(DIM).render(note, buf);
        }
    }
}

/// Shown until the worker delivers.
struct Pending;

impl Widget for Pending {
    fn render(self, area: Rect, buf: &mut Buffer) {
        for y in area.top()..area.bottom() {
            for x in area.left()..area.right() {
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.set_symbol("░").set_style(DIM);
                }
            }
        }
    }
}

/// What the player shows.
pub(crate) struct NowPlaying<'a> {
    pub(crate) album: &'a Album,
    pub(crate) index: usize,
    pub(crate) count: usize,
    pub(crate) elapsed: u64,
    pub(crate) duration: u64,
}

/// The player: art on the left, details on the right.
pub(crate) fn player(
    frame: &mut Frame<'_>,
    area: Rect,
    art: &ArtSource<'_>,
    layout: PlayerLayout,
    playing: &NowPlaying<'_>,
) {
    let rows = layout.rows().min(area.height);
    if rows == 0 {
        return;
    }
    let cols = art.cols(rows);
    let text_area = if area.width >= cols + 20 {
        art.draw(
            frame,
            Rect::new(area.x + 1, area.y, cols, rows),
            playing.index,
        );
        Rect::new(
            area.x + cols + 3,
            area.y,
            area.width - cols - 3,
            area.height,
        )
    } else {
        area
    };
    let lines = match layout {
        PlayerLayout::Compact => compact_lines(playing, text_area.width),
        PlayerLayout::Expanded => expanded_lines(playing, text_area.width),
    };
    frame.render_widget(Paragraph::new(lines), text_area);
}

fn title(playing: &NowPlaying<'_>) -> Span<'static> {
    Span::styled(
        format!("Track {} of {}", playing.index + 1, playing.album.title),
        Style::new().fg(ACCENT).bold(),
    )
}

fn compact_lines(playing: &NowPlaying<'_>, width: u16) -> Vec<Line<'static>> {
    let status = format!("▶  {}/{}   vol 70%", playing.index + 1, playing.count);
    vec![
        spread(vec![title(playing)], &status, width),
        Line::from(format!(
            "{}  ·  {}",
            playing.album.artist, playing.album.title
        )),
        Line::from(format!(
            "Track {}  ·  1980  ·  Rock  ·  AAC/256",
            playing.index + 1
        )),
        progress(playing.elapsed, playing.duration, width),
    ]
}

fn expanded_lines(playing: &NowPlaying<'_>, width: u16) -> Vec<Line<'static>> {
    let label = |name: &str| Span::styled(format!("{name:<8}"), DIM);
    let status = [
        "▶ Playing".to_owned(),
        format!("{} of {}", playing.index + 1, playing.count),
        "⟳ Repeat all".to_owned(),
        "vol 70%".to_owned(),
    ];
    let mut lines = vec![
        spread(vec![title(playing)], &status[0], width),
        spread(
            vec![Span::raw(playing.album.artist.clone())],
            &status[1],
            width,
        ),
        spread(
            vec![Span::raw(playing.album.title.clone())],
            &status[2],
            width,
        ),
        spread(
            vec![
                label("Track"),
                Span::raw(format!("{} of 12", playing.index + 1)),
            ],
            &status[3],
            width,
        ),
        Line::from(vec![label("Year"), Span::raw("1980")]),
        Line::from(vec![label("Genre"), Span::raw("Rock")]),
        Line::from(vec![
            label("Format"),
            Span::raw("AAC-LC · 256 kbps · 48 kHz · Stereo"),
        ]),
    ];
    lines.push(progress(playing.elapsed, playing.duration, width));
    lines
}

/// `left` on the left and `right` flush right, if there's room.
fn spread(mut left: Vec<Span<'static>>, right: &str, width: u16) -> Line<'static> {
    let used: usize = left.iter().map(Span::width).sum();
    let right_width = right.chars().count();
    if used + right_width + 2 <= usize::from(width) {
        left.push(Span::raw(
            " ".repeat(usize::from(width) - used - right_width),
        ));
        left.push(Span::raw(right.to_owned()));
    }
    Line::from(left)
}

fn clock(seconds: u64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn progress(elapsed: u64, duration: u64, width: u16) -> Line<'static> {
    let left = clock(elapsed);
    let right = clock(duration);
    let bar = usize::from(width).saturating_sub(left.len() + right.len() + 2);
    if bar < 3 {
        return Line::from(format!("{left} / {right}"));
    }
    let filled = (bar as u64 * elapsed / duration.max(1)) as usize;
    let filled = filled.min(bar - 1);
    Line::from(vec![
        Span::raw(format!("{left} ")),
        Span::styled("━".repeat(filled), Style::new().fg(ACCENT)),
        Span::styled("●", Style::new().bold()),
        Span::styled("·".repeat(bar - filled - 1), DIM),
        Span::raw(format!(" {right}")),
    ])
}

/// How many whole entries fit in a list of this height (inside its border).
pub(crate) fn visible_entries(height: u16) -> usize {
    usize::from(height.saturating_sub(2) / ENTRY_ROWS)
}

/// The album list, 3 lines per entry, starting at entry `offset`.
pub(crate) fn album_list(
    frame: &mut Frame<'_>,
    area: Rect,
    art: &ArtSource<'_>,
    albums: &[Album],
    selected: usize,
    offset: usize,
) {
    let block = Block::bordered().title(format!(" Albums ({}) ", albums.len()));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let cols = art.cols(ENTRY_ROWS);
    let visible = visible_entries(area.height);
    for (row, (index, album)) in albums
        .iter()
        .enumerate()
        .skip(offset)
        .take(visible)
        .enumerate()
    {
        let y = inner.y + row as u16 * ENTRY_ROWS;
        let entry = Rect::new(inner.x, y, inner.width, ENTRY_ROWS);
        let is_selected = index == selected;
        if is_selected {
            frame.render_widget(Paragraph::new("▸"), Rect::new(entry.x, y, 1, 1));
        }
        let text_x = if entry.width > cols + 12 {
            art.draw(frame, Rect::new(entry.x + 1, y, cols, ENTRY_ROWS), index);
            entry.x + cols + 2
        } else {
            entry.x + 1
        };
        let title_style = if is_selected {
            Style::new().fg(ACCENT).bold()
        } else {
            Style::new()
        };
        let lines = vec![
            Line::styled(album.title.clone(), title_style),
            Line::from(album.artist.clone()),
            Line::styled(format!("{} tracks · {}", index % 12 + 3, "1980"), DIM),
        ];
        let width = entry.right().saturating_sub(text_x);
        frame.render_widget(
            Paragraph::new(lines),
            Rect::new(text_x, y, width, ENTRY_ROWS),
        );
    }
}

/// A dim one-line bar.
pub(crate) fn bar(frame: &mut Frame<'_>, area: Rect, text: &str) {
    frame.render_widget(Paragraph::new(text.to_owned()).style(DIM), area);
}

/// The full-screen layout: status, list, player, help.
pub(crate) fn split_full_screen(area: Rect, layout: PlayerLayout) -> [Rect; 4] {
    Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(layout.rows()),
        Constraint::Length(1),
    ])
    .areas(area)
}

/// The inline layout: player, help.
pub(crate) fn split_inline(area: Rect, layout: PlayerLayout) -> [Rect; 2] {
    Layout::vertical([Constraint::Length(layout.rows()), Constraint::Length(1)]).areas(area)
}
