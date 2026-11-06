// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! A small chafa-like text renderer: each cell becomes the block symbol and the two colours that
//! best match its pixels.
//!
//! Every cell is sampled as a grid of [`GRID_WIDTH`] × [`GRID_HEIGHT`] pixels, which divides evenly
//! into halves, thirds (sextants) and eighths. A symbol is a mask over that grid: its ink takes the
//! foreground colour and the rest takes the background. For a given mask the best colours are the
//! means of the pixels on each side, and the best mask is the one that leaves the least squared
//! error. A mask and its complement match equally well with the colours swapped, so only one of each
//! pair is listed.

use std::sync::OnceLock;

use image::imageops::FilterType;
use image::{DynamicImage, RgbImage};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::widgets::Widget;

/// Samples across one cell.
pub(crate) const GRID_WIDTH: u32 = 8;
/// Samples down one cell: divisible by 2 (halves), 3 (sextants) and 8 (eighths).
pub(crate) const GRID_HEIGHT: u32 = 24;
const SAMPLES: usize = (GRID_WIDTH * GRID_HEIGHT) as usize;

/// Which symbols to choose from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Symbols {
    /// Halves, quadrants and eighth bars, all from Block Elements (U+2580–U+259F), which
    /// terminal fonts have and many terminals draw themselves.
    Blocks,
    /// `Blocks` plus the sextants from Symbols for Legacy Computing (Unicode 13, U+1FB00–U+1FB3B).
    Sextants,
}

/// A symbol's ink as indices into a cell's samples.
struct Mask {
    symbol: char,
    ink: Vec<u8>,
}

impl Mask {
    fn new(symbol: char, ink: impl Fn(u32, u32) -> bool) -> Self {
        let ink = (0..GRID_HEIGHT)
            .flat_map(|y| (0..GRID_WIDTH).map(move |x| (x, y)))
            .filter(|&(x, y)| ink(x, y))
            .map(|(x, y)| (y * GRID_WIDTH + x) as u8)
            .collect();
        Self { symbol, ink }
    }
}

const HALF_WIDTH: u32 = GRID_WIDTH / 2;
const HALF_HEIGHT: u32 = GRID_HEIGHT / 2;

fn block_masks() -> Vec<Mask> {
    let left = |x| x < HALF_WIDTH;
    let top = |y| y < HALF_HEIGHT;
    let mut masks = vec![
        Mask::new('▀', |_, y| top(y)),
        Mask::new('▌', |x, _| left(x)),
        Mask::new('▘', |x, y| left(x) && top(y)),
        Mask::new('▝', |x, y| !left(x) && top(y)),
        Mask::new('▖', |x, y| left(x) && !top(y)),
        Mask::new('▗', |x, y| !left(x) && !top(y)),
        Mask::new('▚', |x, y| left(x) == top(y)),
    ];
    // Eighths. The half (k = 4) is already listed as ▀ and ▌.
    let lower = ['▁', '▂', '▃', '▄', '▅', '▆', '▇'];
    let left_bars = ['▏', '▎', '▍', '▌', '▋', '▊', '▉'];
    for k in (1..8u32).filter(|&k| k != 4) {
        let index = (k - 1) as usize;
        masks.push(Mask::new(lower[index], move |_, y| {
            y >= GRID_HEIGHT - k * GRID_HEIGHT / 8
        }));
        masks.push(Mask::new(left_bars[index], move |x, _| {
            x < k * GRID_WIDTH / 8
        }));
    }
    masks
}

/// The sextant for a pattern: bit `n` is segment `n + 1`, numbered left to right, top to bottom,
/// as in the Unicode names. The empty, full, left-half and right-half patterns have no sextant
/// (they're space, █, ▌ and ▐).
pub(crate) fn sextant(pattern: u8) -> Option<char> {
    if matches!(pattern, 0 | 21 | 42) || pattern >= 63 {
        return None;
    }
    let skipped = u32::from(pattern > 21) + u32::from(pattern > 42);
    char::from_u32(0x1FB00 + u32::from(pattern) - 1 - skipped)
}

fn sextant_masks() -> Vec<Mask> {
    // Patterns below 32 leave out segment 6, so their complements (32 and up) aren't listed.
    (1..32u8)
        .filter_map(|pattern| {
            let symbol = sextant(pattern)?;
            Some(Mask::new(symbol, move |x, y| {
                let segment = (y / (GRID_HEIGHT / 3)) * 2 + x / HALF_WIDTH;
                pattern & (1 << segment) != 0
            }))
        })
        .collect()
}

fn masks(symbols: Symbols) -> &'static [Mask] {
    static BLOCKS: OnceLock<Vec<Mask>> = OnceLock::new();
    static SEXTANTS: OnceLock<Vec<Mask>> = OnceLock::new();
    match symbols {
        Symbols::Blocks => BLOCKS.get_or_init(block_masks),
        Symbols::Sextants => SEXTANTS.get_or_init(|| {
            let mut masks = block_masks();
            masks.extend(sextant_masks());
            masks
        }),
    }
}

/// One terminal cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cell {
    pub(crate) symbol: char,
    pub(crate) fg: [u8; 3],
    pub(crate) bg: [u8; 3],
}

/// An image as cells, row by row.
#[derive(Debug, Clone)]
pub(crate) struct Cells {
    cols: u16,
    rows: u16,
    grid: Vec<Cell>,
}

impl Cells {
    pub(crate) fn get(&self, col: u16, row: u16) -> Option<&Cell> {
        if col >= self.cols || row >= self.rows {
            return None;
        }
        self.grid
            .get(usize::from(row) * usize::from(self.cols) + usize::from(col))
    }
}

/// Resizes `image` to the sample grid of `cols` × `rows` cells.
pub(crate) fn sample(image: &DynamicImage, cols: u16, rows: u16) -> RgbImage {
    image
        .resize_exact(
            u32::from(cols) * GRID_WIDTH,
            u32::from(rows) * GRID_HEIGHT,
            FilterType::Triangle,
        )
        .to_rgb8()
}

/// Picks every cell's symbol and colours from a sampled image (see [`sample`]).
pub(crate) fn render(grid: &RgbImage, symbols: Symbols) -> Cells {
    let cols = grid.width() / GRID_WIDTH;
    let rows = grid.height() / GRID_HEIGHT;
    let masks = masks(symbols);
    let mut cells = Vec::with_capacity((cols * rows) as usize);
    let mut pixels = [[0u32; 3]; SAMPLES];
    for row in 0..rows {
        for col in 0..cols {
            let mut total = [0u32; 3];
            for y in 0..GRID_HEIGHT {
                for x in 0..GRID_WIDTH {
                    let pixel = grid
                        .get_pixel(col * GRID_WIDTH + x, row * GRID_HEIGHT + y)
                        .0;
                    let sample = [
                        u32::from(pixel[0]),
                        u32::from(pixel[1]),
                        u32::from(pixel[2]),
                    ];
                    pixels[(y * GRID_WIDTH + x) as usize] = sample;
                    add(&mut total, sample);
                }
            }
            cells.push(best_cell(&pixels, total, masks));
        }
    }
    Cells {
        cols: cols as u16,
        rows: rows as u16,
        grid: cells,
    }
}

fn add(sum: &mut [u32; 3], value: [u32; 3]) {
    for (sum, value) in sum.iter_mut().zip(value) {
        *sum += value;
    }
}

/// `Σ sum²/n`, the part of a side's squared error that depends on the mask: the error is
/// `Σ pixel² − sum²/n`, and `Σ pixel²` is the same for every mask.
fn explained(sum: [u32; 3], n: usize) -> f64 {
    sum.iter()
        .map(|&channel| f64::from(channel).powi(2))
        .sum::<f64>()
        / n as f64
}

fn mean(sum: [u32; 3], n: usize) -> [u8; 3] {
    let n = n as u32;
    sum.map(|channel| ((channel + n / 2) / n) as u8)
}

fn best_cell(pixels: &[[u32; 3]; SAMPLES], total: [u32; 3], masks: &[Mask]) -> Cell {
    let flat = mean(total, SAMPLES);
    let mut best = Cell {
        symbol: ' ',
        fg: flat,
        bg: flat,
    };
    let mut best_score = explained(total, SAMPLES);
    for mask in masks {
        let mut ink = [0u32; 3];
        for &index in &mask.ink {
            add(&mut ink, pixels[usize::from(index)]);
        }
        let paper = [total[0] - ink[0], total[1] - ink[1], total[2] - ink[2]];
        let inked = mask.ink.len();
        let score = explained(ink, inked) + explained(paper, SAMPLES - inked);
        // A tiny margin keeps flat cells as spaces instead of rounding noise into symbols.
        if score > best_score * (1.0 + 1e-9) {
            best_score = score;
            best = Cell {
                symbol: mask.symbol,
                fg: mean(ink, inked),
                bg: mean(paper, SAMPLES - inked),
            };
        }
    }
    best
}

impl Widget for &Cells {
    fn render(self, area: Rect, buf: &mut Buffer) {
        for row in 0..self.rows.min(area.height) {
            for col in 0..self.cols.min(area.width) {
                let (Some(cell), Some(target)) = (
                    self.get(col, row),
                    buf.cell_mut((area.x + col, area.y + row)),
                ) else {
                    continue;
                };
                let [r, g, b] = cell.fg;
                let [br, bg, bb] = cell.bg;
                target
                    .set_char(cell.symbol)
                    .set_fg(Color::Rgb(r, g, b))
                    .set_bg(Color::Rgb(br, bg, bb));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use image::{ImageBuffer, Rgb};

    use super::*;

    const RED: [u8; 3] = [200, 20, 20];
    const BLUE: [u8; 3] = [20, 20, 200];

    /// One cell, red where `ink` says and blue elsewhere.
    fn cell(symbols: Symbols, ink: impl Fn(u32, u32) -> bool) -> Cell {
        let grid: RgbImage = ImageBuffer::from_fn(GRID_WIDTH, GRID_HEIGHT, |x, y| {
            Rgb(if ink(x, y) { RED } else { BLUE })
        });
        *render(&grid, symbols).get(0, 0).unwrap()
    }

    /// Whether `found` draws red where `ink` is, either directly or as its complement.
    fn draws(found: Cell, symbol: char, ink_is_red: bool) {
        assert_eq!(found.symbol, symbol, "{found:?}");
        let (fg, bg) = if ink_is_red { (RED, BLUE) } else { (BLUE, RED) };
        assert_eq!((found.fg, found.bg), (fg, bg));
    }

    #[test]
    fn a_flat_cell_is_a_space() {
        let found = cell(Symbols::Sextants, |_, _| false);
        assert_eq!(found.symbol, ' ');
        assert_eq!(found.bg, BLUE);
    }

    #[test]
    fn halves_and_quadrants_match_exactly() {
        draws(cell(Symbols::Blocks, |_, y| y < 12), '▀', true);
        draws(cell(Symbols::Blocks, |_, y| y >= 12), '▀', false);
        draws(cell(Symbols::Blocks, |x, _| x >= 4), '▌', false);
        draws(cell(Symbols::Blocks, |x, y| x < 4 && y >= 12), '▖', true);
        draws(
            cell(Symbols::Blocks, |x, y| (x < 4) != (y < 12)),
            '▚',
            false,
        );
    }

    #[test]
    fn eighths_match_exactly() {
        draws(cell(Symbols::Blocks, |x, _| x < 3), '▍', true);
        draws(cell(Symbols::Blocks, |_, y| y >= 21), '▁', true);
        // The upper eighth is the lower seven eighths, inverted.
        draws(cell(Symbols::Blocks, |_, y| y < 3), '▇', false);
    }

    #[test]
    fn sextants_need_the_sextant_set() {
        let upper_left_third = |x: u32, y: u32| x < 4 && y < 8;
        draws(cell(Symbols::Sextants, upper_left_third), '\u{1FB00}', true);
        let approximated = cell(Symbols::Blocks, upper_left_third);
        assert_ne!(approximated.symbol, '\u{1FB00}');
    }

    #[test]
    fn sextants_follow_the_unicode_numbering() {
        assert_eq!(sextant(1), Some('\u{1FB00}')); // SEXTANT-1
        assert_eq!(sextant(20), Some('\u{1FB13}')); // SEXTANT-35
        assert_eq!(sextant(22), Some('\u{1FB14}')); // SEXTANT-235
        assert_eq!(sextant(62), Some('\u{1FB3B}')); // SEXTANT-23456
        assert_eq!(sextant(21), None); // ▌
        assert_eq!(sextant(63), None); // █
        let all: HashSet<_> = (0..64).filter_map(sextant).collect();
        assert_eq!(all.len(), 60);
    }

    #[test]
    fn no_mask_is_empty_full_or_a_repeat() {
        let mut seen = HashSet::new();
        for mask in masks(Symbols::Sextants) {
            assert!(
                !mask.ink.is_empty() && mask.ink.len() < SAMPLES,
                "{}",
                mask.symbol
            );
            let complement: Vec<u8> = (0..SAMPLES as u8)
                .filter(|index| !mask.ink.contains(index))
                .collect();
            assert!(seen.insert(mask.ink.clone()), "{} repeats", mask.symbol);
            assert!(
                !seen.contains(&complement),
                "{} is a complement",
                mask.symbol
            );
        }
        assert_eq!(masks(Symbols::Blocks).len(), 19);
        assert_eq!(masks(Symbols::Sextants).len(), 19 + 30);
    }

    #[test]
    fn renders_a_cover_into_a_buffer() {
        let cover = image::open(crate::library::fixture_covers()[0].cover.clone()).unwrap();
        let cells = render(&sample(&cover, 8, 4), Symbols::Sextants);
        assert!(cells.get(7, 3).is_some() && cells.get(8, 0).is_none());
        let area = Rect::new(0, 0, 10, 5);
        let mut buf = Buffer::empty(area);
        (&cells).render(Rect::new(1, 1, 8, 4), &mut buf);
        assert_eq!(buf[(0, 0)].symbol(), " ");
        assert!(matches!(buf[(1, 1)].bg, Color::Rgb(..)));
        assert!(matches!(buf[(8, 4)].bg, Color::Rgb(..)));
    }
}
