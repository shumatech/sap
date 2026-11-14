// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Settings' chooser (DESIGN.md §3.9a): a setting's values in an overlay, each tried as the
//! cursor reaches it, so the screen behind shows it; `⏎` keeps one, `Esc` puts back the value
//! from before.
//!
//! ```text
//! ┏ Theme ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
//! ┃▌nord                                 ┃
//! ┃ default                              ┃
//! ┃ dusk             ~/.config/sap/themes┃
//! ┃                                      ┃
//! ┃       ⏎ keep      Esc cancel         ┃
//! ┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
//! ```

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use sap_core::text::{ellipsize_end, width};

use super::{Choice, SettingRow};
use crate::component::ViewCtx;
use crate::intent::{Intent, SettingEdit};
use crate::keymap::{Action, KeyContext};
use crate::mouse::Mouse;
use crate::screen::key_label_in;
use crate::theme::StyleKey;
use crate::widgets::{ListClick, ListRow, ListState, OverlayFrame, RichList, RowContext, centered};

/// Columns between a value and its detail.
const GAP: usize = 4;

/// What a key or click in the chooser did.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Outcome {
    /// The change to ask for, if any.
    pub intent: Option<Intent>,
    /// Whether the chooser closes.
    pub close: bool,
}

impl Outcome {
    const fn stay(intent: Option<Intent>) -> Self {
        Self {
            intent,
            close: false,
        }
    }
}

/// The chooser, open over Settings.
#[derive(Debug)]
pub(super) struct Chooser {
    key: &'static str,
    title: &'static str,
    choices: Vec<Choice>,
    /// The value before it opened: what `Esc` puts back, and what `u` goes back to.
    original: String,
    list: ListState,
}

impl Chooser {
    /// The chooser for `setting`, its value under the cursor; `None` when it has no list.
    pub(super) fn new(setting: &SettingRow) -> Option<Self> {
        if setting.choices.is_empty() {
            return None;
        }
        let mut list = ListState::default();
        let at = setting
            .choices
            .iter()
            .position(|choice| choice.value == setting.value)
            .unwrap_or(0);
        list.select(at, setting.choices.len());
        Some(Self {
            key: setting.key,
            title: setting.label,
            choices: setting.choices.clone(),
            original: setting.value.clone(),
            list,
        })
    }

    /// The value under the cursor, tried.
    fn try_selected(&self) -> Option<Intent> {
        let choice = self.choices.get(self.list.cursor())?;
        Some(Intent::Setting(SettingEdit::Try(
            self.key,
            choice.value.clone(),
        )))
    }

    fn keep(&self) -> Outcome {
        Outcome {
            intent: Some(Intent::Setting(SettingEdit::Keep(
                self.key,
                self.original.clone(),
            ))),
            close: true,
        }
    }

    /// A key: a move tries the value it reaches; `⏎` keeps it, `Esc` puts the first one back.
    /// `None` for a key it doesn't take.
    pub(super) fn handle(&mut self, action: Action) -> Option<Outcome> {
        let len = self.choices.len();
        let before = self.list.cursor();
        match action {
            Action::Up => self.list.up(len),
            Action::Down => self.list.down(len),
            Action::PageUp => self.list.page_up(),
            Action::PageDown => self.list.page_down(len),
            Action::Top => self.list.home(),
            Action::Bottom => self.list.end(len),
            Action::Activate => return Some(self.keep()),
            Action::Back => {
                return Some(Outcome {
                    intent: Some(Intent::Setting(SettingEdit::Try(
                        self.key,
                        self.original.clone(),
                    ))),
                    close: true,
                });
            }
            _ => return None,
        }
        let moved = self.list.cursor() != before;
        Some(Outcome::stay(if moved {
            self.try_selected()
        } else {
            None
        }))
    }

    /// A click tries the value there, a double click keeps it, and the wheel moves.
    pub(super) fn mouse(&mut self, mouse: Mouse) -> Outcome {
        let before = self.list.cursor();
        match self.list.mouse(mouse, self.choices.len()) {
            ListClick::Activate => self.keep(),
            ListClick::Missed => Outcome::stay(None),
            ListClick::Taken => {
                let moved = self.list.cursor() != before;
                Outcome::stay(if moved { self.try_selected() } else { None })
            }
        }
    }

    /// Draws the box centered over `area`.
    pub(super) fn render(&mut self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        let label = |context, action| key_label_in(ctx, context, action);
        let keys = format!(
            "{} keep      {} cancel",
            label(KeyContext::SettingsChooser, Action::Activate),
            label(KeyContext::SettingsChooser, Action::Back)
        );
        let widest = self
            .choices
            .iter()
            .map(|choice| {
                width(&choice.value) + choice.detail.as_deref().map_or(0, |d| GAP + width(d))
            })
            .chain([width(self.title) + 2, width(&keys)])
            .max()
            .unwrap_or(0);
        // A column each side for the gutter and a margin, and the frame.
        let box_width = u16::try_from(widest + 4).unwrap_or(u16::MAX);
        let rows = u16::try_from(self.choices.len()).unwrap_or(u16::MAX);
        // The rows, a blank line and the keys, in the frame.
        let box_height = rows.saturating_add(4).min(area.height.saturating_sub(2));
        let outer = centered(area, box_width, box_height);
        frame.render_widget(&OverlayFrame::new(self.title, ctx.theme), outer);
        let inner = OverlayFrame::inner(outer);
        if inner.height < 3 || inner.width < 4 {
            return;
        }
        let list_area = Rect {
            height: inner.height - 2,
            width: inner.width - 1,
            ..inner
        };
        let rows: Vec<ChoiceRow<'_>> = self.choices.iter().map(ChoiceRow).collect();
        let list = RichList::new(&rows, ctx.theme, ctx.icons).focused(true);
        frame.render_stateful_widget(list, list_area, &mut self.list);
        let room = usize::from(inner.width);
        let keys = ellipsize_end(&keys, room);
        let x = inner.x + u16::try_from((room - width(&keys)) / 2).unwrap_or(0);
        frame.buffer_mut().set_stringn(
            x,
            inner.bottom() - 1,
            keys,
            room,
            ctx.theme.style(StyleKey::TextDim),
        );
    }
}

/// A value as a row: the value, and its detail at the right.
struct ChoiceRow<'a>(&'a Choice);

impl ListRow for ChoiceRow<'_> {
    fn height(&self) -> u16 {
        1
    }

    fn render(&self, area: Rect, buf: &mut Buffer, context: &RowContext<'_>) {
        let theme = context.theme;
        let room = usize::from(area.width);
        buf.set_stringn(
            area.x,
            area.y,
            ellipsize_end(&self.0.value, room),
            room,
            theme.style(StyleKey::Text),
        );
        if let Some(detail) = &self.0.detail {
            let used = width(&self.0.value) + GAP;
            if used < room {
                let shown = ellipsize_end(detail, room - used);
                let x = area.right() - u16::try_from(width(&shown)).unwrap_or(0);
                buf.set_stringn(
                    x,
                    area.y,
                    shown,
                    room - used,
                    theme.style(StyleKey::TextDim),
                );
            }
        }
    }
}
