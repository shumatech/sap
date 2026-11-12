// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The mouse (DESIGN.md §3.2, A14): the left button and the wheel, in full screen only.

use std::time::Duration;

use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Position;

/// How soon a second press on the same cell makes a double click.
pub const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// What the mouse did, and where.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mouse {
    /// What it did.
    pub kind: MouseKind,
    /// The cell under the pointer.
    pub at: Position,
}

/// What the mouse did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseKind {
    /// The left button went down.
    Press,
    /// The pointer moved with the left button down.
    Drag,
    /// The left button came up.
    Release,
    /// A second press on the same cell soon after the first ([`DOUBLE_CLICK`]), in place of
    /// that press. The screen makes these.
    DoubleClick,
    /// The wheel turned up a notch.
    ScrollUp,
    /// The wheel turned down a notch.
    ScrollDown,
}

impl Mouse {
    /// `kind` at column `x`, row `y`.
    #[must_use]
    pub const fn new(kind: MouseKind, x: u16, y: u16) -> Self {
        Self {
            kind,
            at: Position { x, y },
        }
    }

    /// The same, as another kind.
    #[must_use]
    pub const fn with_kind(self, kind: MouseKind) -> Self {
        Self { kind, ..self }
    }

    /// The mouse event, or `None` for what sap doesn't use: the other buttons, moving with no
    /// button down, and the wheel sideways.
    #[must_use]
    pub const fn from_event(event: MouseEvent) -> Option<Self> {
        let kind = match event.kind {
            MouseEventKind::Down(MouseButton::Left) => MouseKind::Press,
            MouseEventKind::Drag(MouseButton::Left) => MouseKind::Drag,
            MouseEventKind::Up(MouseButton::Left) => MouseKind::Release,
            MouseEventKind::ScrollUp => MouseKind::ScrollUp,
            MouseEventKind::ScrollDown => MouseKind::ScrollDown,
            _ => return None,
        };
        Some(Self::new(kind, event.column, event.row))
    }
}

#[cfg(test)]
mod tests {
    use ratatui::crossterm::event::KeyModifiers;

    use super::*;

    fn event(kind: MouseEventKind) -> MouseEvent {
        MouseEvent {
            kind,
            column: 7,
            row: 3,
            modifiers: KeyModifiers::NONE,
        }
    }

    #[test]
    fn the_left_button_and_the_wheel_are_kept() {
        for (from, to) in [
            (MouseEventKind::Down(MouseButton::Left), MouseKind::Press),
            (MouseEventKind::Drag(MouseButton::Left), MouseKind::Drag),
            (MouseEventKind::Up(MouseButton::Left), MouseKind::Release),
            (MouseEventKind::ScrollUp, MouseKind::ScrollUp),
            (MouseEventKind::ScrollDown, MouseKind::ScrollDown),
        ] {
            assert_eq!(Mouse::from_event(event(from)), Some(Mouse::new(to, 7, 3)));
        }
    }

    #[test]
    fn the_rest_is_dropped() {
        for kind in [
            MouseEventKind::Down(MouseButton::Right),
            MouseEventKind::Drag(MouseButton::Middle),
            MouseEventKind::Up(MouseButton::Right),
            MouseEventKind::Moved,
            MouseEventKind::ScrollLeft,
            MouseEventKind::ScrollRight,
        ] {
            assert_eq!(Mouse::from_event(event(kind)), None, "{kind:?}");
        }
    }
}
