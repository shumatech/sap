// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The terminal session (DESIGN.md §4.4 `terminal`, §4.6 "Switch display mode"): raw mode, the
//! alternate screen or an inline viewport, and the ratatui `Terminal` that frames are drawn into.
//!
//! Inline mode follows the step 3 findings (`docs/spikes/art-poc/FINDINGS.md` §4):
//!
//! - The viewport is tracked from the drawn buffer's area. A frame's own area is the whole
//!   terminal.
//! - Between frames the hidden cursor rests on the viewport's top row, in column 1. Terminals that
//!   re-wrap lines on a resize carry it along with that line, so on a resize sap clears from the
//!   start of the cursor's row down and opens the viewport again there. Column 0 would do in most
//!   terminals, but WezTerm moves a cursor in column 0 up a row when it re-wraps.
//! - ratatui's own resize handling would move the viewport to the top of the screen and clear
//!   everything, so it's shown the size the viewport was placed for ([`placed`]).
//! - kitty re-wrapping a full screen leaves the cursor below its line by the rows it scrolled
//!   after it, so there the old player's top rows stay above the new one. Telling that apart
//!   from terminals that don't re-wrap would take rules for particular terminals, which sap
//!   doesn't keep.
//! - Opening an inline viewport asks the terminal where the cursor is. A terminal that doesn't
//!   answer gets full screen instead.
//!
//! Full redraws use [`Terminal::resize`] in full screen, because [`Terminal::clear`] asks for the
//! cursor position too (step 5b).

mod console;
mod placed;
#[cfg(test)]
mod tests;

use std::io::{self, Write};

use ratatui::backend::{Backend, ClearType};
use ratatui::layout::{Position, Rect, Size};
use ratatui::{Frame, Terminal, TerminalOptions, Viewport};

use crate::graphics::ArtworkCache;

pub use console::{CountedStdout, Crossterm, bytes_written, install_panic_hook};
use placed::Placed;

/// The column the hidden cursor rests in between inline frames (see the module docs).
const PARK_COLUMN: u16 = 1;

/// Where sap draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayMode {
    /// All of the alternate screen.
    FullScreen,
    /// `height` rows at the cursor on the main screen, below what the shell printed.
    Inline {
        /// Rows, at most the terminal's height.
        height: u16,
    },
}

impl DisplayMode {
    /// Whether this is an inline viewport.
    #[must_use]
    pub const fn is_inline(self) -> bool {
        matches!(self, Self::Inline { .. })
    }
}

/// A terminal setting the session turns on while it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Keys arrive one at a time, unechoed.
    Raw,
    /// The alternate screen, which keeps the shell's screen to come back to.
    AlternateScreen,
    /// Mouse events (full screen only).
    Mouse,
    /// Pasted text arrives as one event.
    BracketedPaste,
    /// The kitty keyboard protocol's flags, which tell keys apart that are otherwise the same
    /// bytes (`Esc` and `Alt`, `Tab` and `Ctrl-I`).
    KeyboardEnhancement,
}

/// The terminal the session runs on: the real one ([`Crossterm`]) or a fake in tests.
pub trait Console {
    /// What frames are drawn through.
    type Backend: Backend<Error = io::Error>;

    /// A backend drawing to this terminal. The session makes a new one whenever it opens the
    /// screen again.
    fn backend(&mut self) -> Self::Backend;

    /// Turns `mode` on or off.
    ///
    /// # Errors
    ///
    /// When the terminal can't be written to or set up.
    fn set(&mut self, mode: Mode, on: bool) -> io::Result<()>;

    /// The terminal's output, for [`ScreenHook::leave`].
    fn out(&mut self) -> &mut dyn Write;
}

/// Told when the session leaves one screen for the other (main and alternate), or suspends.
/// [`ArtworkCache`] implements it: kitty keeps separate images per screen (step 5b).
pub trait ScreenHook {
    /// Before leaving the screen, with the terminal's output.
    ///
    /// # Errors
    ///
    /// When writing to the terminal fails.
    fn leave(&mut self, out: &mut dyn Write) -> io::Result<()>;

    /// After entering a screen.
    fn enter(&mut self);
}

/// No hook.
impl ScreenHook for () {
    fn leave(&mut self, _out: &mut dyn Write) -> io::Result<()> {
        Ok(())
    }

    fn enter(&mut self) {}
}

impl ScreenHook for ArtworkCache {
    fn leave(&mut self, mut out: &mut dyn Write) -> io::Result<()> {
        self.delete_kitty_images(&mut out)
    }

    fn enter(&mut self) {
        self.screen_changed();
    }
}

/// What's left on the screen when sap quits in inline mode (`ui.inline_exit`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InlineExit {
    /// The player is cleared, and the prompt comes back where it was.
    #[default]
    Clear,
    /// The player stays, and the prompt comes back below it.
    Keep,
}

/// How the session sets up the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SessionOptions {
    /// Mouse events in full screen (`ui.mouse`).
    pub mouse: bool,
    /// Push the keyboard enhancement flags. Only for a terminal that answered the probe's
    /// keyboard query ([`GraphicsCaps::keyboard`](crate::graphics::GraphicsCaps::keyboard)).
    pub keyboard_enhancement: bool,
    /// What inline mode leaves behind on quitting.
    pub inline_exit: InlineExit,
}

/// The terminal while sap runs: set up on [`TerminalSession::open`], put back on
/// [`TerminalSession::close`] (or on drop, or by the panic hook).
pub struct TerminalSession<C: Console> {
    console: C,
    options: SessionOptions,
    /// `None` while suspended.
    terminal: Option<Terminal<Placed<C::Backend>>>,
    mode: DisplayMode,
    /// The modes turned on, in order, so they're turned off in reverse.
    modes: Vec<Mode>,
    /// Where the last frame was drawn: the inline viewport, or the whole screen.
    viewport: Rect,
    /// The terminal size the inline viewport was placed for.
    size: Size,
    /// A full redraw is due.
    redraw: bool,
    /// The screen changed during a draw, with no hook to tell.
    unreported_change: bool,
}

impl<C: Console> TerminalSession<C> {
    /// Sets up the terminal and opens the screen in `mode`. An inline viewport needs the
    /// terminal to report the cursor position; without a reply the session starts in full
    /// screen ([`TerminalSession::mode`] says which).
    ///
    /// # Errors
    ///
    /// When the terminal can't be set up. What was set up is put back.
    pub fn open(console: C, mode: DisplayMode, options: SessionOptions) -> io::Result<Self> {
        let mut session = Self {
            console,
            options,
            terminal: None,
            mode,
            modes: Vec::new(),
            viewport: Rect::default(),
            size: Size::default(),
            redraw: false,
            unreported_change: false,
        };
        session.start()?;
        Ok(session)
    }

    /// The display mode in use.
    #[must_use]
    pub const fn mode(&self) -> DisplayMode {
        self.mode
    }

    /// Where the last frame was drawn (before the first, where it will be).
    #[must_use]
    pub const fn viewport(&self) -> Rect {
        self.viewport
    }

    /// The terminal's output, for writing to it between frames (deleting kitty images).
    pub fn out(&mut self) -> &mut dyn Write {
        self.console.out()
    }

    /// Whether the session is suspended.
    #[must_use]
    pub const fn is_suspended(&self) -> bool {
        self.terminal.is_none()
    }

    /// Draws a frame. Does nothing while suspended.
    ///
    /// In inline mode the viewport follows a resize first, and the hidden cursor is parked at its
    /// top afterwards, so a frame shouldn't show the cursor.
    ///
    /// # Errors
    ///
    /// When writing to the terminal fails.
    pub fn draw(&mut self, render: impl FnOnce(&mut Frame<'_>)) -> io::Result<()> {
        let Some(terminal) = &mut self.terminal else {
            return Ok(());
        };
        match self.mode {
            DisplayMode::Inline { height } => {
                if self.redraw || terminal.backend().actual_size()? != self.size {
                    self.reopen_inline(height)?;
                }
            }
            DisplayMode::FullScreen => {
                if self.redraw {
                    let size = terminal.size()?;
                    terminal.resize(Rect::from((Position::ORIGIN, size)))?;
                }
            }
        }
        self.redraw = false;
        let Some(terminal) = &mut self.terminal else {
            return Ok(());
        };
        self.viewport = terminal.draw(render)?.buffer.area;
        self.park()
    }

    /// Whether the next [`TerminalSession::draw`] will ask the terminal for the cursor position
    /// (to place an inline viewport again after a resize or a forced redraw). Nothing else may
    /// read the terminal's input meanwhile, or the reply goes astray.
    #[must_use]
    pub fn draw_queries(&self) -> bool {
        let Some(terminal) = &self.terminal else {
            return false;
        };
        self.mode.is_inline()
            && (self.redraw
                || terminal
                    .backend()
                    .actual_size()
                    .map_or(true, |size| size != self.size))
    }

    /// Whether the screen changed (main ↔ alternate) without a [`ScreenHook`] to tell, since the
    /// last call: an inline viewport that couldn't be placed again during a draw fell back to
    /// full screen.
    pub const fn take_screen_change(&mut self) -> bool {
        std::mem::replace(&mut self.unreported_change, false)
    }

    /// Makes the next [`TerminalSession::draw`] redraw everything (`Ctrl-L`).
    pub const fn force_redraw(&mut self) {
        self.redraw = true;
    }

    /// Switches to `mode`. Moving between full screen and inline changes screens, so `hook` is
    /// told. An inline viewport of a new height opens on the parked cursor's row: where the old
    /// one was, or where a resize moved it, as on a draw after a resize. If the terminal doesn't
    /// report the cursor position, inline falls back to full screen, and `hook` is told of that
    /// too.
    ///
    /// Switching to inline asks the terminal for the cursor position: nothing else may read its
    /// input meanwhile. The same goes for [`TerminalSession::resume`] inline.
    ///
    /// # Errors
    ///
    /// When writing to the terminal fails.
    pub fn switch(&mut self, mode: DisplayMode, hook: &mut dyn ScreenHook) -> io::Result<()> {
        if mode == self.mode || self.terminal.is_none() {
            self.mode = mode;
            return Ok(());
        }
        let from = self.mode;
        if let (DisplayMode::Inline { .. }, DisplayMode::Inline { height }) = (from, mode) {
            self.mode = mode;
            self.reopen_inline(height)?;
            if self.take_screen_change() {
                hook.enter();
            }
            return Ok(());
        }
        let leaves = from.is_inline() != mode.is_inline();
        if leaves {
            hook.leave(self.console.out())?;
        }
        self.close_screen(InlineExit::Clear)?;
        self.mode = mode;
        self.open_screen()?;
        // Falling back from full screen to inline leaves the alternate screen and enters it again.
        if leaves || from.is_inline() != self.mode.is_inline() {
            hook.enter();
        }
        Ok(())
    }

    /// Puts the terminal back for the shell (`Ctrl-Z`). The caller then stops the process.
    /// Inline, the player is cleared.
    ///
    /// # Errors
    ///
    /// When writing to the terminal fails. The terminal is still put back as far as it can be.
    pub fn suspend(&mut self, hook: &mut dyn ScreenHook) -> io::Result<()> {
        if self.terminal.is_none() {
            return Ok(());
        }
        let left = hook.leave(self.console.out());
        let closed = self.close_screen(InlineExit::Clear);
        self.restore();
        left.and(closed)
    }

    /// Sets the terminal up again after [`TerminalSession::suspend`], in the same mode (inline
    /// opens at the cursor). The next draw redraws everything.
    ///
    /// # Errors
    ///
    /// When the terminal can't be set up.
    pub fn resume(&mut self, hook: &mut dyn ScreenHook) -> io::Result<()> {
        if self.terminal.is_some() {
            return Ok(());
        }
        self.start()?;
        hook.enter();
        Ok(())
    }

    /// Mouse events in full screen from now on (`ui.mouse`, changed in Settings): turned on or
    /// off at once when full screen is open.
    ///
    /// # Errors
    ///
    /// When the terminal can't be told.
    pub fn set_mouse(&mut self, on: bool) -> io::Result<()> {
        self.options.mouse = on;
        if self.terminal.is_none() || self.mode.is_inline() {
            return Ok(());
        }
        if on {
            self.turn_on(Mode::Mouse)
        } else {
            self.turn_off(Mode::Mouse)
        }
    }

    /// What's left on the screen when sap quits inline, from now on.
    pub const fn set_inline_exit(&mut self, exit: InlineExit) {
        self.options.inline_exit = exit;
    }

    /// Puts the terminal back as it was. Inline, the player is cleared or kept as
    /// [`SessionOptions::inline_exit`] says.
    ///
    /// # Errors
    ///
    /// When writing to the terminal fails. The terminal is still put back as far as it can be.
    pub fn close(mut self, hook: &mut dyn ScreenHook) -> io::Result<()> {
        if self.terminal.is_none() {
            self.restore();
            return Ok(());
        }
        let left = hook.leave(self.console.out());
        let closed = self.close_screen(self.options.inline_exit);
        self.restore();
        left.and(closed)
    }

    /// Turns on the session's modes and opens the screen. Undoes it all on failure.
    fn start(&mut self) -> io::Result<()> {
        let started = self.turn_on(Mode::Raw).and_then(|()| {
            self.turn_on(Mode::BracketedPaste)?;
            if self.options.keyboard_enhancement {
                self.turn_on(Mode::KeyboardEnhancement)?;
            }
            self.open_screen()
        });
        if started.is_err() {
            self.restore();
        }
        started
    }

    /// Opens a terminal for the current mode, falling back to full screen when an inline
    /// viewport can't be placed.
    fn open_screen(&mut self) -> io::Result<()> {
        if let DisplayMode::Inline { height } = self.mode {
            if self.open_inline(height).is_ok() {
                return Ok(());
            }
            self.mode = DisplayMode::FullScreen;
        }
        self.turn_on(Mode::AlternateScreen)?;
        if self.options.mouse {
            self.turn_on(Mode::Mouse)?;
        }
        let mut terminal = Terminal::new(Placed::new(self.console.backend()))?;
        terminal.hide_cursor()?;
        self.viewport = terminal.get_frame().area();
        self.terminal = Some(terminal);
        Ok(())
    }

    /// Opens an inline viewport at the cursor and parks the cursor on its top row.
    fn open_inline(&mut self, height: u16) -> io::Result<()> {
        let mut backend = Placed::new(self.console.backend());
        let size = backend.actual_size()?;
        backend.hold(size);
        let mut terminal = Terminal::with_options(
            backend,
            TerminalOptions {
                viewport: Viewport::Inline(height),
            },
        )?;
        terminal.hide_cursor()?;
        self.size = size;
        self.viewport = terminal.get_frame().area();
        self.terminal = Some(terminal);
        self.park()
    }

    /// Clears from the start of the parked cursor's row down, wherever a resize moved it, and
    /// opens the viewport again there.
    fn reopen_inline(&mut self, height: u16) -> io::Result<()> {
        let (was, was_size) = (self.viewport, self.size);
        let opened = match self.terminal.take() {
            Some(mut terminal) => match terminal.backend_mut().get_cursor_position() {
                Ok(cursor) => {
                    let backend = terminal.backend_mut();
                    backend.set_cursor_position(Position::new(0, cursor.y))?;
                    backend.clear_region(ClearType::AfterCursor)?;
                    drop(terminal);
                    self.open_inline(height)
                }
                Err(error) => Err(error),
            },
            None => self.open_inline(height),
        };
        tracing::debug!(
            "inline viewport reopened: was rows {}–{} of {}×{}, now rows {}–{} of {}×{}{}",
            was.top(),
            was.bottom(),
            was_size.width,
            was_size.height,
            self.viewport.top(),
            self.viewport.bottom(),
            self.size.width,
            self.size.height,
            if opened.is_err() {
                " (no cursor reply)"
            } else {
                ""
            },
        );
        if opened.is_err() {
            // The terminal stopped answering. Full screen still works.
            self.mode = DisplayMode::FullScreen;
            self.open_screen()?;
            self.unreported_change = true;
        }
        Ok(())
    }

    /// Leaves the current screen: the alternate screen is left, or the inline viewport is
    /// cleared (or kept, with the cursor below it).
    fn close_screen(&mut self, exit: InlineExit) -> io::Result<()> {
        let Some(mut terminal) = self.terminal.take() else {
            return Ok(());
        };
        if self.mode.is_inline() {
            let viewport = self.viewport;
            match exit {
                InlineExit::Clear => {
                    terminal.set_cursor_position(viewport.as_position())?;
                    terminal
                        .backend_mut()
                        .clear_region(ClearType::AfterCursor)?;
                }
                InlineExit::Keep => {
                    // A line feed from the player's last row, scrolling if it's the screen's.
                    let last = viewport.bottom().saturating_sub(1).max(viewport.y);
                    terminal.set_cursor_position(Position::new(0, last))?;
                    terminal.backend_mut().append_lines(1)?;
                    let below = (last + 1).min(terminal.size()?.height.saturating_sub(1));
                    terminal.set_cursor_position(Position::new(0, below))?;
                }
            }
            terminal.show_cursor()?;
            Backend::flush(terminal.backend_mut())?;
        } else {
            terminal.show_cursor()?;
            Backend::flush(terminal.backend_mut())?;
            drop(terminal);
            self.turn_off(Mode::Mouse)?;
            self.turn_off(Mode::AlternateScreen)?;
        }
        Ok(())
    }

    /// Leaves the hidden cursor on the inline viewport's top row, in [`PARK_COLUMN`].
    fn park(&mut self) -> io::Result<()> {
        if let (DisplayMode::Inline { .. }, Some(terminal)) = (self.mode, &mut self.terminal) {
            let viewport = self.viewport;
            let column = PARK_COLUMN.min(viewport.width.saturating_sub(1));
            terminal.set_cursor_position(Position::new(viewport.x + column, viewport.y))?;
            Backend::flush(terminal.backend_mut())?;
        }
        Ok(())
    }

    fn turn_on(&mut self, mode: Mode) -> io::Result<()> {
        if !self.modes.contains(&mode) {
            self.console.set(mode, true)?;
            self.modes.push(mode);
        }
        Ok(())
    }

    fn turn_off(&mut self, mode: Mode) -> io::Result<()> {
        if let Some(index) = self.modes.iter().position(|&on| on == mode) {
            self.modes.remove(index);
            self.console.set(mode, false)?;
        }
        Ok(())
    }

    /// Drops the terminal and turns every mode off, newest first, carrying on past errors.
    fn restore(&mut self) {
        if let Some(mut terminal) = self.terminal.take() {
            let _ = terminal.show_cursor();
        }
        while let Some(mode) = self.modes.pop() {
            let _ = self.console.set(mode, false);
        }
    }
}

impl<C: Console> Drop for TerminalSession<C> {
    fn drop(&mut self) {
        self.restore();
    }
}
