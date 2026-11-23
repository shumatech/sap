// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The form of the tag dialogs (DESIGN.md §3.6a): a labelled one-line field per tag, each
//! holding its value as it was, or a dim `multiple values` where the tracks disagree. A changed
//! field is marked `●`, and an emptied one shows a dim `removed`. Saving makes a [`TagEdit`] of
//! each changed field; `Esc` with changes asks first.
//!
//! ```text
//! ┏ Edit track ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
//! ┃ ~/Music/Pink Floyd/Animals/02 Dogs.flac                        ┃
//! ┃                                                                ┃
//! ┃   Title         ▏Dogs                                          ┃
//! ┃ ● Track number  ▏2█                                            ┃
//! ┃ ● Disc number   ▏removed                                       ┃
//! ┃   Genre         ▏Progressive Rock / Rock                       ┃
//! ┃                                                                ┃
//! ┃  3 changes · writes 2 files (1 copy)                           ┃
//! ┃           ⏎ save   Esc cancel   ^O original                    ┃
//! ┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
//! ```

use std::fmt::Write as _;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::widgets::Widget as _;
use sap_core::model::{TagEdit, TagField};
use sap_core::text::{count_noun, ellipsize_end, ellipsize_middle, width};

use super::dialog::{Answer, ConfirmDialog};
use super::overlay::{OverlayFrame, centered};
use super::text_field::{Edit, TextField};
use crate::component::ViewCtx;
use crate::keymap::{Action, KeyChord, KeyContext};
use crate::screen::key_label_in;
use crate::theme::StyleKey;

/// The form's inner width at least, as in the mockups.
const MIN_INNER_WIDTH: u16 = 64;

/// Columns before the footer's text.
const MARGIN: u16 = 2;

/// Columns between the longest label and the field's bar.
const LABEL_GAP: usize = 2;

/// The latest year a Year field takes.
const MAX_YEAR: u32 = 9999;

/// What a field held when the dialog opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Original {
    /// This text, the same on every track; empty when none has the tag.
    Value(String),
    /// The tracks don't agree.
    Multiple,
}

/// How many tracks and files a save writes, for the footer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reach {
    /// The tracks edited.
    pub tracks: usize,
    /// Their files, copies included.
    pub files: usize,
}

impl Reach {
    /// `writes 2 files (1 copy)` for one track, `writes 26 tracks (52 files)` for several.
    fn describe(self) -> String {
        let count = |n: usize| u64::try_from(n).unwrap_or(u64::MAX);
        if self.tracks == 1 {
            let copies = self.files.saturating_sub(1);
            let files = count_noun(count(self.files), "file", "files");
            if copies == 0 {
                format!("writes {files}")
            } else {
                format!(
                    "writes {files} ({})",
                    count_noun(count(copies), "copy", "copies")
                )
            }
        } else {
            let tracks = count_noun(count(self.tracks), "track", "tracks");
            if self.files == self.tracks {
                format!("writes {tracks}")
            } else {
                format!(
                    "writes {tracks} ({})",
                    count_noun(count(self.files), "file", "files")
                )
            }
        }
    }
}

/// What a key did to the form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormAnswer {
    /// It's still open.
    Open,
    /// Save these edits, one per changed field, in the fields' order; it closed.
    Save(Vec<TagEdit>),
    /// It closed without saving.
    Cancelled,
}

/// One field.
#[derive(Debug, Clone)]
struct Field {
    tag: TagField,
    original: Original,
    editor: TextField,
    /// Whether a `multiple values` field has been typed in.
    touched: bool,
}

impl Field {
    fn new(tag: TagField, original: Original) -> Self {
        let editor = match &original {
            Original::Value(value) => TextField::with_value(value.clone()),
            Original::Multiple => TextField::new(),
        };
        Self {
            tag,
            original,
            editor,
            touched: false,
        }
    }

    /// The values the field holds: split on `;` where the tag has several, and for Genre on a
    /// spaced slash too (`Rock / Blues`, as sap shows them; `Hip-Hop/Rap` is one); each trimmed.
    fn values_of(&self, text: &str) -> Vec<String> {
        let split: Vec<&str> = match self.tag {
            TagField::Genre => text.split(';').flat_map(|part| part.split(" / ")).collect(),
            tag if takes_several(tag) => text.split(';').collect(),
            _ => vec![text],
        };
        split
            .into_iter()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .collect()
    }

    fn values(&self) -> Vec<String> {
        self.values_of(self.editor.value())
    }

    /// Whether it would change the tag: a `multiple values` field once typed in, another when
    /// its values differ from what it held (spacing aside).
    fn changed(&self) -> bool {
        match &self.original {
            Original::Multiple => self.touched,
            Original::Value(original) => self.values() != self.values_of(original),
        }
    }

    /// Whether saving it removes the tag.
    fn removed(&self) -> bool {
        self.changed() && self.values().is_empty()
    }

    /// The dim text an empty field shows.
    const fn placeholder(&self) -> &'static str {
        if matches!(self.original, Original::Multiple) && !self.touched {
            "multiple values"
        } else {
            ""
        }
    }

    /// Back to what it held.
    fn revert(&mut self) {
        *self = Self::new(self.tag, self.original.clone());
    }

    /// Its edit, if it changed; a number that doesn't parse is the error to show.
    fn edit(&self) -> Result<Option<TagEdit>, String> {
        if !self.changed() {
            return Ok(None);
        }
        let values = self.values();
        let Some(first) = values.first() else {
            return Ok(Some(TagEdit::remove(self.tag)));
        };
        if !self.tag.is_number() {
            return Ok(Some(TagEdit::set(self.tag, values)));
        }
        let max = if self.tag == TagField::Year {
            MAX_YEAR
        } else {
            u32::MAX
        };
        match first.parse::<u32>() {
            Ok(number)
                if (1..=max).contains(&number) && first.bytes().all(|b| b.is_ascii_digit()) =>
            {
                Ok(Some(TagEdit::set(self.tag, [number.to_string()])))
            }
            _ if self.tag == TagField::Year => Err(format!(
                "Year must be a year from 1 to {MAX_YEAR}, not \"{first}\""
            )),
            _ => Err(format!(
                "{} must be a whole number from 1, not \"{first}\"",
                self.tag
            )),
        }
    }
}

/// Whether a tag can hold several values, written `A; B`.
const fn takes_several(tag: TagField) -> bool {
    matches!(
        tag,
        TagField::Artist | TagField::Artists | TagField::AlbumArtist | TagField::Genre
    )
}

/// A tag dialog's form, with the question `Esc` asks when something changed.
#[derive(Debug, Clone)]
pub struct TagForm {
    title: String,
    heading: String,
    fields: Vec<Field>,
    reach: Reach,
    /// The field typing goes to.
    at: usize,
    /// Why saving was refused, until the next edit.
    error: Option<String>,
    /// Asking whether to discard the changes.
    discarding: bool,
    /// What `Ctrl-T` runs (`rsgain`), shown with the keys; none when nothing would run.
    run: Option<String>,
}

impl TagForm {
    /// A form called `title`, `heading` on its first line, with `fields` in order; a save
    /// writes `reach`.
    #[must_use]
    pub fn new(
        title: impl Into<String>,
        heading: impl Into<String>,
        fields: Vec<(TagField, Original)>,
        reach: Reach,
    ) -> Self {
        Self {
            title: title.into(),
            heading: heading.into(),
            fields: fields
                .into_iter()
                .map(|(tag, original)| Field::new(tag, original))
                .collect(),
            reach,
            at: 0,
            error: None,
            discarding: false,
            run: None,
        }
    }

    /// The form with `Ctrl-T` among its keys, running `name` (DESIGN.md §3.6b).
    #[must_use]
    pub fn with_run(mut self, name: impl Into<String>) -> Self {
        self.run = Some(name.into());
        self
    }

    /// Says why a key was refused, in the footer's place, until the next edit.
    pub fn refuse(&mut self, why: impl Into<String>) {
        self.error = Some(why.into());
    }

    /// Its title.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Where its keys are looked up.
    #[must_use]
    pub const fn context(&self) -> KeyContext {
        if self.discarding {
            KeyContext::Confirm
        } else {
            KeyContext::TagForm
        }
    }

    /// The field typing goes to.
    #[must_use]
    pub fn focused(&self) -> Option<TagField> {
        self.fields.get(self.at).map(|field| field.tag)
    }

    /// How many fields changed.
    #[must_use]
    pub fn changes(&self) -> usize {
        self.fields.iter().filter(|field| field.changed()).count()
    }

    /// An action, in [`Self::context`].
    pub fn handle(&mut self, action: Action) -> FormAnswer {
        if self.discarding {
            match self.discard_dialog().handle(action) {
                Answer::Yes(_) => return FormAnswer::Cancelled,
                Answer::No => self.discarding = false,
                Answer::Open => {}
            }
            return FormAnswer::Open;
        }
        let count = self.fields.len();
        match action {
            Action::Submit => return self.save(),
            Action::Back | Action::Cancel if self.changes() == 0 => {
                return FormAnswer::Cancelled;
            }
            Action::Back | Action::Cancel => self.discarding = true,
            Action::Up if count > 0 => self.at = (self.at + count - 1) % count,
            Action::Down if count > 0 => self.at = (self.at + 1) % count,
            Action::RevertField => {
                if let Some(field) = self.fields.get_mut(self.at) {
                    field.revert();
                    self.error = None;
                }
            }
            _ => {
                if let Some(field) = self.fields.get_mut(self.at)
                    && field.editor.apply(action) == Edit::Changed
                {
                    field.touched = true;
                    self.error = None;
                }
            }
        }
        FormAnswer::Open
    }

    /// A key typed into the focused field.
    pub fn key(&mut self, chord: KeyChord) {
        if self.discarding {
            return;
        }
        if let Some(field) = self.fields.get_mut(self.at)
            && field.editor.handle(chord) == Edit::Changed
        {
            field.touched = true;
            self.error = None;
        }
    }

    /// Text pasted into the focused field.
    pub fn paste(&mut self, text: &str) {
        if self.discarding {
            return;
        }
        if let Some(field) = self.fields.get_mut(self.at)
            && field.editor.paste(text) == Edit::Changed
        {
            field.touched = true;
            self.error = None;
        }
    }

    /// The edits, or the first field that doesn't parse refused, focused, with why.
    fn save(&mut self) -> FormAnswer {
        let mut edits = Vec::new();
        for (index, field) in self.fields.iter().enumerate() {
            match field.edit() {
                Ok(edit) => edits.extend(edit),
                Err(error) => {
                    self.at = index;
                    self.error = Some(error);
                    return FormAnswer::Open;
                }
            }
        }
        if edits.is_empty() {
            FormAnswer::Cancelled
        } else {
            FormAnswer::Save(edits)
        }
    }

    fn discard_dialog(&self) -> ConfirmDialog {
        let changes = u64::try_from(self.changes()).unwrap_or(u64::MAX);
        ConfirmDialog::new(
            "Discard changes?",
            vec![format!(
                "Discard {}?",
                count_noun(changes, "change", "changes")
            )],
            "discard",
        )
    }

    /// The footer: the changes and what a save writes, or why saving was refused.
    fn footer(&self) -> String {
        let changes = self.changes();
        if changes == 0 {
            return "No changes".to_owned();
        }
        let changes = u64::try_from(changes).unwrap_or(u64::MAX);
        format!(
            "{} · {}",
            count_noun(changes, "change", "changes"),
            self.reach.describe()
        )
    }

    /// The keys on the last line: `⏎ save   Esc cancel   ^O original   ^T run rsgain`.
    fn keys(&self, ctx: &ViewCtx<'_>) -> String {
        let mut keys = format!(
            "{} save   {} cancel   {} original",
            key_label_in(ctx, KeyContext::TagForm, Action::Submit),
            key_label_in(ctx, KeyContext::TagForm, Action::Back),
            key_label_in(ctx, KeyContext::TagForm, Action::RevertField),
        );
        if let Some(name) = &self.run {
            let key = key_label_in(ctx, KeyContext::TagForm, Action::RunCommand);
            let _ = write!(keys, "   {key} run {name}");
        }
        keys
    }

    /// Draws it centered over `area`, with the terminal cursor in the focused field, and the
    /// discard question over it while it's asked.
    pub fn render(&self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        let theme = ctx.theme;
        let label_width = self
            .fields
            .iter()
            .map(|field| width(field.tag.label()))
            .max()
            .unwrap_or(0);
        // ` ● Label  ▏`
        let field_x = u16::try_from(3 + label_width + LABEL_GAP + 1).unwrap_or(u16::MAX);
        let keys = self.keys(ctx);
        let longest = [
            width(&self.heading) + 2,
            width(&self.title) + 4,
            width(&keys) + 2 * usize::from(MARGIN),
        ]
        .into_iter()
        .max()
        .unwrap_or(0);
        let inner_width = u16::try_from(longest)
            .unwrap_or(u16::MAX)
            .max(MIN_INNER_WIDTH);
        // Heading, blank, fields, blank, footer, keys.
        let rows = u16::try_from(self.fields.len() + 5).unwrap_or(u16::MAX);
        let outer = centered(area, inner_width + 2, rows + 2);
        frame.render_widget(&OverlayFrame::new(&self.title, theme), outer);
        let inner = OverlayFrame::inner(outer);
        if inner.is_empty() {
            return;
        }
        let room = usize::from(inner.width.saturating_sub(2));
        let mut lines = inner.y..inner.bottom();
        let buf = frame.buffer_mut();
        if let Some(y) = lines.next() {
            // A path keeps its file name.
            let heading = ellipsize_middle(&self.heading, room);
            buf.set_string(inner.x + 1, y, heading, theme.style(StyleKey::Text));
        }
        lines.next();
        let mut cursor = None;
        for (index, field) in self.fields.iter().enumerate() {
            let Some(y) = lines.next() else {
                break;
            };
            let focused = index == self.at;
            if field.changed() {
                buf.set_string(
                    inner.x + 1,
                    y,
                    ctx.icons.unsaved,
                    theme.style(StyleKey::SettingsValue),
                );
            }
            let label = format!("{:label_width$}{:LABEL_GAP$}▏", field.tag.label(), "");
            let style = if focused {
                theme.style(StyleKey::FilterPromptFocused)
            } else {
                theme.style(StyleKey::Text)
            };
            buf.set_stringn(inner.x + 3, y, &label, room, style);
            let x = (inner.x + field_x).min(inner.right());
            let area = Rect {
                x,
                y,
                width: inner.right().saturating_sub(x).saturating_sub(1),
                height: 1,
            };
            let placeholder = if field.removed() {
                "removed"
            } else {
                field.placeholder()
            };
            field.editor.widget(theme, placeholder).render(area, buf);
            if focused && !area.is_empty() {
                cursor = Some(field.editor.cursor_position(area));
            }
        }
        lines.next();
        if let Some(y) = lines.next() {
            let (text, style) = match &self.error {
                Some(error) => (error.clone(), theme.style(StyleKey::TextError)),
                None => (self.footer(), theme.style(StyleKey::Text)),
            };
            let room = usize::from(inner.width.saturating_sub(2 * MARGIN));
            buf.set_string(inner.x + MARGIN, y, ellipsize_end(&text, room), style);
        }
        if let Some(y) = lines.next() {
            let keys = ellipsize_end(&keys, usize::from(inner.width));
            let keys_width = u16::try_from(width(&keys)).unwrap_or(inner.width);
            let x = inner.x + inner.width.saturating_sub(keys_width) / 2;
            buf.set_string(x, y, keys, theme.style(StyleKey::Text));
        }
        if self.discarding {
            self.discard_dialog().render(frame, area, ctx);
        } else if let Some(cursor) = cursor {
            frame.set_cursor_position(cursor);
        }
    }
}

#[cfg(test)]
mod tests;
