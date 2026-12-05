// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The real terminal, through crossterm, and the panic hook that puts it back.

use std::io::{self, Stdout, Write};
use std::panic;
use std::sync::Once;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use ratatui::crossterm::terminal::{
    Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::crossterm::{cursor, execute};

use super::{Console, Mode};

/// The bytes written to the real terminal, for frame timings (DESIGN.md §7.7).
static WRITTEN: AtomicU64 = AtomicU64::new(0);

/// The bytes sap has written to the terminal so far: frames, artwork and mode changes.
#[must_use]
pub fn bytes_written() -> u64 {
    WRITTEN.load(Ordering::Relaxed)
}

/// Stdout, counting what's written to it.
#[derive(Debug)]
pub struct CountedStdout(Stdout);

impl CountedStdout {
    fn new() -> Self {
        Self(io::stdout())
    }
}

impl Write for CountedStdout {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.0.write(buf)?;
        WRITTEN.fetch_add(written as u64, Ordering::Relaxed);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

/// The modes the real terminal has on, as bits, for the panic hook.
static ACTIVE: AtomicU8 = AtomicU8::new(0);

const fn bit(mode: Mode) -> u8 {
    match mode {
        Mode::Raw => 1,
        Mode::AlternateScreen => 1 << 1,
        Mode::Mouse => 1 << 2,
        Mode::BracketedPaste => 1 << 3,
        Mode::KeyboardEnhancement => 1 << 4,
    }
}

/// The terminal on stdout.
#[derive(Debug)]
pub struct Crossterm {
    stdout: CountedStdout,
}

impl Crossterm {
    /// The terminal on stdout.
    #[must_use]
    pub fn new() -> Self {
        Self {
            stdout: CountedStdout::new(),
        }
    }
}

impl Default for Crossterm {
    fn default() -> Self {
        Self::new()
    }
}

impl Console for Crossterm {
    type Backend = CrosstermBackend<CountedStdout>;

    fn backend(&mut self) -> Self::Backend {
        CrosstermBackend::new(CountedStdout::new())
    }

    fn set(&mut self, mode: Mode, on: bool) -> io::Result<()> {
        let out = &mut self.stdout;
        match (mode, on) {
            (Mode::Raw, true) => enable_raw_mode()?,
            (Mode::Raw, false) => disable_raw_mode()?,
            (Mode::AlternateScreen, true) => execute!(out, EnterAlternateScreen)?,
            (Mode::AlternateScreen, false) => execute!(out, LeaveAlternateScreen)?,
            (Mode::Mouse, true) => execute!(out, EnableMouseCapture)?,
            (Mode::Mouse, false) => execute!(out, DisableMouseCapture)?,
            (Mode::BracketedPaste, true) => execute!(out, EnableBracketedPaste)?,
            (Mode::BracketedPaste, false) => execute!(out, DisableBracketedPaste)?,
            (Mode::KeyboardEnhancement, true) => execute!(
                out,
                PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
            )?,
            (Mode::KeyboardEnhancement, false) => execute!(out, PopKeyboardEnhancementFlags)?,
        }
        if on {
            ACTIVE.fetch_or(bit(mode), Ordering::Relaxed);
        } else {
            ACTIVE.fetch_and(!bit(mode), Ordering::Relaxed);
        }
        Ok(())
    }

    fn out(&mut self) -> &mut dyn Write {
        &mut self.stdout
    }
}

/// Installs a panic hook that puts the terminal back before the previous hook runs, so its
/// message lands on a working terminal. Installing it again does nothing.
///
/// In inline mode the cursor rests on the viewport's top row between frames, so the player is
/// cleared from the start of that row.
pub fn install_panic_hook() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            restore_after_panic();
            previous(info);
        }));
    });
}

/// Turns off whatever the session left on. Errors are ignored: there's nothing left to do.
fn restore_after_panic() {
    let active = ACTIVE.swap(0, Ordering::Relaxed);
    if active == 0 {
        return;
    }
    let mut out = io::stdout();
    let on = |mode| active & bit(mode) != 0;
    if on(Mode::KeyboardEnhancement) {
        let _ = execute!(out, PopKeyboardEnhancementFlags);
    }
    if on(Mode::Mouse) {
        let _ = execute!(out, DisableMouseCapture);
    }
    if on(Mode::BracketedPaste) {
        let _ = execute!(out, DisableBracketedPaste);
    }
    if on(Mode::AlternateScreen) {
        let _ = execute!(out, LeaveAlternateScreen);
    } else if on(Mode::Raw) {
        let _ = execute!(
            out,
            cursor::MoveToColumn(0),
            Clear(ClearType::FromCursorDown)
        );
    }
    let _ = execute!(out, cursor::Show);
    if on(Mode::Raw) {
        let _ = disable_raw_mode();
    }
    let _ = out.flush();
}
