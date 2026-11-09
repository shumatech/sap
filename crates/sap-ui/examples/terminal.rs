// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The terminal session in a real terminal, for the manual test matrix (DESIGN.md §7.8).
//!
//! A fake player, inline or full screen, that shows the last key pressed.
//!
//! ```sh
//! cargo run -p sap-ui --example terminal            # inline
//! cargo run -p sap-ui --example terminal -- --full  # full screen
//! cargo run -p sap-ui --example terminal -- --keep  # inline, and the player stays on quitting
//! ```
//!
//! Keys: `f` switch inline ↔ full screen, `+` `-` change the inline height, `Ctrl-L` redraw,
//! `z` suspend (`fg` to come back), `p` panic, `q` quit. Resize the window, too.

use std::io;
use std::process::Command;

use ratatui::Frame;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::text::Line;
use ratatui::widgets::{Block, Paragraph};
use sap_ui::graphics::{ProbeOutcome, probe};
use sap_ui::terminal::{
    Crossterm, DisplayMode, InlineExit, SessionOptions, TerminalSession, install_panic_hook,
};

struct State {
    inline_height: u16,
    last_key: String,
    caps: String,
}

fn main() -> io::Result<()> {
    let full = std::env::args().any(|arg| arg == "--full");
    let keep = std::env::args().any(|arg| arg == "--keep");
    let caps = probe();
    let mut state = State {
        inline_height: 4,
        last_key: "none yet".to_owned(),
        caps: caps.summary(),
    };
    let mode = if full || caps.outcome != ProbeOutcome::Answered {
        DisplayMode::FullScreen
    } else {
        DisplayMode::Inline {
            height: state.inline_height,
        }
    };
    let options = SessionOptions {
        mouse: true,
        keyboard_enhancement: caps.keyboard,
        inline_exit: if keep {
            InlineExit::Keep
        } else {
            InlineExit::Clear
        },
    };
    install_panic_hook();
    let mut session = TerminalSession::open(Crossterm::new(), mode, options)?;
    loop {
        let label = match session.mode() {
            DisplayMode::FullScreen => "full screen",
            DisplayMode::Inline { .. } => "inline",
        };
        session.draw(|frame| render(frame, &state, label))?;
        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind == KeyEventKind::Release {
            continue;
        }
        state.last_key = describe(key);
        match (key.code, key.modifiers.contains(KeyModifiers::CONTROL)) {
            (KeyCode::Char('q'), false) => break,
            (KeyCode::Char('f'), false) => {
                let next = match session.mode() {
                    DisplayMode::FullScreen => DisplayMode::Inline {
                        height: state.inline_height,
                    },
                    DisplayMode::Inline { .. } => DisplayMode::FullScreen,
                };
                session.switch(next, &mut ())?;
            }
            (KeyCode::Char('+'), false) => resize_inline(&mut session, &mut state, 1)?,
            (KeyCode::Char('-'), false) => resize_inline(&mut session, &mut state, -1)?,
            (KeyCode::Char('l'), true) => session.force_redraw(),
            (KeyCode::Char('z'), false) => {
                session.suspend(&mut ())?;
                stop_this_process();
                session.resume(&mut ())?;
            }
            (KeyCode::Char('p'), false) => panic!("the example's panic key"),
            _ => {}
        }
    }
    session.close(&mut ())
}

fn render(frame: &mut Frame<'_>, state: &State, mode: &str) {
    let lines = vec![
        Line::from(format!("sap terminal example · {mode}")),
        Line::from(format!("last key: {}", state.last_key)),
        Line::from(format!("probe: {}", state.caps)),
        Line::from("f switch · + - height · ^L redraw · z suspend · p panic · q quit"),
    ];
    let block = Block::bordered();
    let inner = block.inner(frame.area());
    frame.render_widget(block, frame.area());
    frame.render_widget(Paragraph::new(lines), inner);
}

fn resize_inline(
    session: &mut TerminalSession<Crossterm>,
    state: &mut State,
    by: i16,
) -> io::Result<()> {
    state.inline_height = state.inline_height.saturating_add_signed(by).clamp(3, 20);
    if session.mode().is_inline() {
        session.switch(
            DisplayMode::Inline {
                height: state.inline_height,
            },
            &mut (),
        )?;
    }
    Ok(())
}

fn describe(key: KeyEvent) -> String {
    if key.modifiers.is_empty() {
        format!("{:?}", key.code)
    } else {
        format!("{:?} + {:?}", key.modifiers, key.code)
    }
}

/// Stops the process the way `Ctrl-Z` would, until the shell's `fg`. sap will do this with
/// `signal-hook`; the example asks `kill`.
fn stop_this_process() {
    let pid = std::process::id().to_string();
    let _ = Command::new("kill").args(["-TSTP", &pid]).status();
}
