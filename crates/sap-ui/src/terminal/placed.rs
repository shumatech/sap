// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The backend frames are drawn through, holding the terminal size an inline viewport was placed
//! for.
//!
//! ratatui checks the terminal size at the start of every draw, and moves an inline viewport by
//! itself when it changed: to the top of the screen, clearing everything, when the terminal got
//! narrower. The session places the viewport again itself after a resize, but a resize can land
//! between the session's check and ratatui's. Told the size the viewport was placed for, ratatui
//! never sees one, and the session follows it on the next draw.

use ratatui::backend::{Backend, ClearType, WindowSize};
use ratatui::buffer::Cell;
use ratatui::layout::{Position, Size};

/// A console's backend, reporting a held size while inline.
pub(super) struct Placed<B> {
    inner: B,
    held: Option<Size>,
}

impl<B: Backend> Placed<B> {
    /// `inner`, reporting the terminal's own size.
    pub(super) const fn new(inner: B) -> Self {
        Self { inner, held: None }
    }

    /// Reports `size` from now on, whatever the terminal's.
    pub(super) const fn hold(&mut self, size: Size) {
        self.held = Some(size);
    }

    /// The terminal's own size.
    ///
    /// # Errors
    ///
    /// When the terminal can't be asked.
    pub(super) fn actual_size(&self) -> Result<Size, B::Error> {
        self.inner.size()
    }
}

impl<B: Backend> Backend for Placed<B> {
    type Error = B::Error;

    fn draw<'a, I>(&mut self, content: I) -> Result<(), Self::Error>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        self.inner.draw(content)
    }

    fn append_lines(&mut self, n: u16) -> Result<(), Self::Error> {
        self.inner.append_lines(n)
    }

    fn hide_cursor(&mut self) -> Result<(), Self::Error> {
        self.inner.hide_cursor()
    }

    fn show_cursor(&mut self) -> Result<(), Self::Error> {
        self.inner.show_cursor()
    }

    fn get_cursor_position(&mut self) -> Result<Position, Self::Error> {
        self.inner.get_cursor_position()
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> Result<(), Self::Error> {
        self.inner.set_cursor_position(position)
    }

    fn clear(&mut self) -> Result<(), Self::Error> {
        self.inner.clear()
    }

    fn clear_region(&mut self, clear_type: ClearType) -> Result<(), Self::Error> {
        self.inner.clear_region(clear_type)
    }

    fn size(&self) -> Result<Size, Self::Error> {
        self.held.map_or_else(|| self.inner.size(), Ok)
    }

    fn window_size(&mut self) -> Result<WindowSize, Self::Error> {
        self.inner.window_size()
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        self.inner.flush()
    }
}
