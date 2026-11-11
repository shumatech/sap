// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Drawing artwork from the cache during a frame.

use std::cell::RefCell;
use std::fmt;

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, BorderType, Widget};
use ratatui_image::Image;
use sap_core::model::ArtKey;

use super::cache::{ArtRequest, ArtworkCache, Lookup};
use super::caps::Artwork;
use super::encoder::EncodedArt;

/// Draws artwork for one frame. Drawing never waits: artwork that isn't ready yet shows what its
/// slot (its place on the screen) showed in the last frame, or nothing when that's nothing (a
/// placeholder would flash against the image that follows a moment later), and the requests it
/// made are handed to [`ArtworkCache::update`] once the frame is out.
pub struct ArtPainter<'a> {
    cache: &'a ArtworkCache,
    used: RefCell<Vec<ArtRequest>>,
    placeholder: Style,
}

impl fmt::Debug for ArtPainter<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ArtPainter")
            .field("artwork", &self.cache.artwork())
            .finish_non_exhaustive()
    }
}

impl<'a> ArtPainter<'a> {
    /// A painter for one frame.
    #[must_use]
    pub fn new(cache: &'a ArtworkCache) -> Self {
        Self {
            cache,
            used: RefCell::new(Vec::new()),
            placeholder: Style::new().add_modifier(Modifier::DIM),
        }
    }

    /// Sets the style of placeholders and the ASCII frame (the theme's dim style).
    #[must_use]
    pub fn placeholder_style(mut self, style: Style) -> Self {
        self.placeholder = style;
        self
    }

    /// Whether artwork is shown at all, so layouts can leave out the artwork column.
    #[must_use]
    pub fn shows_artwork(&self) -> bool {
        self.cache.artwork().is_some()
    }

    /// The width in columns of square artwork `rows` tall.
    #[must_use]
    pub fn cols(&self, rows: u16) -> u16 {
        self.cache.cols(rows)
    }

    /// Draws `art` into `area`, which should be [`ArtPainter::cols`] wide for its height.
    ///
    /// Artwork is requested at the size of `area` even when only part of it is on the buffer.
    /// Text art cut off at the right or bottom draws the part that shows; images can only be drawn
    /// whole, so a cut-off image shows the placeholder. Until it's ready, `area` keeps what it
    /// showed in the last frame.
    pub fn draw(&self, area: Rect, buf: &mut Buffer, art: &ArtKey) {
        self.paint(area, buf, art, false, area);
    }

    /// Like [`ArtPainter::draw`], for artwork that's only partly shown although `buf` holds all
    /// of `area` (a list row cut off at the bottom, drawn whole elsewhere and then copied, `buf`'s
    /// top left going `at`): text art draws, and an image shows the placeholder.
    pub fn draw_cut_off(&self, area: Rect, buf: &mut Buffer, art: &ArtKey, at: Position) {
        let slot = Rect {
            x: at.x + area.x - buf.area.x,
            y: at.y + area.y - buf.area.y,
            ..area
        };
        self.paint(area, buf, art, true, slot);
    }

    fn paint(&self, area: Rect, buf: &mut Buffer, art: &ArtKey, cut_off: bool, slot: Rect) {
        let visible = area.intersection(buf.area);
        if visible.is_empty() {
            return;
        }
        match self.cache.artwork() {
            None => {}
            Some(Artwork::Ascii) => self.frame(visible, buf),
            Some(_) => {
                let request = ArtRequest {
                    art: art.clone(),
                    cols: area.width,
                    rows: area.height,
                };
                match self.cache.lookup(&request) {
                    Lookup::Ready(encoded) => {
                        self.cache.hold(slot, &request);
                        self.encoded(encoded, area, visible, buf, cut_off);
                    }
                    Lookup::Pending => {
                        if let Some((held, encoded)) = self.cache.held(slot) {
                            self.cache.hold(slot, held);
                            self.encoded(encoded, area, visible, buf, cut_off);
                        }
                    }
                    Lookup::Failed => self.frame(visible, buf),
                }
                self.used.borrow_mut().push(request);
            }
        }
    }

    /// Draws encoded artwork: an image only whole, text art from its top left.
    fn encoded(
        &self,
        encoded: &EncodedArt,
        area: Rect,
        visible: Rect,
        buf: &mut Buffer,
        cut_off: bool,
    ) {
        let whole = visible == area && !cut_off;
        let top_left = visible.x == area.x && visible.y == area.y;
        match encoded {
            EncodedArt::Image(protocol) if whole => Image::new(protocol).render(area, buf),
            EncodedArt::Text(text) if top_left => text.render(visible, buf),
            EncodedArt::Image(_) | EncodedArt::Text(_) => self.placeholder(visible, buf),
        }
    }

    /// What was drawn, for [`ArtworkCache::update`].
    #[must_use]
    pub fn into_used(self) -> Vec<ArtRequest> {
        self.used.into_inner()
    }

    /// A light fill, for artwork that can't be drawn where only part of it shows.
    fn placeholder(&self, area: Rect, buf: &mut Buffer) {
        for position in area.positions() {
            buf[position].set_symbol("░").set_style(self.placeholder);
        }
    }

    /// The ASCII placeholder: a rounded frame with a note in it (DESIGN.md §3.4).
    fn frame(&self, area: Rect, buf: &mut Buffer) {
        if area.width < 2 || area.height < 2 {
            self.placeholder(area, buf);
            return;
        }
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(self.placeholder);
        let inner = block.inner(area);
        block.render(area, buf);
        if inner.width >= 2 && inner.height >= 1 {
            let note = Rect::new(
                inner.x + (inner.width - 2) / 2,
                inner.y + inner.height.saturating_sub(1) / 2,
                2,
                1,
            );
            Line::styled("♪♫", self.placeholder).render(note, buf);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ratatui::style::Color;
    use sap_core::model::AlbumId;

    use std::sync::atomic::Ordering;

    use super::*;
    use crate::graphics::cache::tests::{FakeArt, RED, blocks_cache, caps};
    use crate::graphics::caps::ImageProtocol;

    fn rows(buf: &Buffer) -> Vec<String> {
        (0..buf.area.height)
            .map(|y| (0..buf.area.width).map(|x| buf[(x, y)].symbol()).collect())
            .collect()
    }

    #[test]
    fn a_placeholder_then_the_image() {
        let mut cache = blocks_cache(Arc::new(FakeArt::default()));
        let art = ArtKey::Album(AlbumId(1));
        let area = Rect::new(1, 1, 8, 4);
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 6));

        let painter = ArtPainter::new(&cache);
        painter.draw(area, &mut buf, &art);
        let used = painter.into_used();
        assert_eq!(rows(&buf)[1], "          ", "nothing until it's ready");
        assert_eq!(used.len(), 1);

        cache.update(used);
        assert!(cache.poll());
        let painter = ArtPainter::new(&cache);
        painter.draw(area, &mut buf, &art);
        assert_eq!(rows(&buf)[1], "          ");
        assert_eq!(buf[(1, 1)].bg, Color::Rgb(RED[0], RED[1], RED[2]));
        assert_eq!(buf[(8, 4)].bg, Color::Rgb(RED[0], RED[1], RED[2]));
        assert_eq!(buf[(9, 4)].bg, Color::Reset);
        // Hits are reported too, so the cache keeps them.
        assert_eq!(painter.into_used().len(), 1);
    }

    /// Draws `art` into the 8 × 4 slot at `at` of a 10 × 6 buffer, and ends the frame.
    fn frame(cache: &mut ArtworkCache, art: &ArtKey, at: (u16, u16)) -> Buffer {
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 6));
        let painter = ArtPainter::new(cache);
        painter.draw(Rect::new(at.0, at.1, 8, 4), &mut buf, art);
        let used = painter.into_used();
        cache.update(used);
        buf
    }

    #[test]
    fn a_slot_keeps_its_artwork_until_the_next_is_ready() {
        let mut cache = blocks_cache(Arc::new(FakeArt::default()));
        let red = Color::Rgb(RED[0], RED[1], RED[2]);
        let (first, next) = (ArtKey::Album(AlbumId(1)), ArtKey::Album(AlbumId(4)));
        let slot = (1, 1);
        let blank = Buffer::empty(Rect::new(0, 0, 10, 6));
        assert_eq!(
            frame(&mut cache, &first, slot),
            blank,
            "nothing to keep yet"
        );
        cache.poll();
        assert_eq!(frame(&mut cache, &first, slot)[slot].bg, red);

        // A list scrolled, or the next track: until its artwork is ready, the slot keeps the
        // last, for as many frames as it takes.
        assert_eq!(frame(&mut cache, &next, slot)[slot].bg, red);
        assert_eq!(frame(&mut cache, &next, slot)[slot].bg, red);
        cache.poll();
        assert_ne!(
            frame(&mut cache, &next, slot)[slot].bg,
            red,
            "the built-in image"
        );

        // Another slot has nothing to keep.
        let other = (2, 2);
        assert_eq!(frame(&mut cache, &ArtKey::Album(AlbumId(5)), other), blank);
        // Nor does one after the cache is cleared.
        cache.clear();
        assert_eq!(frame(&mut cache, &first, slot), blank);
    }

    #[test]
    fn a_slot_not_drawn_in_the_last_frame_keeps_nothing() {
        let mut cache = blocks_cache(Arc::new(FakeArt::default()));
        let slot = (1, 1);
        frame(&mut cache, &ArtKey::Album(AlbumId(1)), slot);
        cache.poll();
        frame(&mut cache, &ArtKey::Album(AlbumId(1)), slot);
        // A frame without it, say another tab.
        cache.update([]);
        let next = frame(&mut cache, &ArtKey::Album(AlbumId(4)), slot);
        assert_eq!(next, Buffer::empty(Rect::new(0, 0, 10, 6)));
    }

    #[test]
    fn the_built_in_image_draws_at_once_once_it_is_known() {
        let provider = Arc::new(FakeArt::default());
        let mut cache = blocks_cache(Arc::clone(&provider));
        let [a, b] = [4, 6].map(|id| ArtKey::Album(AlbumId(id)));
        frame(&mut cache, &a, (1, 1));
        frame(&mut cache, &b, (1, 1));
        cache.poll();
        let loads = provider.loads.load(Ordering::Relaxed);
        // Pushed out of the encoded artwork by others, it's still known, so a new slot draws it
        // without asking the worker.
        cache.set_capacity(1);
        for id in 10..20 {
            frame(&mut cache, &ArtKey::Album(AlbumId(id)), (0, 0));
        }
        cache.poll();
        let loads_after_others = provider.loads.load(Ordering::Relaxed);
        assert_eq!(loads_after_others, loads + 10);
        let shown = frame(&mut cache, &a, (2, 2));
        assert_ne!(shown, Buffer::empty(Rect::new(0, 0, 10, 6)), "drawn");
        assert!(!cache.poll(), "nothing was asked for");
        assert_eq!(provider.loads.load(Ordering::Relaxed), loads_after_others);
    }

    #[test]
    fn ascii_draws_the_frame() {
        let mut cache = ArtworkCache::synchronous(Arc::new(FakeArt::default()));
        cache.configure(Some(Artwork::Ascii), &caps());
        let mut buf = Buffer::empty(Rect::new(0, 0, 8, 4));
        let painter = ArtPainter::new(&cache);
        painter.draw(buf.area, &mut buf, &ArtKey::Album(AlbumId(1)));
        assert_eq!(rows(&buf), ["╭──────╮", "│  ♪♫  │", "│      │", "╰──────╯"]);
        assert_eq!(painter.into_used(), Vec::new());
    }

    #[test]
    fn no_artwork_draws_nothing() {
        let cache = ArtworkCache::synchronous(Arc::new(FakeArt::default()));
        let painter = ArtPainter::new(&cache);
        assert!(!painter.shows_artwork());
        let mut buf = Buffer::empty(Rect::new(0, 0, 4, 2));
        painter.draw(buf.area, &mut buf, &ArtKey::Album(AlbumId(1)));
        assert_eq!(rows(&buf), ["    ", "    "]);
    }

    #[test]
    fn areas_are_clipped_to_the_buffer() {
        let cache = blocks_cache(Arc::new(FakeArt::default()));
        let painter = ArtPainter::new(&cache);
        assert_eq!(painter.cols(4), 8);
        let mut buf = Buffer::empty(Rect::new(0, 0, 4, 2));
        painter.draw(Rect::new(2, 1, 8, 4), &mut buf, &ArtKey::Album(AlbumId(1)));
        painter.draw(Rect::new(9, 9, 8, 4), &mut buf, &ArtKey::Album(AlbumId(1)));
        assert_eq!(rows(&buf), ["    ", "    "], "nothing until it's ready");
        // The request is for the whole area, not the part that shows.
        let used = painter.into_used();
        assert_eq!((used.len(), used[0].cols, used[0].rows), (1, 8, 4));
    }

    #[test]
    fn cut_off_art() {
        let mut cache = blocks_cache(Arc::new(FakeArt::default()));
        let art = ArtKey::Album(AlbumId(1));
        let area = Rect::new(1, 1, 8, 4);
        cache.update([ArtRequest {
            art: art.clone(),
            cols: 8,
            rows: 4,
        }]);
        cache.poll();
        // Cut off at the bottom: the visible part of the text art.
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 3));
        ArtPainter::new(&cache).draw(area, &mut buf, &art);
        assert_eq!(buf[(1, 2)].bg, Color::Rgb(RED[0], RED[1], RED[2]));
        // Cut off at the top: the placeholder.
        let mut buf = Buffer::empty(Rect::new(0, 2, 10, 3));
        ArtPainter::new(&cache).draw(area, &mut buf, &art);
        assert_eq!(buf[(1, 2)].symbol(), "░");
        // Said to be cut off, text art still draws.
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 6));
        ArtPainter::new(&cache).draw_cut_off(area, &mut buf, &art, Position::ORIGIN);
        assert_eq!(buf[(1, 1)].bg, Color::Rgb(RED[0], RED[1], RED[2]));
    }

    #[test]
    fn a_cut_off_image_is_the_placeholder() {
        let mut cache = ArtworkCache::synchronous(Arc::new(FakeArt::default()));
        cache.configure(Some(Artwork::Image(ImageProtocol::Sixel)), &caps());
        let art = ArtKey::Album(AlbumId(1));
        let area = Rect::new(0, 0, 8, 4);
        cache.update([ArtRequest {
            art: art.clone(),
            cols: 8,
            rows: 4,
        }]);
        cache.poll();
        let mut buf = Buffer::empty(area);
        ArtPainter::new(&cache).draw(area, &mut buf, &art);
        assert!(buf[(0, 0)].symbol().starts_with('\x1b'), "the sixel image");
        let mut buf = Buffer::empty(area);
        ArtPainter::new(&cache).draw_cut_off(area, &mut buf, &art, Position::ORIGIN);
        assert_eq!(rows(&buf)[0], "░░░░░░░░");
    }
}
