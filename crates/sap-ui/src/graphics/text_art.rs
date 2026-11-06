// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! `blocks` artwork: each cell becomes the block or sextant symbol and the two colors that best
//! match the image there (step 3 findings, question 5).
//!
//! Every cell is sampled as a grid of [`SAMPLE_WIDTH`] × [`SAMPLE_HEIGHT`] pixels, which divides
//! evenly into halves, thirds (sextants) and eighths. A symbol is a mask over that grid: its ink
//! takes the foreground color and the rest takes the background. For a given mask the best colors
//! are the means of the pixels on each side, and the best mask is the one that leaves the least
//! squared error. A mask and its complement match equally well with the colors swapped, so only
//! one of each pair is listed.

use std::sync::OnceLock;

use image::imageops::FilterType;
use image::{DynamicImage, RgbImage};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::widgets::Widget;

/// Samples across one cell.
pub const SAMPLE_WIDTH: u32 = 8;
/// Samples down one cell: divisible by 2 (halves), 3 (sextants) and 8 (eighths).
pub const SAMPLE_HEIGHT: u32 = 24;
const SAMPLES: usize = (SAMPLE_WIDTH * SAMPLE_HEIGHT) as usize;
const HALF_WIDTH: u32 = SAMPLE_WIDTH / 2;
const HALF_HEIGHT: u32 = SAMPLE_HEIGHT / 2;

/// Which symbols to choose from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SymbolSet {
    /// Halves, quadrants and eighth bars, all from Block Elements (U+2580–U+259F), which every
    /// terminal font has.
    Blocks,
    /// `Blocks` plus the sextants from Symbols for Legacy Computing (Unicode 13,
    /// U+1FB00–U+1FB3B). Close to chafa's quality at thumbnail size.
    #[default]
    Sextants,
}

/// A symbol's ink, as indices into a cell's samples.
struct Mask {
    symbol: char,
    ink: Vec<u8>,
}

impl Mask {
    fn new(symbol: char, ink: impl Fn(u32, u32) -> bool) -> Self {
        let ink = (0..SAMPLE_HEIGHT)
            .flat_map(|y| (0..SAMPLE_WIDTH).map(move |x| (x, y)))
            .filter(|&(x, y)| ink(x, y))
            .filter_map(|(x, y)| u8::try_from(y * SAMPLE_WIDTH + x).ok())
            .collect();
        Self { symbol, ink }
    }
}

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
    // Eighths, k/8 of the cell. The half (k = 4) is already listed as ▀ and ▌.
    let lower = [(1, '▁'), (2, '▂'), (3, '▃'), (5, '▅'), (6, '▆'), (7, '▇')];
    let left_bars = [(1, '▏'), (2, '▎'), (3, '▍'), (5, '▋'), (6, '▊'), (7, '▉')];
    for ((k, lower), (_, left_bar)) in lower.into_iter().zip(left_bars) {
        masks.push(Mask::new(lower, move |_, y| {
            y >= SAMPLE_HEIGHT - k * SAMPLE_HEIGHT / 8
        }));
        masks.push(Mask::new(left_bar, move |x, _| x < k * SAMPLE_WIDTH / 8));
    }
    masks
}

/// The sextant for a pattern: bit `n` is segment `n + 1`, numbered left to right and top to bottom
/// as in the Unicode names. The empty, full, left-half and right-half patterns have no sextant
/// (they're space, `█`, `▌` and `▐`).
fn sextant(pattern: u8) -> Option<char> {
    if matches!(pattern, 0 | 21 | 42) || pattern >= 63 {
        return None;
    }
    let skipped = u32::from(pattern > 21) + u32::from(pattern > 42);
    char::from_u32(0x1FB00 + u32::from(pattern) - 1 - skipped)
}

fn sextant_masks() -> Vec<Mask> {
    // Patterns below 32 leave out segment 6, so their complements (32 and up) aren't listed.
    (1..32_u8)
        .filter_map(|pattern| {
            let symbol = sextant(pattern)?;
            Some(Mask::new(symbol, move |x, y| {
                let segment = (y / (SAMPLE_HEIGHT / 3)) * 2 + x / HALF_WIDTH;
                pattern & (1 << segment) != 0
            }))
        })
        .collect()
}

fn masks(symbols: SymbolSet) -> &'static [Mask] {
    static BLOCKS: OnceLock<Vec<Mask>> = OnceLock::new();
    static SEXTANTS: OnceLock<Vec<Mask>> = OnceLock::new();
    match symbols {
        SymbolSet::Blocks => BLOCKS.get_or_init(block_masks),
        SymbolSet::Sextants => SEXTANTS.get_or_init(|| {
            let mut masks = block_masks();
            masks.extend(sextant_masks());
            masks
        }),
    }
}

/// One cell of text art.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextCell {
    /// The symbol.
    pub symbol: char,
    /// The symbol's color.
    pub fg: [u8; 3],
    /// The color around it.
    pub bg: [u8; 3],
}

/// An image drawn as cells. Deterministic, so UI snapshots can include it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextArt {
    cols: u16,
    rows: u16,
    cells: Vec<TextCell>,
}

impl TextArt {
    /// Resizes `image` to the sample grid of `cols` × `rows` cells. This is most of the cost, so
    /// the artwork worker times it separately from [`TextArt::render`].
    #[must_use]
    pub fn sample(image: &DynamicImage, cols: u16, rows: u16) -> RgbImage {
        image
            .resize_exact(
                u32::from(cols) * SAMPLE_WIDTH,
                u32::from(rows) * SAMPLE_HEIGHT,
                FilterType::Triangle,
            )
            .to_rgb8()
    }

    /// Picks every cell's symbol and colors from a sampled image (see [`TextArt::sample`]).
    /// Partial cells at the right and bottom edges are left out.
    #[must_use]
    pub fn render(grid: &RgbImage, symbols: SymbolSet) -> Self {
        let cols = grid.width() / SAMPLE_WIDTH;
        let rows = grid.height() / SAMPLE_HEIGHT;
        let masks = masks(symbols);
        let mut cells = Vec::new();
        let mut pixels = [[0_u32; 3]; SAMPLES];
        for row in 0..rows {
            for col in 0..cols {
                let mut total = [0_u32; 3];
                for (index, pixel) in pixels.iter_mut().enumerate() {
                    let (x, y) = sample_position(index);
                    let rgb = grid
                        .get_pixel(col * SAMPLE_WIDTH + x, row * SAMPLE_HEIGHT + y)
                        .0;
                    *pixel = rgb.map(u32::from);
                    add(&mut total, *pixel);
                }
                cells.push(best_cell(&pixels, total, masks));
            }
        }
        Self {
            cols: u16::try_from(cols).unwrap_or(u16::MAX),
            rows: u16::try_from(rows).unwrap_or(u16::MAX),
            cells,
        }
    }

    /// Samples and renders in one go.
    #[must_use]
    pub fn from_image(image: &DynamicImage, cols: u16, rows: u16, symbols: SymbolSet) -> Self {
        Self::render(&Self::sample(image, cols, rows), symbols)
    }

    /// The width in cells.
    #[must_use]
    pub fn cols(&self) -> u16 {
        self.cols
    }

    /// The height in cells.
    #[must_use]
    pub fn rows(&self) -> u16 {
        self.rows
    }

    /// The cell at a position, if it's inside the art.
    #[must_use]
    pub fn cell(&self, col: u16, row: u16) -> Option<&TextCell> {
        if col >= self.cols || row >= self.rows {
            return None;
        }
        self.cells
            .get(usize::from(row) * usize::from(self.cols) + usize::from(col))
    }
}

fn rgb([red, green, blue]: [u8; 3]) -> Color {
    Color::Rgb(red, green, blue)
}

/// The (x, y) of a sample index within a cell.
fn sample_position(index: usize) -> (u32, u32) {
    let index = u32::try_from(index).unwrap_or(0);
    (index % SAMPLE_WIDTH, index / SAMPLE_WIDTH)
}

fn add(sum: &mut [u32; 3], value: [u32; 3]) {
    for (sum, value) in sum.iter_mut().zip(value) {
        *sum += value;
    }
}

/// `Σ sum²/n`, the part of a side's squared error that depends on the mask. The error is
/// `Σ pixel² − sum²/n`, and `Σ pixel²` is the same for every mask.
fn explained(sum: [u32; 3], count: u32) -> f64 {
    sum.iter()
        .map(|&channel| f64::from(channel).powi(2))
        .sum::<f64>()
        / f64::from(count)
}

fn mean(sum: [u32; 3], count: u32) -> [u8; 3] {
    sum.map(|channel| u8::try_from((channel + count / 2) / count).unwrap_or(u8::MAX))
}

fn best_cell(pixels: &[[u32; 3]; SAMPLES], total: [u32; 3], masks: &[Mask]) -> TextCell {
    const ALL: u32 = SAMPLE_WIDTH * SAMPLE_HEIGHT;
    let flat = mean(total, ALL);
    let mut best = TextCell {
        symbol: ' ',
        fg: flat,
        bg: flat,
    };
    let mut best_score = explained(total, ALL);
    for mask in masks {
        let mut ink = [0_u32; 3];
        for &index in &mask.ink {
            add(&mut ink, pixels[usize::from(index)]);
        }
        let paper = [total[0] - ink[0], total[1] - ink[1], total[2] - ink[2]];
        // Masks have fewer than 256 samples.
        let inked = u32::try_from(mask.ink.len()).unwrap_or(ALL);
        let score = explained(ink, inked) + explained(paper, ALL - inked);
        // A tiny margin keeps flat cells as spaces instead of rounding noise into symbols.
        if score > best_score * (1.0 + 1e-9) {
            best_score = score;
            best = TextCell {
                symbol: mask.symbol,
                fg: mean(ink, inked),
                bg: mean(paper, ALL - inked),
            };
        }
    }
    best
}

impl Widget for &TextArt {
    fn render(self, area: Rect, buf: &mut Buffer) {
        for row in 0..self.rows.min(area.height) {
            for col in 0..self.cols.min(area.width) {
                let (Some(cell), Some(target)) = (
                    self.cell(col, row),
                    buf.cell_mut((area.x + col, area.y + row)),
                ) else {
                    continue;
                };
                target
                    .set_char(cell.symbol)
                    .set_fg(rgb(cell.fg))
                    .set_bg(rgb(cell.bg));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use image::{ImageBuffer, Rgb, RgbImage};

    use super::*;

    const RED: [u8; 3] = [200, 20, 20];
    const BLUE: [u8; 3] = [20, 20, 200];

    /// One cell, red where `ink` says and blue elsewhere.
    fn cell(symbols: SymbolSet, ink: impl Fn(u32, u32) -> bool) -> TextCell {
        let grid: RgbImage = ImageBuffer::from_fn(SAMPLE_WIDTH, SAMPLE_HEIGHT, |x, y| {
            Rgb(if ink(x, y) { RED } else { BLUE })
        });
        *TextArt::render(&grid, symbols).cell(0, 0).unwrap()
    }

    /// Checks the symbol, and that its ink is red (`true`) or blue.
    fn draws(found: TextCell, symbol: char, ink_is_red: bool) {
        assert_eq!(found.symbol, symbol, "{found:?}");
        let colors = if ink_is_red { (RED, BLUE) } else { (BLUE, RED) };
        assert_eq!((found.fg, found.bg), colors);
    }

    #[test]
    fn a_flat_cell_is_a_space() {
        let found = cell(SymbolSet::Sextants, |_, _| false);
        assert_eq!(found.symbol, ' ');
        assert_eq!(found.bg, BLUE);
    }

    #[test]
    fn halves_and_quadrants_match_exactly() {
        draws(cell(SymbolSet::Blocks, |_, y| y < 12), '▀', true);
        draws(cell(SymbolSet::Blocks, |_, y| y >= 12), '▀', false);
        draws(cell(SymbolSet::Blocks, |x, _| x >= 4), '▌', false);
        draws(cell(SymbolSet::Blocks, |x, y| x < 4 && y >= 12), '▖', true);
        draws(
            cell(SymbolSet::Blocks, |x, y| (x < 4) != (y < 12)),
            '▚',
            false,
        );
    }

    #[test]
    fn eighths_match_exactly() {
        draws(cell(SymbolSet::Blocks, |x, _| x < 3), '▍', true);
        draws(cell(SymbolSet::Blocks, |_, y| y >= 21), '▁', true);
        // The upper eighth is the lower seven eighths, inverted.
        draws(cell(SymbolSet::Blocks, |_, y| y < 3), '▇', false);
    }

    #[test]
    fn sextants_need_the_sextant_set() {
        let upper_left_third = |x: u32, y: u32| x < 4 && y < 8;
        draws(
            cell(SymbolSet::Sextants, upper_left_third),
            '\u{1FB00}',
            true,
        );
        assert_ne!(
            cell(SymbolSet::Blocks, upper_left_third).symbol,
            '\u{1FB00}'
        );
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
        for mask in masks(SymbolSet::Sextants) {
            assert!(
                !mask.ink.is_empty() && mask.ink.len() < SAMPLES,
                "{}",
                mask.symbol
            );
            let complement: Vec<u8> = (0..=u8::MAX)
                .take(SAMPLES)
                .filter(|index| !mask.ink.contains(index))
                .collect();
            assert!(seen.insert(mask.ink.clone()), "{} repeats", mask.symbol);
            assert!(
                !seen.contains(&complement),
                "{} is a complement",
                mask.symbol
            );
        }
        assert_eq!(masks(SymbolSet::Blocks).len(), 19);
        assert_eq!(masks(SymbolSet::Sextants).len(), 19 + 30);
    }

    #[test]
    fn renders_an_image_into_a_buffer() {
        // Left half red, right half blue: every cell is a half block or a space.
        let image = DynamicImage::ImageRgb8(ImageBuffer::from_fn(64, 64, |x, _| {
            Rgb(if x < 32 { RED } else { BLUE })
        }));
        let art = TextArt::from_image(&image, 8, 4, SymbolSet::default());
        assert_eq!((art.cols(), art.rows()), (8, 4));
        assert!(art.cell(7, 3).is_some() && art.cell(8, 0).is_none() && art.cell(0, 4).is_none());
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 5));
        (&art).render(Rect::new(1, 1, 8, 4), &mut buf);
        assert_eq!(buf[(0, 0)].symbol(), " ");
        assert_eq!(buf[(1, 1)].bg, Color::Rgb(RED[0], RED[1], RED[2]));
        assert_eq!(buf[(8, 4)].bg, Color::Rgb(BLUE[0], BLUE[1], BLUE[2]));
        // A smaller area clips the art.
        let mut small = Buffer::empty(Rect::new(0, 0, 3, 2));
        (&art).render(small.area, &mut small);
        assert_eq!(small[(2, 1)].bg, Color::Rgb(RED[0], RED[1], RED[2]));
    }

    #[test]
    fn partial_cells_are_left_out() {
        let grid = RgbImage::new(SAMPLE_WIDTH * 2 + 3, SAMPLE_HEIGHT + 5);
        let art = TextArt::render(&grid, SymbolSet::Blocks);
        assert_eq!((art.cols(), art.rows()), (2, 1));
    }
}
