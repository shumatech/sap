// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! A one-line text field (the filter bar, quick-find, prompts, the help search), on `tui-input`,
//! which edits by grapheme.
//!
//! The keymap sees keys first: in a text context printable keys come back unbound, and so do the
//! editing keys, which go to [`TextField::handle`]. `clear_line` and `delete_word` are keymap
//! actions, so they can be rebound, and go to [`TextField::apply`]. `delete_word` (`Ctrl-W`)
//! deletes back to a space, like a shell, so it takes one filter term; the word keys below stop at
//! punctuation too.
//!
//! Editing keys, besides typing: `Backspace` `Del`, `←` `→` (with Ctrl or Alt by word), `Home`
//! `End` (also `Ctrl-A` `Ctrl-E`), `Alt-B` `Alt-F` (by word), `Alt-Backspace` (delete a word
//! back), `Alt-D` (a word forward), `Ctrl-K` (to the end), `Ctrl-Y` (put back what was cut).

use ratatui::buffer::Buffer;
use std::ops::Range;

use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::widgets::Widget;
use tui_input::{Input, InputRequest};
use unicode_segmentation::UnicodeSegmentation;

use crate::keymap::{Action, Key, KeyChord, Mods};
use crate::theme::{StyleKey, Theme};

/// What a key or action did to the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    /// The text changed.
    Changed,
    /// Only the cursor moved.
    Moved,
    /// Nothing: not an editing key, or nothing to do (`Backspace` at the start).
    Unchanged,
}

/// A one-line text field.
#[derive(Debug, Clone, Default)]
pub struct TextField {
    input: Input,
}

impl TextField {
    /// An empty field.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A field holding `value`, with the cursor at its end.
    #[must_use]
    pub fn with_value(value: impl Into<String>) -> Self {
        Self {
            input: Input::new(value.into()),
        }
    }

    /// The text.
    #[must_use]
    pub fn value(&self) -> &str {
        self.input.value()
    }

    /// Replaces the text, with the cursor at its end.
    pub fn set_value(&mut self, value: impl Into<String>) {
        self.input = Input::new(value.into());
    }

    /// Empties the field.
    pub fn clear(&mut self) {
        self.input.reset();
    }

    /// The cursor's column within the text.
    #[must_use]
    pub fn cursor_column(&self) -> usize {
        self.input.visual_cursor()
    }

    /// Edits for `chord`: typing and the editing keys.
    pub fn handle(&mut self, chord: KeyChord) -> Edit {
        let request = request(chord);
        request.map_or(Edit::Unchanged, |request| self.request(request))
    }

    /// The text-field actions the keymap resolves: `clear_line` and `delete_word`.
    pub fn apply(&mut self, action: Action) -> Edit {
        match action {
            Action::ClearLine => self.request(InputRequest::DeleteLine),
            Action::DeleteWord => self.delete_term(),
            _ => Edit::Unchanged,
        }
    }

    /// Deletes back to the previous space, as a shell's `Ctrl-W` does, so one press takes a whole
    /// filter term (`year>1970`). `Alt-Backspace` stops at punctuation instead.
    fn delete_term(&mut self) -> Edit {
        let cursor = self.input.visual_cursor();
        let before: Vec<&str> = self
            .input
            .value()
            .graphemes(true)
            .scan(0, |column, grapheme| {
                let at = *column;
                *column += sap_core::text::width(grapheme);
                Some((at, grapheme))
            })
            .take_while(|&(at, _)| at < cursor)
            .map(|(_, grapheme)| grapheme)
            .collect();
        let blank = |grapheme: &str| grapheme.chars().all(char::is_whitespace);
        let spaces = before.iter().rev().take_while(|g| blank(g)).count();
        let word = before
            .iter()
            .rev()
            .skip(spaces)
            .take_while(|g| !blank(g))
            .count();
        let mut edit = Edit::Unchanged;
        for _ in 0..spaces + word {
            edit = self.request(InputRequest::DeletePrevChar);
        }
        edit
    }

    /// Inserts pasted text at the cursor. Line breaks and tabs become spaces, and other control
    /// characters are dropped: the field is one line.
    pub fn paste(&mut self, text: &str) -> Edit {
        let mut edit = Edit::Unchanged;
        for c in text.chars() {
            let c = if matches!(c, '\n' | '\r' | '\t') {
                ' '
            } else {
                c
            };
            if !c.is_control() && self.request(InputRequest::InsertChar(c)) == Edit::Changed {
                edit = Edit::Changed;
            }
        }
        edit
    }

    fn request(&mut self, request: InputRequest) -> Edit {
        match self.input.handle(request) {
            Some(changed) if changed.value => Edit::Changed,
            Some(changed) if changed.cursor => Edit::Moved,
            _ => Edit::Unchanged,
        }
    }

    /// How far the text is scrolled in a field `width` columns wide, so the cursor shows: the
    /// last column is kept for it at the end of the text.
    fn scroll(&self, width: u16) -> usize {
        self.input
            .visual_scroll(usize::from(width.saturating_sub(1)))
    }

    /// Where the cursor goes when the field is drawn in `area`.
    #[must_use]
    pub fn cursor_position(&self, area: Rect) -> Position {
        let column = self.cursor_column().saturating_sub(self.scroll(area.width));
        let column = u16::try_from(column).unwrap_or(u16::MAX);
        Position::new(
            area.x
                .saturating_add(column)
                .min(area.right().saturating_sub(1)),
            area.y,
        )
    }

    /// The field as a widget, with `placeholder` shown dim while it's empty.
    #[must_use]
    pub const fn widget<'a>(
        &'a self,
        theme: &'a Theme,
        placeholder: &'a str,
    ) -> TextFieldWidget<'a> {
        TextFieldWidget {
            field: self,
            theme,
            placeholder,
            marked: None,
        }
    }
}

/// The editing request for a chord, if it's an editing key.
fn request(chord: KeyChord) -> Option<InputRequest> {
    use InputRequest as R;
    let KeyChord { key, mods } = chord;
    let word = mods.contains(Mods::CTRL) || mods.contains(Mods::ALT);
    Some(match key {
        Key::Char(c) if mods.is_empty() => R::InsertChar(c),
        Key::Char('a') if mods == Mods::CTRL => R::GoToStart,
        Key::Char('e') if mods == Mods::CTRL => R::GoToEnd,
        Key::Char('k') if mods == Mods::CTRL => R::DeleteTillEnd,
        Key::Char('y') if mods == Mods::CTRL => R::Yank,
        Key::Char('b') if mods == Mods::ALT => R::GoToPrevWord,
        Key::Char('f') if mods == Mods::ALT => R::GoToNextWord,
        Key::Char('d') if mods == Mods::ALT => R::DeleteNextWord,
        Key::Backspace if word => R::DeletePrevWord,
        Key::Backspace => R::DeletePrevChar,
        Key::Delete if word => R::DeleteNextWord,
        Key::Delete => R::DeleteNextChar,
        Key::Left if word => R::GoToPrevWord,
        Key::Left => R::GoToPrevChar,
        Key::Right if word => R::GoToNextWord,
        Key::Right => R::GoToNextChar,
        Key::Home => R::GoToStart,
        Key::End => R::GoToEnd,
        _ => return None,
    })
}

/// A [`TextField`] drawn with a theme. Set the frame's cursor to
/// [`TextField::cursor_position`] to show where typing goes.
#[derive(Debug, Clone)]
pub struct TextFieldWidget<'a> {
    field: &'a TextField,
    theme: &'a Theme,
    placeholder: &'a str,
    marked: Option<(Range<usize>, Style)>,
}

impl TextFieldWidget<'_> {
    /// Draws the text in `span` (bytes, such as a filter error's) patched with `style`.
    #[must_use]
    pub fn marked(mut self, span: Range<usize>, style: Style) -> Self {
        self.marked = Some((span, style));
        self
    }
}

impl Widget for TextFieldWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.is_empty() {
            return;
        }
        let area = Rect { height: 1, ..area };
        let value = self.field.value();
        if value.is_empty() {
            buf.set_stringn(
                area.x,
                area.y,
                self.placeholder,
                usize::from(area.width),
                self.theme.style(StyleKey::TextDim),
            );
            return;
        }
        let text = self.theme.style(StyleKey::Text);
        let scroll = self.field.scroll(area.width);
        let mut column = 0;
        let mut x = area.x;
        for (at, grapheme) in value.grapheme_indices(true) {
            let width = sap_core::text::width(grapheme);
            if column >= scroll {
                let cells = u16::try_from(width).unwrap_or(u16::MAX);
                if x.saturating_add(cells) > area.right() {
                    break;
                }
                let style = match &self.marked {
                    Some((span, marked)) if span.contains(&at) => text.patch(*marked),
                    _ => text,
                };
                buf.set_string(x, area.y, grapheme, style);
                x += cells;
            }
            column += width;
        }
    }
}
