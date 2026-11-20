// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Settings mode (DESIGN.md §3.9a): the config keys people change most, in groups, with what
//! each does in a footer.
//!
//! ```text
//! ┏ Settings ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
//! ┃ Appearance                                                                                   ┃
//! ┃▌ Theme                      default                                                          ┃
//! ┃  Icons                      unicode            ▶ ⏸ ■ ⇄                                       ┃
//! ┃  Progress bars              dots               ━━━━━━━━━━━━●·······                          ┃
//! ┃ Inline player                                                                                ┃
//! ┃  Start in                   last                                                        ↻    ┃
//! ┣━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┫
//! ┃ The theme: a built-in name or a file in the themes directory, without ".toml".               ┃
//! ┃ ui.theme · default "default" · applies now                                                   ┃
//! ┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━ 1/24 · ~/.config/sap/config.toml ━┛
//! ```
//!
//! The rows come from the app through [`ViewCtx::settings`], which knows the config; the view
//! knows only what to show. A group's name is drawn above its first setting, as part of that row
//! ([`ListRow::heading`]), so the cursor never lands on it.

mod chooser;
#[cfg(test)]
mod tests;

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::Widget as _;
use sap_core::text::{ellipsize_end, width};
use unicode_segmentation::UnicodeSegmentation as _;

use self::chooser::Chooser;
use crate::component::{Component, Handled, ViewCtx};
use crate::intent::{Intent, SettingEdit};
use crate::keymap::{Action, KeyChord, KeyContext};
use crate::mouse::Mouse;
use crate::theme::StyleKey;
use crate::widgets::{
    Answer, Borders, ListClick, ListRow, ListState, Pane, PaneFrame, ProgressBar, PromptDialog,
    QuickFind, RichList, RowContext, put_found,
};

/// Below this width the samples go and the footer is one row.
const NARROW: u16 = 60;

/// The fewest rows the list keeps before the footer is left out.
const LIST_MIN_ROWS: u16 = 3;

/// The sample progress bar's width.
const SAMPLE_BAR: u16 = 20;

/// Columns between the label, value and sample columns.
const GAP: u16 = 2;

/// When a change to a setting takes effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applies {
    /// At once.
    Now,
    /// The next time sap starts.
    NextStart,
    /// At the next rescan of a source.
    NextRescan,
}

impl Applies {
    /// As the footer says it.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::Now => "applies now",
            Self::NextStart => "applies the next time sap starts",
            Self::NextRescan => "applies at the next rescan",
        }
    }
}

/// What's shown beside a setting's value, to show what it does.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Sample {
    /// Nothing.
    #[default]
    None,
    /// Some text.
    Text(String),
    /// The icons in use.
    Icons,
    /// A progress bar in the style in use.
    Progress,
}

/// How a setting's value changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingKind {
    /// On or off: `⏎` flips it, as `→` and `←` do.
    Toggle,
    /// One of a list: `→` and `←` step through it, `⏎` opens the chooser.
    Choice,
    /// A duration: `→` and `←` step along a ladder, `⏎` types one.
    Duration,
    /// Any text (a command): `⏎` types it, and `→` and `←` do nothing.
    Text,
    /// Not changed here (yet).
    Fixed,
}

/// One of a setting's values, for the chooser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// The value, as the config file spells it.
    pub value: String,
    /// Where it comes from, when that's worth saying (a user theme's directory).
    pub detail: Option<String>,
}

/// One setting, as the app gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingRow {
    /// Its key in the config file (`ui.theme`).
    pub key: &'static str,
    /// The group it's listed under (`Appearance`).
    pub group: &'static str,
    /// What it's called (`Theme`).
    pub label: &'static str,
    /// Its value, as shown.
    pub value: String,
    /// Its default, as shown.
    pub default: String,
    /// What it does: the config file's comment for it.
    pub description: String,
    /// When a change takes effect.
    pub applies: Applies,
    /// What's shown beside the value.
    pub sample: Sample,
    /// How its value changes.
    pub kind: SettingKind,
    /// Whether it's been changed from the config file's value, the change not written yet.
    pub unsaved: bool,
    /// What holds it for this run (`--theme dusk this run`), shown in the sample's place.
    pub note: Option<String>,
    /// Its values, for the chooser (`⏎` on a choice); none for the rest.
    pub choices: Vec<Choice>,
    /// A line the footer adds under the description, and the prompt shows under the field (the
    /// variables a command gets).
    pub hint: Option<&'static str>,
}

/// The Settings view.
#[derive(Debug)]
pub struct SettingsView {
    /// The config file, as shown in the bottom border.
    file: String,
    list: ListState,
    find: QuickFind,
    /// The chooser, while it's open.
    chooser: Option<Chooser>,
    /// The prompt for a duration or a text, and the setting's key and kind, while it's open.
    prompt: Option<(&'static str, SettingKind, PromptDialog)>,
}

impl SettingsView {
    /// The view, showing that the settings are written to `file`.
    #[must_use]
    pub fn new(file: String) -> Self {
        Self {
            file,
            list: ListState::default(),
            find: QuickFind::new(),
            chooser: None,
            prompt: None,
        }
    }

    /// A key while the prompt is open: `⏎` takes a text as it is, or a duration the config file
    /// would (`1m 30s`), and closes, or says why it can't.
    fn handle_prompt(&mut self, action: Action) -> Handled {
        let Some((key, kind, prompt)) = &mut self.prompt else {
            return Handled::Ignored;
        };
        match prompt.handle(action) {
            Answer::Open => Handled::Consumed,
            Answer::No => {
                self.prompt = None;
                Handled::Consumed
            }
            Answer::Yes(text) if *kind == SettingKind::Text => {
                let key = *key;
                self.prompt = None;
                Handled::Intent(Intent::Setting(SettingEdit::Set(key, text)))
            }
            Answer::Yes(text) => match humantime::parse_duration(text.trim()) {
                Ok(duration) => {
                    let key = *key;
                    self.prompt = None;
                    let value = humantime::format_duration(duration).to_string();
                    Handled::Intent(Intent::Setting(SettingEdit::Set(key, value)))
                }
                Err(error) => {
                    prompt.refuse(format!("Not a duration: {error}"));
                    Handled::Consumed
                }
            },
        }
    }

    /// Whether the chooser is open.
    #[must_use]
    pub const fn choosing(&self) -> bool {
        self.chooser.is_some()
    }

    /// What the chooser did: its intent, and closed if it's done.
    fn chosen(&mut self, outcome: chooser::Outcome) -> Handled {
        if outcome.close {
            self.chooser = None;
        }
        outcome.intent.map_or(Handled::Consumed, Handled::Intent)
    }

    /// The key of the setting under the cursor.
    #[must_use]
    pub fn selected<'a>(&self, ctx: &ViewCtx<'a>) -> Option<&'a SettingRow> {
        self.find
            .row_at(&self.list)
            .and_then(|row| ctx.settings.get(row))
    }

    /// The rows shown: every setting, or quick-find's matches.
    fn shown(&self, ctx: &ViewCtx<'_>) -> usize {
        self.find
            .matches()
            .map_or(ctx.settings.len(), <[usize]>::len)
    }

    /// The intent for an edit `action` on the setting under the cursor, if it takes one.
    fn edit(&self, action: Action, ctx: &ViewCtx<'_>) -> Option<Intent> {
        if action == Action::Undo {
            return Some(Intent::Setting(SettingEdit::Undo));
        }
        let setting = self
            .selected(ctx)
            .filter(|setting| setting.kind != SettingKind::Fixed)?;
        let key = setting.key;
        Some(Intent::Setting(match action {
            Action::NextValue | Action::PreviousValue if setting.kind == SettingKind::Text => {
                return None;
            }
            Action::NextValue => SettingEdit::Next(key),
            Action::PreviousValue => SettingEdit::Previous(key),
            Action::Activate if setting.kind == SettingKind::Toggle => SettingEdit::Next(key),
            Action::ResetSetting => SettingEdit::Reset(key),
            _ => return None,
        }))
    }

    /// A key while typing a quick-find query.
    fn handle_find(&mut self, action: Action, ctx: &ViewCtx<'_>) -> Handled {
        let rows = rows(ctx, false, None);
        match action {
            Action::Submit => self.find.keep(),
            Action::Back => self.find.close(&mut self.list),
            Action::Up => self.list.up(self.shown(ctx)),
            Action::Down => self.list.down(self.shown(ctx)),
            Action::ClearLine | Action::DeleteWord => {
                self.find.apply(action, &rows, &mut self.list);
            }
            _ => return Handled::Ignored,
        }
        Handled::Consumed
    }

    /// The footer under the list: a rule, what the cursor's setting does, its hint if it has one,
    /// and its key, default and when it applies (all but the first left out when `narrow`).
    fn render_footer(&self, frame: &mut Frame<'_>, area: Rect, narrow: bool, ctx: &ViewCtx<'_>) {
        let theme = ctx.theme;
        let buf = frame.buffer_mut();
        let rule = area.y;
        let (symbol, style) = match ctx.ui.borders {
            Borders::Full => ("━", theme.style(StyleKey::BorderFocused)),
            Borders::Minimal => ("─", theme.style(StyleKey::Border)),
        };
        for x in area.left()..area.right() {
            if let Some(cell) = buf.cell_mut(Position::new(x, rule)) {
                cell.set_symbol(symbol).set_style(style);
            }
        }
        if ctx.ui.borders == Borders::Full && area.x > 0 {
            // Joined to the pane's border either side.
            for (x, symbol) in [(area.x - 1, "┣"), (area.right(), "┫")] {
                if let Some(cell) = buf.cell_mut(Position::new(x, rule)) {
                    cell.set_symbol(symbol).set_style(style);
                }
            }
        }
        let Some(setting) = self.selected(ctx) else {
            return;
        };
        let text = Rect {
            x: area.x + 1,
            width: area.width.saturating_sub(2),
            y: rule + 1,
            height: 1,
        };
        put(buf, text, &setting.description, theme.style(StyleKey::Text));
        let mut details_y = rule + 2;
        if let Some(hint) = setting.hint.filter(|_| !narrow && area.height > 3) {
            put(
                buf,
                Rect {
                    y: details_y,
                    ..text
                },
                hint,
                theme.style(StyleKey::SettingsSample),
            );
            details_y += 1;
        }
        if !narrow && area.bottom() > details_y {
            let details = format!(
                "{} · default \"{}\" · {}",
                setting.key,
                setting.default,
                setting.applies.text()
            );
            put(
                buf,
                Rect {
                    y: details_y,
                    ..text
                },
                &details,
                theme.style(StyleKey::TextDim),
            );
        }
    }
}

/// The settings as rows, each first of its group with the group's name above it (unless
/// `narrowed`, when they're in quick-find's order), the one at `cursor` showing the keys that
/// change it.
fn rows<'a>(ctx: &'a ViewCtx<'a>, narrowed: bool, cursor: Option<usize>) -> Vec<Row<'a>> {
    let settings = ctx.settings;
    let label_width = settings
        .iter()
        .map(|setting| text_width(setting.label))
        .max()
        .unwrap_or(0);
    // A text (a command) is cut to fit instead of pushing every sample over.
    let value_width = settings
        .iter()
        .filter(|setting| setting.kind != SettingKind::Text)
        .map(|setting| text_width(&setting.value))
        .max()
        .unwrap_or(0);
    settings
        .iter()
        .enumerate()
        .map(|(index, setting)| {
            let first = index == 0 || settings[index - 1].group != setting.group;
            Row {
                setting,
                heading: (first && !narrowed).then_some(setting.group),
                selected: cursor == Some(index),
                search: format!("{} {} {}", setting.label, setting.value, setting.key),
                label_width,
                value_width,
                ctx,
            }
        })
        .collect()
}

/// A setting as a list row, with what it needs to draw.
struct Row<'a> {
    setting: &'a SettingRow,
    /// Its group's name, drawn above it when it's the first of its group.
    heading: Option<&'static str>,
    /// Whether it's under the cursor, its value between `‹ ›`.
    selected: bool,
    /// What quick-find matches: the label, the value, then the key.
    search: String,
    label_width: u16,
    value_width: u16,
    ctx: &'a ViewCtx<'a>,
}

impl Row<'_> {
    /// Where the sample starts, from the row's left: after the value and its ` ›`.
    const fn sample_x(&self) -> u16 {
        1 + self.label_width + GAP + self.value_width + 2 + GAP
    }

    /// The value on `area`, between `‹ ›` under the cursor unless the arrows don't change it, its
    /// quick-find matches (counted from `skip`, after the label) lit; a dim `none` for an empty
    /// text.
    fn render_value(&self, area: Rect, buf: &mut Buffer, context: &RowContext<'_>, skip: u32) {
        let theme = context.theme;
        let setting = self.setting;
        if area.is_empty() {
            return;
        }
        if setting.kind == SettingKind::Text && setting.value.is_empty() {
            put(buf, area, "none", theme.style(StyleKey::TextDim));
            return;
        }
        let style = theme.style(StyleKey::SettingsValue);
        let arrows =
            self.selected && !matches!(setting.kind, SettingKind::Fixed | SettingKind::Text);
        if arrows && area.x >= 2 {
            let (left, right) = context.icons.value_arrows;
            buf.set_string(area.x - 2, area.y, left, style);
            let after = area.x + text_width(&setting.value) + 1;
            if after < area.right() {
                buf.set_string(after, area.y, right, style);
            }
        }
        let len = u32::try_from(setting.value.graphemes(true).count()).unwrap_or(u32::MAX);
        let highlights: Vec<u32> = context
            .highlights
            .iter()
            .filter_map(|&at| at.checked_sub(skip))
            .filter(|&at| at < len)
            .collect();
        put_found(
            buf,
            area.x,
            area.y,
            area.right(),
            &setting.value,
            style,
            &highlights,
            theme.style(StyleKey::ListMatch),
        );
    }

    fn render_sample(&self, area: Rect, buf: &mut Buffer) {
        let theme = self.ctx.theme;
        let style = theme.style(StyleKey::SettingsSample);
        if let Some(note) = &self.setting.note {
            put(buf, area, note, theme.style(StyleKey::TextDim));
            return;
        }
        match &self.setting.sample {
            Sample::None => {}
            Sample::Text(text) => put(buf, area, text, style),
            Sample::Icons => {
                let icons = self.ctx.icons;
                let text = format!(
                    "{} {} {} {}",
                    icons.playing, icons.paused, icons.stopped, icons.repeat
                );
                put(buf, area, &text, style);
            }
            Sample::Progress => {
                let bar = Rect {
                    width: area.width.min(SAMPLE_BAR),
                    ..area
                };
                ProgressBar::new(0.6, self.ctx.ui.progress, theme).render(bar, buf);
            }
        }
    }
}

impl ListRow for Row<'_> {
    fn height(&self) -> u16 {
        1 + u16::from(self.heading.is_some())
    }

    fn heading(&self) -> u16 {
        u16::from(self.heading.is_some())
    }

    fn search_text(&self) -> &str {
        &self.search
    }

    fn render(&self, area: Rect, buf: &mut Buffer, context: &RowContext<'_>) {
        let theme = context.theme;
        let mut line = Rect { height: 1, ..area };
        if let Some(group) = self.heading {
            put(buf, line, group, theme.style(StyleKey::SettingsGroup));
            line.y += 1;
            if line.y >= area.bottom() {
                return;
            }
        }
        let setting = self.setting;
        let label_len = u32::try_from(setting.label.graphemes(true).count()).unwrap_or(u32::MAX);
        let matched = theme.style(StyleKey::ListMatch);
        let label_x = line.x + 1;
        let value_x = label_x + self.label_width + GAP;
        let right = line.right();
        // At the right edge: a change not written yet, else one that waits.
        let marker = if setting.unsaved {
            Some(context.icons.unsaved)
        } else {
            (setting.applies != Applies::Now).then_some(context.icons.scanning)
        };
        // A text keeps the marker's room either way, so it doesn't move when it's changed.
        let content_right = if marker.is_some() || setting.kind == SettingKind::Text {
            right.saturating_sub(3)
        } else {
            right
        };
        let label_highlights: Vec<u32> = context
            .highlights
            .iter()
            .copied()
            .filter(|&at| at < label_len)
            .collect();
        put_found(
            buf,
            label_x,
            line.y,
            value_x.min(content_right),
            setting.label,
            theme.style(StyleKey::Text),
            &label_highlights,
            matched,
        );
        let value = Rect {
            x: value_x,
            width: content_right.saturating_sub(value_x),
            ..line
        };
        self.render_value(value, buf, context, label_len + 1);
        let sample_x = line.x + self.sample_x();
        if line.width >= NARROW && sample_x < content_right && setting.kind != SettingKind::Text {
            self.render_sample(
                Rect {
                    x: sample_x,
                    width: content_right - sample_x,
                    ..line
                },
                buf,
            );
        }
        if let Some(marker) = marker
            && right >= 2
        {
            buf.set_string(
                right - 2,
                line.y,
                marker,
                theme.style(StyleKey::SettingsSample),
            );
        }
    }
}

fn text_width(text: &str) -> u16 {
    u16::try_from(width(text)).unwrap_or(u16::MAX)
}

/// Draws `text` on `area`'s first line, cut with an ellipsis.
fn put(buf: &mut Buffer, area: Rect, text: &str, style: Style) {
    let room = usize::from(area.width);
    if room == 0 || area.height == 0 {
        return;
    }
    buf.set_stringn(area.x, area.y, ellipsize_end(text, room), room, style);
}

impl Component for SettingsView {
    fn context(&self) -> KeyContext {
        if let Some((_, _, prompt)) = &self.prompt {
            prompt.context()
        } else if self.chooser.is_some() {
            KeyContext::SettingsChooser
        } else if self.find.is_typing() {
            KeyContext::QuickFindInput
        } else {
            KeyContext::Settings
        }
    }

    fn handle(&mut self, action: Action, ctx: &ViewCtx<'_>) -> Handled {
        if self.prompt.is_some() {
            return self.handle_prompt(action);
        }
        if let Some(chooser) = &mut self.chooser {
            return match chooser.handle(action) {
                Some(outcome) => self.chosen(outcome),
                None => Handled::Ignored,
            };
        }
        if self.find.is_typing() {
            return self.handle_find(action, ctx);
        }
        if action == Action::Activate
            && let Some(setting) = self.selected(ctx)
        {
            match setting.kind {
                SettingKind::Choice => {
                    self.chooser = Chooser::new(setting);
                    return Handled::Consumed;
                }
                SettingKind::Duration => {
                    let prompt = PromptDialog::new(
                        setting.label,
                        "Duration",
                        setting.value.clone(),
                        "Like 5s, 1m or 1m 30s",
                        "set",
                    );
                    self.prompt = Some((setting.key, setting.kind, prompt));
                    return Handled::Consumed;
                }
                SettingKind::Text => {
                    let prompt = PromptDialog::new(
                        setting.label,
                        "Command",
                        setting.value.clone(),
                        setting.hint.unwrap_or_default(),
                        "set",
                    );
                    self.prompt = Some((setting.key, setting.kind, prompt));
                    return Handled::Consumed;
                }
                SettingKind::Toggle | SettingKind::Fixed => {}
            }
        }
        let len = self.shown(ctx);
        match action {
            Action::Up => self.list.up(len),
            Action::Down => self.list.down(len),
            Action::PageUp => self.list.page_up(),
            Action::PageDown => self.list.page_down(len),
            Action::Top => self.list.home(),
            Action::Bottom => self.list.end(len),
            Action::QuickFind => {
                let rows = rows(ctx, false, None);
                self.find.open(&rows, &mut self.list);
            }
            Action::Back if self.find.is_open() => self.find.close(&mut self.list),
            Action::NextValue
            | Action::PreviousValue
            | Action::Activate
            | Action::ResetSetting
            | Action::Undo => {
                return self
                    .edit(action, ctx)
                    .map_or(Handled::Consumed, Handled::Intent);
            }
            _ => return Handled::Ignored,
        }
        Handled::Consumed
    }

    /// How many changes are waiting to be written, while there are some.
    fn status(&self, ctx: &ViewCtx<'_>) -> Option<String> {
        let unsaved = ctx
            .settings
            .iter()
            .filter(|setting| setting.unsaved)
            .count();
        (unsaved > 0).then(|| format!("{unsaved} unsaved"))
    }

    fn key(&mut self, chord: KeyChord, ctx: &ViewCtx<'_>) -> Handled {
        if let Some((_, _, prompt)) = &mut self.prompt {
            prompt.key(chord);
            return Handled::Consumed;
        }
        if !self.find.is_typing() {
            return Handled::Ignored;
        }
        let rows = rows(ctx, false, None);
        self.find.handle(chord, &rows, &mut self.list);
        Handled::Consumed
    }

    /// A click selects the setting there, and the wheel moves the cursor.
    fn mouse(&mut self, mouse: Mouse, ctx: &ViewCtx<'_>) -> Handled {
        if self.prompt.is_some() {
            return Handled::Consumed;
        }
        if let Some(chooser) = &mut self.chooser {
            let outcome = chooser.mouse(mouse);
            return self.chosen(outcome);
        }
        if self.find.is_typing() && self.list.contains(mouse.at) {
            self.find.keep();
        }
        match self.list.mouse(mouse, self.shown(ctx)) {
            ListClick::Missed => Handled::Ignored,
            ListClick::Taken | ListClick::Activate => Handled::Consumed,
        }
    }

    fn render(&mut self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        self.list.hide();
        let total = ctx.settings.len();
        let place = format!(
            "{}/{total}",
            if total == 0 {
                0
            } else {
                self.list.cursor() + 1
            }
        );
        let status = self.find.count().unwrap_or(place);
        let status = if self.file.is_empty() {
            status
        } else {
            format!("{status} · {}", self.file)
        };
        let query = self.find.label().unwrap_or_default();
        let pane = Pane::new("Settings")
            .status(Line::from(status))
            .query(&query)
            .focused(true);
        let pane_frame = PaneFrame::new(vec![pane], ctx.ui.borders, ctx.theme);
        frame.render_widget(&pane_frame, area);
        let Some(inner) = pane_frame.inner(area).first().copied() else {
            return;
        };
        if inner.is_empty() {
            return;
        }
        let narrow = inner.width < NARROW;
        let hint = self
            .selected(ctx)
            .is_some_and(|setting| setting.hint.is_some());
        let footer_rows = match (narrow, hint) {
            (true, _) => 2,
            (false, false) => 3,
            (false, true) => 4,
        };
        let footer = inner.height >= LIST_MIN_ROWS + footer_rows;
        let list_area = Rect {
            height: if footer {
                inner.height - footer_rows
            } else {
                inner.height
            },
            ..inner
        };
        let rows = rows(ctx, self.find.is_open(), self.find.row_at(&self.list));
        let find = &self.find;
        let highlights = |row: usize| find.highlights(rows[row].search_text());
        let mut list = RichList::new(&rows, ctx.theme, ctx.icons).focused(true);
        if let Some(shown) = find.matches() {
            list = list.view(shown).highlights(&highlights);
        }
        frame.render_stateful_widget(list, list_area, &mut self.list);
        if footer {
            let footer_area = Rect {
                y: list_area.bottom(),
                height: footer_rows,
                ..inner
            };
            self.render_footer(frame, footer_area, narrow, ctx);
        }
        if let Some(chooser) = &mut self.chooser {
            chooser.render(frame, area, ctx);
        }
        if let Some((_, _, prompt)) = &self.prompt {
            prompt.render(frame, area, ctx);
        }
    }
}
