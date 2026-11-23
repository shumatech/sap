// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Drawing artwork from the cache during a frame.

use std::cell::RefCell;
use std::fmt;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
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

    /// Whether artwork is drawn as a picture, an image or text art, rather than the ASCII
    /// placeholder.
    #[must_use]
    pub fn shows_pictures(&self) -> bool {
        matches!(
            self.cache.artwork(),
            Some(Artwork::Image(_) | Artwork::Blocks)
        )
    }

    /// The width in columns of square artwork `rows` tall.
    #[must_use]
    pub fn cols(&self, rows: u16) -> u16 {
        self.cache.cols(rows)
    }

    /// Draws `art` into `area`, which should be [`ArtPainter::cols`] wide for its height.
    ///
    /// Artwork is requested at the size of `area` even when only part of it is on the buffer.
    /// Artwork cut off at the bottom draws its top part: text art clips, and an image is encoded
    /// again as its top rows. An image cut off at the top or right shows the placeholder. Until
    /// it's ready, `area` keeps what it showed in the last frame.
    pub fn draw(&self, area: Rect, buf: &mut Buffer, art: &ArtKey) {
        self.paint(area, buf, art, area.intersection(buf.area), area);
    }

    /// Like [`ArtPainter::draw`], for artwork that's only partly shown although `buf` holds all
    /// of `area`: a list row cut off at the bottom, drawn whole elsewhere and then copied, `buf`'s
    /// top left going to `clip`'s, of which only `clip` shows.
    pub fn draw_cut_off(&self, area: Rect, buf: &mut Buffer, art: &ArtKey, clip: Rect) {
        let shows = Rect {
            x: buf.area.x,
            y: buf.area.y,
            width: clip.width,
            height: clip.height,
        };
        let slot = Rect {
            x: clip.x + area.x - buf.area.x,
            y: clip.y + area.y - buf.area.y,
            ..area
        };
        self.paint(area, buf, art, area.intersection(shows), slot);
    }

    /// Draws `art` into the `visible` part of `area`, `slot` being where `area` is on the screen.
    fn paint(&self, area: Rect, buf: &mut Buffer, art: &ArtKey, visible: Rect, slot: Rect) {
        if visible.is_empty() {
            return;
        }
        match self.cache.artwork() {
            None => {}
            Some(Artwork::Ascii) => self.frame(visible, buf),
            Some(artwork) => {
                let mut request = ArtRequest::new(art.clone(), area.width, area.height);
                // An image can't be drawn in part, so the part that shows is encoded on its own.
                if matches!(artwork, Artwork::Image(_)) && cut_at_bottom(area, visible) {
                    request.shown = visible.height;
                }
                match self.cache.lookup(&request) {
                    Lookup::Ready(encoded) => {
                        self.cache.hold(slot, &request);
                        self.encoded(encoded, area, visible, buf);
                    }
                    Lookup::Pending => {
                        // What the slot showed, if it's the same part: another album's whole
                        // image can't stand in for this one's top rows.
                        if let Some((held, encoded)) = self.cache.held(slot)
                            && held.shown == request.shown
                        {
                            self.cache.hold(slot, held);
                            self.encoded(encoded, area, visible, buf);
                        }
                    }
                    Lookup::Failed => self.frame(visible, buf),
                }
                self.used.borrow_mut().push(request);
            }
        }
    }

    /// Draws encoded artwork into the `visible` part of `area`: an image whole or cut at the
    /// bottom (encoded as the part that shows), text art from its top left.
    fn encoded(&self, encoded: &EncodedArt, area: Rect, visible: Rect, buf: &mut Buffer) {
        let top_left = visible.x == area.x && visible.y == area.y;
        match encoded {
            EncodedArt::Image(protocol) if visible == area || cut_at_bottom(area, visible) => {
                Image::new(protocol).render(visible, buf);
            }
            EncodedArt::Text(text) if top_left => text.render(visible, buf),
            EncodedArt::Image(_) | EncodedArt::Text(_) => self.placeholder(visible, buf),
        }
    }

    /// What was drawn, for [`ArtworkCache::update`].
    #[must_use]
    pub fn into_used(self) -> Vec<ArtRequest> {
        self.used.into_inner()
    }

    /// A light fill, for an image cut off at the top or right, which can't be drawn.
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

/// Whether only the bottom of `area` is cut off, leaving `visible`.
fn cut_at_bottom(area: Rect, visible: Rect) -> bool {
    visible.x == area.x
        && visible.y == area.y
        && visible.width == area.width
        && visible.height < area.height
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
    fn known_artwork_draws_at_once_in_a_new_slot() {
        let provider = Arc::new(FakeArt::default());
        let mut cache = blocks_cache(Arc::clone(&provider));
        let none = ArtKey::Album(AlbumId(4));
        frame(&mut cache, &none, (1, 1));
        cache.poll();
        let loads = provider.loads.load(Ordering::Relaxed);
        // Scrolled to another row, say: the built-in image is drawn without asking the worker.
        let shown = frame(&mut cache, &none, (2, 2));
        assert_ne!(shown, Buffer::empty(Rect::new(0, 0, 10, 6)), "drawn");
        assert!(!cache.poll(), "nothing was asked for");
        assert_eq!(provider.loads.load(Ordering::Relaxed), loads);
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
    fn cut_off_text_art() {
        let mut cache = blocks_cache(Arc::new(FakeArt::default()));
        let art = ArtKey::Album(AlbumId(1));
        let area = Rect::new(1, 1, 8, 4);
        cache.update([ArtRequest::new(art.clone(), 8, 4)]);
        cache.poll();
        let red = Color::Rgb(RED[0], RED[1], RED[2]);
        // Cut off at the bottom: the visible part of the text art.
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 3));
        ArtPainter::new(&cache).draw(area, &mut buf, &art);
        assert_eq!(buf[(1, 2)].bg, red);
        // Cut off at the top: the placeholder.
        let mut buf = Buffer::empty(Rect::new(0, 2, 10, 3));
        ArtPainter::new(&cache).draw(area, &mut buf, &art);
        assert_eq!(buf[(1, 2)].symbol(), "░");
        // Said to be cut off, the part that shows.
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 6));
        let painter = ArtPainter::new(&cache);
        painter.draw_cut_off(area, &mut buf, &art, Rect::new(0, 0, 10, 3));
        assert_eq!((buf[(1, 2)].bg, buf[(1, 3)].bg), (red, Color::Reset));
        // Text art is clipped, so it's the whole that's asked for.
        assert_eq!(painter.into_used(), [ArtRequest::new(art, 8, 4)]);
    }

    /// The size in cells of the image `request` is ready with.
    fn image_size(cache: &ArtworkCache, request: &ArtRequest) -> (u16, u16) {
        match cache.lookup(request) {
            Lookup::Ready(EncodedArt::Image(protocol)) => {
                let size = protocol.size();
                (size.width, size.height)
            }
            _ => panic!("{request:?} isn't a ready image"),
        }
    }

    #[test]
    fn an_image_cut_off_at_the_bottom_draws_its_top() {
        let mut cache = ArtworkCache::synchronous(Arc::new(FakeArt::default()));
        cache.configure(Some(Artwork::Image(ImageProtocol::Sixel)), &caps());
        let art = ArtKey::Album(AlbumId(1));
        let area = Rect::new(0, 0, 8, 4);
        let whole = ArtRequest::new(art.clone(), 8, 4);
        cache.update([whole.clone()]);
        cache.poll();
        let mut buf = Buffer::empty(area);
        let painter = ArtPainter::new(&cache);
        painter.draw(area, &mut buf, &art);
        assert!(buf[(0, 0)].symbol().starts_with('\x1b'), "the sixel image");
        cache.update(painter.into_used());

        // Two of its four rows show: the top two rows are encoded on their own.
        let top = ArtRequest {
            shown: 2,
            ..whole.clone()
        };
        let cut = |cache: &ArtworkCache| {
            let mut buf = Buffer::empty(area);
            let painter = ArtPainter::new(cache);
            painter.draw_cut_off(area, &mut buf, &art, Rect::new(0, 0, 8, 2));
            (buf, painter.into_used())
        };
        let (pending, used) = cut(&cache);
        assert_eq!(
            pending,
            Buffer::empty(area),
            "the whole image can't stand in for its top"
        );
        assert_eq!(used, std::slice::from_ref(&top));
        cache.update(used);
        cache.poll();
        let (ready, _) = cut(&cache);
        assert!(
            ready[(0, 0)].symbol().starts_with('\x1b'),
            "the top's image"
        );
        assert_ne!(ready[(0, 0)].symbol(), buf[(0, 0)].symbol());
        assert_eq!(
            (image_size(&cache, &whole), image_size(&cache, &top)),
            ((8, 4), (8, 2))
        );

        // Cut off by the buffer, the same.
        let mut buf = Buffer::empty(Rect::new(0, 0, 8, 2));
        ArtPainter::new(&cache).draw(area, &mut buf, &art);
        assert_eq!(buf[(0, 0)].symbol(), ready[(0, 0)].symbol());
        // Cut off at the top, it can't be drawn.
        let mut buf = Buffer::empty(Rect::new(0, 2, 8, 2));
        ArtPainter::new(&cache).draw(area, &mut buf, &art);
        assert_eq!(buf[(0, 2)].symbol(), "░");
    }
}
