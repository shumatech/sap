// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! One key press with its modifiers: from crossterm, from config text, and for display.

use std::fmt::{self, Write as _};
use std::str::FromStr;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// A key, without modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    /// A character, with shift already applied (`K`, `>`). Space is `Char(' ')`.
    Char(char),
    /// Enter.
    Enter,
    /// Escape.
    Esc,
    /// Tab (`Shift-Tab` is this with shift).
    Tab,
    /// Backspace.
    Backspace,
    /// Delete.
    Delete,
    /// Insert.
    Insert,
    /// Up arrow.
    Up,
    /// Down arrow.
    Down,
    /// Left arrow.
    Left,
    /// Right arrow.
    Right,
    /// Home.
    Home,
    /// End.
    End,
    /// Page up.
    PageUp,
    /// Page down.
    PageDown,
    /// A function key, `F1` to `F24`.
    F(u8),
}

/// Modifier keys, as bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Mods(u8);

impl Mods {
    /// None.
    pub const NONE: Self = Self(0);
    /// Control.
    pub const CTRL: Self = Self(1);
    /// Alt (Option, Meta).
    pub const ALT: Self = Self(1 << 1);
    /// Shift. Never set with [`Key::Char`]: the character carries it.
    pub const SHIFT: Self = Self(1 << 2);

    /// Both sets.
    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether every modifier in `other` is set.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether none are set.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }
}

/// A key and its modifiers, normalized so each press has one form: shift is folded into
/// characters (`Shift-k` is `K`), and `BackTab` is `Shift-Tab`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeyChord {
    /// The key.
    pub key: Key,
    /// Its modifiers.
    pub mods: Mods,
}

/// How a chord is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LabelStyle {
    /// For the help overlay: `Ctrl-R`, `Alt-↑`, `⇧↑`, `Space`, `⏎`.
    Long,
    /// For the help bar: `^R`, `Alt-↑`, `⇧↑`, `␣`, `⏎`.
    #[default]
    Short,
    /// Without symbols, for the ASCII icon set: `Ctrl-R`, `Alt-Up`, `Shift-Up`, `Space`, `Enter`.
    Ascii,
}

impl KeyChord {
    /// `key` with no modifiers.
    #[must_use]
    pub const fn new(key: Key) -> Self {
        Self {
            key,
            mods: Mods::NONE,
        }
    }

    /// A character with no modifiers.
    #[must_use]
    pub const fn char(c: char) -> Self {
        Self::new(Key::Char(c))
    }

    /// `key` with `mods`, normalized.
    #[must_use]
    pub fn with_mods(key: Key, mods: Mods) -> Self {
        let mut key = key;
        let mut mods = mods;
        if let Key::Char(c) = key
            && mods.contains(Mods::SHIFT)
        {
            mods = mods.without(Mods::SHIFT);
            if c.is_lowercase() {
                key = Key::Char(c.to_uppercase().next().unwrap_or(c));
            }
        }
        Self { key, mods }
    }

    /// `Ctrl-` and a lowercase character.
    #[must_use]
    pub const fn ctrl(c: char) -> Self {
        Self {
            key: Key::Char(c),
            mods: Mods::CTRL,
        }
    }

    /// `Ctrl-` and a key that isn't a character.
    #[must_use]
    pub const fn ctrl_key(key: Key) -> Self {
        Self {
            key,
            mods: Mods::CTRL,
        }
    }

    /// `Alt-` and `key`.
    #[must_use]
    pub const fn alt(key: Key) -> Self {
        Self {
            key,
            mods: Mods::ALT,
        }
    }

    /// `Shift-` and a key that isn't a character.
    #[must_use]
    pub const fn shift(key: Key) -> Self {
        Self {
            key,
            mods: Mods::SHIFT,
        }
    }

    /// Whether this types a character into a text field: a character with no Ctrl or Alt.
    #[must_use]
    pub const fn is_printable(self) -> bool {
        matches!(self.key, Key::Char(_)) && self.mods.is_empty()
    }

    /// The chord, shown in `style`.
    #[must_use]
    pub fn label(self, style: LabelStyle) -> String {
        let ascii = style == LabelStyle::Ascii;
        let mut text = String::new();
        if self.mods.contains(Mods::CTRL) {
            text.push_str(if style == LabelStyle::Short {
                "^"
            } else {
                "Ctrl-"
            });
        }
        if self.mods.contains(Mods::ALT) {
            text.push_str("Alt-");
        }
        if self.mods.contains(Mods::SHIFT) {
            text.push_str(if ascii { "Shift-" } else { "⇧" });
        }
        let name = match self.key {
            Key::Char(' ') if style == LabelStyle::Short => "␣",
            Key::Char(' ') => "Space",
            // Ctrl letters show in capitals, as is usual, so a shifted one says so.
            Key::Char(c) if self.mods.contains(Mods::CTRL) => {
                if c.is_uppercase() {
                    text.push_str(if ascii { "Shift-" } else { "⇧" });
                }
                text.extend(c.to_uppercase());
                return text;
            }
            Key::Char(c) => {
                text.push(c);
                return text;
            }
            Key::Enter if ascii => "Enter",
            Key::Enter => "⏎",
            Key::Esc => "Esc",
            Key::Tab => "Tab",
            Key::Backspace => "Backspace",
            Key::Delete => "Del",
            Key::Insert => "Ins",
            Key::Up if ascii => "Up",
            Key::Up => "↑",
            Key::Down if ascii => "Down",
            Key::Down => "↓",
            Key::Left if ascii => "Left",
            Key::Left => "←",
            Key::Right if ascii => "Right",
            Key::Right => "→",
            Key::Home => "Home",
            Key::End => "End",
            Key::PageUp => "PgUp",
            Key::PageDown => "PgDn",
            Key::F(n) => {
                let _ = write!(text, "F{n}");
                return text;
            }
        };
        text.push_str(name);
        text
    }
}

impl KeyChord {
    /// The chord for a key press, or `None` for keys no binding can name (media keys, lone
    /// modifiers, caps lock).
    #[must_use]
    pub fn from_event(event: KeyEvent) -> Option<Self> {
        let mut mods = Mods::NONE;
        for (from, to) in [
            (KeyModifiers::CONTROL, Mods::CTRL),
            (KeyModifiers::ALT, Mods::ALT),
            (KeyModifiers::SHIFT, Mods::SHIFT),
        ] {
            if event.modifiers.contains(from) {
                mods = mods.with(to);
            }
        }
        let key = match event.code {
            KeyCode::Char(c) => Key::Char(c),
            KeyCode::Enter => Key::Enter,
            KeyCode::Esc => Key::Esc,
            KeyCode::Tab => Key::Tab,
            KeyCode::BackTab => {
                mods = mods.with(Mods::SHIFT);
                Key::Tab
            }
            KeyCode::Backspace => Key::Backspace,
            KeyCode::Delete => Key::Delete,
            KeyCode::Insert => Key::Insert,
            KeyCode::Up => Key::Up,
            KeyCode::Down => Key::Down,
            KeyCode::Left => Key::Left,
            KeyCode::Right => Key::Right,
            KeyCode::Home => Key::Home,
            KeyCode::End => Key::End,
            KeyCode::PageUp => Key::PageUp,
            KeyCode::PageDown => Key::PageDown,
            KeyCode::F(n) => Key::F(n),
            _ => return None,
        };
        Some(Self::with_mods(key, mods))
    }
}

/// Why config text isn't a chord.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChordError {
    /// Nothing after the modifiers.
    #[error("no key in \"{0}\"")]
    Empty(String),
    /// Not a key name or a single character.
    #[error("unknown key \"{0}\"")]
    UnknownKey(String),
    /// `shift-` with a symbol: the shifted symbol depends on the keyboard.
    #[error("\"{0}\": write the shifted character instead of shift-")]
    ShiftedSymbol(String),
}

impl FromStr for KeyChord {
    type Err = ChordError;

    /// `ctrl-r`, `alt-up`, `shift-tab`, `K`, `-`, `space`, `f5`: modifiers are `ctrl-`, `alt-`
    /// and `shift-` in any case, key names are case-insensitive, and single characters are taken
    /// as they are.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let mut rest = text;
        let mut mods = Mods::NONE;
        loop {
            let lower = rest.to_ascii_lowercase();
            let found = [
                ("ctrl-", Mods::CTRL),
                ("alt-", Mods::ALT),
                ("shift-", Mods::SHIFT),
            ]
            .into_iter()
            .find(|(prefix, _)| lower.starts_with(prefix) && rest.len() > prefix.len());
            let Some((prefix, modifier)) = found else {
                break;
            };
            mods = mods.with(modifier);
            rest = &rest[prefix.len()..];
        }
        if rest.is_empty() {
            return Err(ChordError::Empty(text.to_owned()));
        }
        let mut chars = rest.chars();
        let key = if let (Some(c), None) = (chars.next(), chars.next()) {
            if mods.contains(Mods::SHIFT) && !c.is_alphabetic() {
                return Err(ChordError::ShiftedSymbol(text.to_owned()));
            }
            if mods.contains(Mods::CTRL) && !mods.contains(Mods::SHIFT) {
                // `ctrl-R` and `ctrl-r` are the same press.
                Key::Char(c.to_lowercase().next().unwrap_or(c))
            } else {
                Key::Char(c)
            }
        } else {
            named_key(&rest.to_ascii_lowercase())
                .ok_or_else(|| ChordError::UnknownKey(rest.to_owned()))?
        };
        Ok(Self::with_mods(key, mods))
    }
}

fn named_key(name: &str) -> Option<Key> {
    Some(match name {
        "space" => Key::Char(' '),
        "enter" | "return" => Key::Enter,
        "esc" | "escape" => Key::Esc,
        "tab" => Key::Tab,
        "backspace" => Key::Backspace,
        "delete" | "del" => Key::Delete,
        "insert" | "ins" => Key::Insert,
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" | "pgup" => Key::PageUp,
        "pagedown" | "pgdn" => Key::PageDown,
        _ => {
            let number: u8 = name.strip_prefix('f')?.parse().ok()?;
            if !(1..=24).contains(&number) {
                return None;
            }
            Key::F(number)
        }
    })
}

impl fmt::Display for KeyChord {
    /// The config form, which parses back: `ctrl-r`, `alt-up`, `shift-tab`, `K`, `space`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.mods.contains(Mods::CTRL) {
            f.write_str("ctrl-")?;
        }
        if self.mods.contains(Mods::ALT) {
            f.write_str("alt-")?;
        }
        if self.mods.contains(Mods::SHIFT) {
            f.write_str("shift-")?;
        }
        match self.key {
            Key::Char(' ') => f.write_str("space"),
            // `ctrl-R` reads as `ctrl-r`, so a shifted Ctrl letter is spelled out.
            Key::Char(c) if self.mods.contains(Mods::CTRL) && c.is_uppercase() => {
                write!(f, "shift-{}", c.to_lowercase())
            }
            Key::Char(c) => write!(f, "{c}"),
            Key::Enter => f.write_str("enter"),
            Key::Esc => f.write_str("esc"),
            Key::Tab => f.write_str("tab"),
            Key::Backspace => f.write_str("backspace"),
            Key::Delete => f.write_str("delete"),
            Key::Insert => f.write_str("insert"),
            Key::Up => f.write_str("up"),
            Key::Down => f.write_str("down"),
            Key::Left => f.write_str("left"),
            Key::Right => f.write_str("right"),
            Key::Home => f.write_str("home"),
            Key::End => f.write_str("end"),
            Key::PageUp => f.write_str("pageup"),
            Key::PageDown => f.write_str("pagedown"),
            Key::F(n) => write!(f, "f{n}"),
        }
    }
}

/// Parses a key sequence: chords separated by spaces (`g g`).
///
/// # Errors
///
/// When a chord doesn't parse, or there are none.
pub fn parse_sequence(text: &str) -> Result<Vec<KeyChord>, ChordError> {
    let chords = text
        .split_whitespace()
        .map(str::parse)
        .collect::<Result<Vec<KeyChord>, _>>()?;
    if chords.is_empty() {
        return Err(ChordError::Empty(text.to_owned()));
    }
    Ok(chords)
}
