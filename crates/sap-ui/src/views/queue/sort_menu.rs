// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The sort menu (DESIGN.md §3.7): `s` opens it over the queue, a key sorts and closes it.
//!
//! ```text
//! ┏ Sort 3 selected ━━━━━━━━━━━┓
//! ┃  a  Artist                 ┃
//! ┃  …                         ┃
//! ┃  r  Random (shuffle)       ┃
//! ┃                            ┃
//! ┃  ⇧ + key = descending      ┃
//! ┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
//! ```
//!
//! The keys and their names come from the keymap's `sort` context, so rebound keys show.

use ratatui::Frame;
use ratatui::layout::Rect;
use sap_core::queue::SortKey;
use sap_core::text::width;

use crate::component::ViewCtx;
use crate::intent::QueueSort;
use crate::keymap::{Action, KeyContext, LabelStyle};
use crate::screen::key_label_in;
use crate::theme::StyleKey;
use crate::widgets::{OverlayFrame, centered};

/// The menu's entries, in order, with what each sorts by (`None` is the shuffle).
const ENTRIES: [(Action, Option<SortKey>); 7] = [
    (Action::SortArtist, Some(SortKey::Artist)),
    (Action::SortAlbum, Some(SortKey::Album)),
    (Action::SortTitle, Some(SortKey::Title)),
    (Action::SortTrack, Some(SortKey::TrackNumber)),
    (Action::SortYear, Some(SortKey::Year)),
    (Action::SortGenre, Some(SortKey::Genre)),
    (Action::Shuffle, None),
];

/// The descending sorts, which the menu doesn't list.
const DESCENDING: [(Action, SortKey); 6] = [
    (Action::SortArtistDescending, SortKey::Artist),
    (Action::SortAlbumDescending, SortKey::Album),
    (Action::SortTitleDescending, SortKey::Title),
    (Action::SortTrackDescending, SortKey::TrackNumber),
    (Action::SortYearDescending, SortKey::Year),
    (Action::SortGenreDescending, SortKey::Genre),
];

/// The menu's inner width at least, as in the mockup.
const MIN_INNER_WIDTH: u16 = 28;

/// The open sort menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SortMenu {
    title: String,
}

impl SortMenu {
    /// For a block selection of `selected` entries, or the whole queue when it's 1.
    pub(super) fn new(selected: usize) -> Self {
        let title = if selected > 1 {
            format!("Sort {selected} selected")
        } else {
            "Sort queue".to_owned()
        };
        Self { title }
    }

    /// Its title.
    pub(super) fn title(&self) -> &str {
        &self.title
    }

    /// The sort `action` picks, if it's one of the menu's.
    pub(super) fn sort(action: Action) -> Option<QueueSort> {
        let ascending = ENTRIES
            .iter()
            .find(|(entry, _)| *entry == action)
            .map(|&(_, key)| {
                key.map_or(QueueSort::Shuffle, |key| QueueSort::By {
                    key,
                    descending: false,
                })
            });
        ascending.or_else(|| {
            DESCENDING
                .iter()
                .find(|(entry, _)| *entry == action)
                .map(|&(_, key)| QueueSort::By {
                    key,
                    descending: true,
                })
        })
    }

    /// Draws the menu centered over `area`.
    pub(super) fn render(&self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        let entries: Vec<(String, &str)> = ENTRIES
            .iter()
            .map(|&(action, _)| {
                let about = ctx
                    .keymap
                    .binding(KeyContext::SortMenu, action)
                    .map_or("", |binding| binding.about);
                (key_label_in(ctx, KeyContext::SortMenu, action), about)
            })
            .collect();
        let key_width = entries.iter().map(|(key, _)| width(key)).max().unwrap_or(0);
        let mut lines: Vec<(String, StyleKey)> = entries
            .iter()
            .map(|(key, about)| {
                let pad = key_width - width(key);
                (
                    format!("  {key}{}  {about}", " ".repeat(pad)),
                    StyleKey::Text,
                )
            })
            .collect();
        let shift = if ctx.ui.keys == LabelStyle::Ascii {
            "Shift"
        } else {
            "⇧"
        };
        lines.push((String::new(), StyleKey::Text));
        lines.push((format!("  {shift} + key = descending"), StyleKey::TextDim));
        let longest = lines
            .iter()
            .map(|(line, _)| width(line))
            .chain([width(&self.title) + 2])
            .max()
            .unwrap_or(0);
        let inner_width = u16::try_from(longest + 2)
            .unwrap_or(u16::MAX)
            .max(MIN_INNER_WIDTH);
        let height = u16::try_from(lines.len()).unwrap_or(u16::MAX) + 2;
        let outer = centered(area, inner_width + 2, height);
        let overlay = OverlayFrame::new(&self.title, ctx.theme);
        frame.render_widget(&overlay, outer);
        let inner = OverlayFrame::inner(outer);
        let buf = frame.buffer_mut();
        for ((line, style), y) in lines.iter().zip(inner.y..inner.bottom()) {
            buf.set_stringn(
                inner.x,
                y,
                line,
                usize::from(inner.width),
                ctx.theme.style(*style),
            );
        }
        // The keys stand out.
        let key_style = ctx.theme.style(StyleKey::HelpKey);
        for ((key, _), y) in entries.iter().zip(inner.y..inner.bottom()) {
            buf.set_stringn(
                inner.x + 2,
                y,
                key,
                usize::from(inner.width.saturating_sub(2)),
                key_style,
            );
        }
    }
}
