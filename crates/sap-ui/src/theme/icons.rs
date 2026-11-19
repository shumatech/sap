// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The glyphs that mark state (`ui.icons`, DESIGN.md §3.4): play state, repeat, scanning and the
//! row marks in lists.

/// Which glyphs to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IconSet {
    /// Unicode symbols that most fonts have.
    #[default]
    Unicode,
    /// Plain ASCII, for limited fonts.
    Ascii,
    /// Nerd Font glyphs for the play state, repeat and scanning. They need a Nerd Font, and the
    /// "Mono" variant keeps them one cell wide.
    Nerd,
}

/// The glyphs for one [`IconSet`]. Each is one cell wide, except the ASCII play states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Icons {
    /// Playing.
    pub playing: &'static str,
    /// Paused.
    pub paused: &'static str,
    /// Stopped.
    pub stopped: &'static str,
    /// Repeat is on (followed by `all` or `one`).
    pub repeat: &'static str,
    /// A source is being scanned.
    pub scanning: &'static str,
    /// Tags are being written (DESIGN.md §3.6a).
    pub writing: &'static str,
    /// The gutter mark of the selected row in the focused pane, and of marked rows.
    pub selected: &'static str,
    /// The selected row in an unfocused pane.
    pub selected_blur: &'static str,
    /// A queue entry whose file is missing.
    pub missing: &'static str,
    /// The cursor's row inside a block selection.
    pub cursor: &'static str,
    /// Between the parts of a breadcrumb (`Pink Floyd › Wish You Were Here`).
    pub breadcrumb: &'static str,
    /// A playlist opened from outside the playlist directory.
    pub external: &'static str,
    /// A change not written yet (a setting, a playlist's lines).
    pub unsaved: &'static str,
    /// Either side of the value under the cursor in Settings, the keys that change it.
    pub value_arrows: (&'static str, &'static str),
}

impl Icons {
    /// The Unicode set.
    pub const UNICODE: Self = Self {
        playing: "▶",
        paused: "‖",
        stopped: "■",
        repeat: "⇄",
        scanning: "↻",
        writing: "✎",
        selected: "▌",
        selected_blur: "▸",
        missing: "!",
        cursor: "›",
        breadcrumb: "›",
        external: "↗",
        unsaved: "●",
        value_arrows: ("‹", "›"),
    };

    /// The ASCII set.
    pub const ASCII: Self = Self {
        playing: ">",
        paused: "||",
        stopped: "[]",
        repeat: "@",
        scanning: "*",
        writing: "~",
        selected: "|",
        selected_blur: ">",
        missing: "!",
        cursor: "*",
        breadcrumb: ">",
        external: "^",
        unsaved: "*",
        value_arrows: ("<", ">"),
    };

    /// The Nerd Font set: Font Awesome play, pause, stop, refresh and pencil, and arrows each way for
    /// repeat, as the Unicode set's `⇄`, with the Unicode row marks.
    pub const NERD: Self = Self {
        playing: "\u{f04b}",
        paused: "\u{f04c}",
        stopped: "\u{f04d}",
        repeat: "\u{f0b6}",
        scanning: "\u{f021}",
        writing: "\u{f040}",
        ..Self::UNICODE
    };

    /// The glyphs for `set`.
    #[must_use]
    pub const fn new(set: IconSet) -> Self {
        match set {
            IconSet::Unicode => Self::UNICODE,
            IconSet::Ascii => Self::ASCII,
            IconSet::Nerd => Self::NERD,
        }
    }
}

impl Default for Icons {
    fn default() -> Self {
        Self::UNICODE
    }
}
