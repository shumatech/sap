// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Dialogs (DESIGN.md §3.12): a yes-or-no question, and a one-line prompt. Each is drawn
//! centered over the manager area, with its keys on its last line, named from the keymap so
//! rebound keys show.
//!
//! ```text
//! ┏ Remove source? ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
//! ┃                                                            ┃
//! ┃  Remove ~/Downloads/Bandcamp (412 tracks) from sources?    ┃
//! ┃  Its tracks leave the library; copies on other sources     ┃
//! ┃  take their place. Files on disk are not touched.          ┃
//! ┃                                                            ┃
//! ┃                 y remove      n / Esc cancel               ┃
//! ┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
//! ```

use std::fmt::Write as _;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use sap_core::text::{ellipsize_end, width, wrap};

use super::overlay::{OverlayFrame, centered};
use super::text_field::{Edit, TextField};
use crate::component::ViewCtx;
use crate::keymap::{Action, KeyChord, KeyContext};
use crate::theme::StyleKey;

/// A dialog's inner width at least, as in the mockups.
const MIN_INNER_WIDTH: u16 = 60;

/// Columns before a line's text.
const MARGIN: usize = 2;

/// What a key did to a dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// Nothing yet: it's still open.
    Open,
    /// Confirmed, or (a prompt) accepted with this text.
    Yes(String),
    /// Cancelled.
    No,
}

/// A yes-or-no question (`Confirm` context): only `y` confirms, so a reflexive `⏎` can't.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmDialog {
    title: String,
    lines: Vec<String>,
    verb: String,
}

impl ConfirmDialog {
    /// A dialog called `title` saying `lines`, whose confirm key is labelled `verb` (`remove`).
    #[must_use]
    pub fn new(title: impl Into<String>, lines: Vec<String>, verb: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            lines,
            verb: verb.into(),
        }
    }

    /// Its title.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Where its keys are looked up.
    #[must_use]
    pub const fn context(&self) -> KeyContext {
        KeyContext::Confirm
    }

    /// What `action` answers.
    #[must_use]
    pub const fn handle(&self, action: Action) -> Answer {
        match action {
            Action::Confirm => Answer::Yes(String::new()),
            Action::Cancel | Action::Back => Answer::No,
            _ => Answer::Open,
        }
    }

    /// Draws it centered over `area`.
    pub fn render(&self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        let keys = format!(
            "{} {}      {} cancel",
            keys_of(ctx, Action::Confirm),
            self.verb,
            keys_of(ctx, Action::Cancel)
        );
        let mut rows: Vec<(String, Style)> = vec![(String::new(), Style::new())];
        let text = ctx.theme.style(StyleKey::Text);
        rows.extend(self.lines.iter().map(|line| (line.clone(), text)));
        rows.push((String::new(), Style::new()));
        render_box(frame, area, ctx, &self.title, &rows, &keys);
    }
}

/// A one-line prompt (`Prompt` context): `⏎` accepts the text, `Esc` cancels. Its hint wraps
/// over as many lines as it needs.
#[derive(Debug, Clone)]
pub struct PromptDialog {
    title: String,
    label: String,
    hint: String,
    verb: String,
    field: TextField,
    /// Why the text wasn't taken, shown in the hint's place until it's edited.
    error: Option<String>,
    /// Whether the text is only shown: nothing edits it, and `⏎` closes as `Esc` does.
    read_only: bool,
    /// Another key shown after its own: the action, the context its key is looked up in, and
    /// what it's called.
    extra: Option<(Action, KeyContext, String)>,
}

impl PromptDialog {
    /// A prompt called `title` asking for `label`, holding `value`, with `hint` under it; its
    /// accept key is labelled `verb`.
    #[must_use]
    pub fn new(
        title: impl Into<String>,
        label: impl Into<String>,
        value: impl Into<String>,
        hint: impl Into<String>,
        verb: impl Into<String>,
    ) -> Self {
        Self {
            title: title.into(),
            label: label.into(),
            hint: hint.into(),
            verb: verb.into(),
            field: TextField::with_value(value),
            error: None,
            read_only: false,
            extra: None,
        }
    }

    /// The prompt with `action`'s key (looked up in `context`) shown after its own, called
    /// `label`.
    #[must_use]
    pub fn with_key(
        mut self,
        action: Action,
        context: KeyContext,
        label: impl Into<String>,
    ) -> Self {
        self.extra = Some((action, context, label.into()));
        self
    }

    /// The prompt with its text only shown, for something that can't be changed: its hint says
    /// why.
    #[must_use]
    pub const fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    /// Replaces the hint under the field, as what's typed changes what it says.
    pub fn set_hint(&mut self, hint: impl Into<String>) {
        self.hint = hint.into();
    }

    /// Says why the text wasn't taken, in the hint's place, until it's edited.
    pub fn refuse(&mut self, error: impl Into<String>) {
        self.error = Some(error.into());
    }

    /// Its title.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The text typed so far.
    #[must_use]
    pub fn value(&self) -> &str {
        self.field.value()
    }

    /// Where its keys are looked up.
    #[must_use]
    pub const fn context(&self) -> KeyContext {
        KeyContext::Prompt
    }

    /// What `action` answers; the text-field actions edit.
    pub fn handle(&mut self, action: Action) -> Answer {
        match action {
            Action::Submit if self.read_only => Answer::No,
            Action::Submit => Answer::Yes(self.field.value().to_owned()),
            Action::Back | Action::Cancel => Answer::No,
            _ if self.read_only => Answer::Open,
            _ => {
                if self.field.apply(action) == Edit::Changed {
                    self.error = None;
                }
                Answer::Open
            }
        }
    }

    /// A key typed into the field.
    pub fn key(&mut self, chord: KeyChord) {
        if !self.read_only && self.field.handle(chord) == Edit::Changed {
            self.error = None;
        }
    }

    /// Draws it centered over `area`, with the terminal cursor in the field.
    pub fn render(&self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        let theme = ctx.theme;
        let back = key_in(ctx, KeyContext::Prompt, Action::Back);
        let mut keys = if self.read_only {
            format!("{back} close")
        } else {
            format!(
                "{} {}      {back} cancel",
                key_in(ctx, KeyContext::Prompt, Action::Submit),
                self.verb,
            )
        };
        if let Some((action, context, label)) = &self.extra {
            let _ = write!(keys, "      {} {label}", key_in(ctx, *context, *action));
        }
        let label = format!("{} ▏", self.label);
        let (hint, hint_style) = match &self.error {
            Some(error) => (error, theme.style(StyleKey::TextError)),
            None => (&self.hint, theme.style(StyleKey::TextDim)),
        };
        let room = usize::from(MIN_INNER_WIDTH) - 2 * MARGIN;
        let mut rows = vec![
            (String::new(), Style::new()),
            // The field is drawn over this row.
            (label.clone(), theme.style(StyleKey::FilterPromptFocused)),
        ];
        rows.extend(wrap(hint, room).into_iter().map(|line| (line, hint_style)));
        rows.push((String::new(), Style::new()));
        let inner = render_box(frame, area, ctx, &self.title, &rows, &keys);
        if inner.height < 2 {
            return;
        }
        let x = inner.x + u16::try_from(MARGIN + width(&label)).unwrap_or(u16::MAX);
        let field = Rect {
            x: x.min(inner.right()),
            y: inner.y + 1,
            width: inner.right().saturating_sub(x).saturating_sub(1),
            height: 1,
        };
        if self.read_only {
            let room = usize::from(field.width);
            frame.buffer_mut().set_stringn(
                field.x,
                field.y,
                ellipsize_end(self.field.value(), room),
                room,
                theme.style(StyleKey::TextDim),
            );
            return;
        }
        frame.render_widget(self.field.widget(theme, ""), field);
        if !field.is_empty() {
            frame.set_cursor_position(self.field.cursor_position(field));
        }
    }
}

/// Every single key bound to `action` in the `Confirm` context, as `n / Esc`.
fn keys_of(ctx: &ViewCtx<'_>, action: Action) -> String {
    ctx.keymap
        .binding(KeyContext::Confirm, action)
        .map(|binding| {
            binding
                .keys
                .iter()
                .filter(|keys| keys.len() == 1)
                .map(|keys| keys[0].label(ctx.ui.keys))
                .collect::<Vec<_>>()
                .join(" / ")
        })
        .unwrap_or_default()
}

fn key_in(ctx: &ViewCtx<'_>, context: KeyContext, action: Action) -> String {
    crate::screen::key_label_in(ctx, context, action)
}

/// Draws the box: `rows` at the margin, then `keys` centered on the last line. Its inner area is
/// the answer.
fn render_box(
    frame: &mut Frame<'_>,
    area: Rect,
    ctx: &ViewCtx<'_>,
    title: &str,
    rows: &[(String, Style)],
    keys: &str,
) -> Rect {
    let longest = rows
        .iter()
        .map(|(line, _)| width(line) + 2 * MARGIN)
        .chain([width(title) + 4, width(keys) + 2 * MARGIN])
        .max()
        .unwrap_or(0);
    let inner_width = u16::try_from(longest)
        .unwrap_or(u16::MAX)
        .max(MIN_INNER_WIDTH);
    let height = u16::try_from(rows.len() + 1).unwrap_or(u16::MAX) + 2;
    let outer = centered(area, inner_width + 2, height);
    frame.render_widget(&OverlayFrame::new(title, ctx.theme), outer);
    let inner = OverlayFrame::inner(outer);
    let buf = frame.buffer_mut();
    let room = usize::from(inner.width).saturating_sub(2 * MARGIN);
    let x = inner.x + u16::try_from(MARGIN).unwrap_or(0);
    for ((line, style), y) in rows.iter().zip(inner.y..inner.bottom()) {
        buf.set_stringn(x, y, ellipsize_end(line, room), room, *style);
    }
    let y = inner.y + u16::try_from(rows.len()).unwrap_or(u16::MAX);
    if y < inner.bottom() {
        let keys = ellipsize_end(keys, usize::from(inner.width));
        let keys_width = u16::try_from(width(&keys)).unwrap_or(inner.width);
        let kx = inner.x + inner.width.saturating_sub(keys_width) / 2;
        buf.set_string(kx, y, keys, ctx.theme.style(StyleKey::Text));
    }
    inner
}
