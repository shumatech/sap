// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The player (DESIGN.md §3.4): artwork, what's playing, the status, and the position bar.
//!
//! ```text
//!  ▓▓▓▓▓▓▓▓  Comfortably Numb                                      ▶  3/12   ⇄ all   vol 70%
//!  ▓▓▓▓▓▓▓▓  Pink Floyd · The Wall
//!  ▓▓▓▓▓▓▓▓  Disc 2 · Track 6 · 1979 · Progressive Rock · FLAC/16·44.1k
//!  ▓▓▓▓▓▓▓▓  2:41 ━━━━━━━━━━━━━━━━━━━━━━━━━━━━●······································· 6:23
//! ```
//!
//! A missing field is left out with its separator, never shown as "Unknown". An untagged file
//! shows its file name as the title and its directory as the album. Below 40 columns the
//! artwork column goes (§3.13).

use std::time::Duration;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::Widget;
use sap_core::model::{ArtKey, GainMode, GenericArt, Track};
use sap_core::queue::RepeatMode;
use sap_core::status::{PlayState, PlayerStatus};
use sap_core::text::{
    ellipsize_end, fmt_duration, fmt_gain, more_values, shown_joined, shown_values, values_field,
    width,
};

use super::progress::{ProgressBar, ProgressStyle};
use crate::graphics::ArtPainter;
use crate::theme::{Icons, StyleKey, Theme};

#[cfg(test)]
mod tests;

/// The player's layout (`player.layout`, `Ctrl-P`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayerLayout {
    /// 4 lines, several fields to a line.
    #[default]
    Compact,
    /// 8 lines, one field to a line, with a status column.
    Expanded,
}

impl PlayerLayout {
    /// How many lines it takes.
    #[must_use]
    pub const fn rows(self) -> u16 {
        match self {
            Self::Compact => 4,
            Self::Expanded => 8,
        }
    }
}

/// What the time on the right of the position bar shows (`player.time_right`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TimeRight {
    /// The track's length.
    #[default]
    Total,
    /// The time left, as `-3:42`.
    Remaining,
}

/// The track loaded in the player.
#[derive(Debug, Clone, Copy)]
pub struct NowPlaying<'a> {
    /// The track.
    pub track: &'a Track,
    /// Its artwork.
    pub art: &'a ArtKey,
    /// Its place in the queue: 1-based, and the queue's length.
    pub position: Option<(usize, usize)>,
}

/// How much of the title the compact status makes room for before it gives up parts.
const TITLE_ROOM: u16 = 20;

/// Below this width the artwork column is left out.
const ART_MIN_WIDTH: u16 = 40;

/// The generic image next to "Nothing playing".
const IDLE_ART: ArtKey = ArtKey::Generic(GenericArt::Album);

/// The most genres the expanded layout's Genre line shows (DESIGN.md §3.4).
const EXPANDED_GENRES: usize = 3;

/// The most genres the compact layout's details show, sharing their line.
const COMPACT_GENRES: usize = 2;

/// The player panel.
pub struct PlayerPanel<'a> {
    now: Option<NowPlaying<'a>>,
    status: &'a PlayerStatus,
    repeat: RepeatMode,
    layout: PlayerLayout,
    time_right: TimeRight,
    progress: ProgressStyle,
    replay_gain: GainMode,
    show_editions: bool,
    theme: &'a Theme,
    icons: &'a Icons,
    art: Option<&'a ArtPainter<'a>>,
    idle_keys: (&'a str, &'a str),
}

impl<'a> PlayerPanel<'a> {
    /// The player for `status`, showing `now` (nothing playing without it).
    #[must_use]
    pub const fn new(
        now: Option<NowPlaying<'a>>,
        status: &'a PlayerStatus,
        theme: &'a Theme,
        icons: &'a Icons,
    ) -> Self {
        Self {
            now,
            status,
            repeat: RepeatMode::Off,
            layout: PlayerLayout::Compact,
            time_right: TimeRight::Total,
            progress: ProgressStyle::Dots,
            replay_gain: GainMode::Off,
            show_editions: false,
            theme,
            icons,
            art: None,
            idle_keys: ("1", "2"),
        }
    }

    /// With the repeat mode (shown only when on).
    #[must_use]
    pub const fn repeat(mut self, repeat: RepeatMode) -> Self {
        self.repeat = repeat;
        self
    }

    /// In `layout`.
    #[must_use]
    pub const fn layout(mut self, layout: PlayerLayout) -> Self {
        self.layout = layout;
        self
    }

    /// With `time_right` after the bar.
    #[must_use]
    pub const fn time_right(mut self, time_right: TimeRight) -> Self {
        self.time_right = time_right;
        self
    }

    /// Showing the gain ReplayGain applies in `mode` (expanded only).
    #[must_use]
    pub const fn replay_gain(mut self, mode: GainMode) -> Self {
        self.replay_gain = mode;
        self
    }

    /// Drawing the bar in `style`.
    #[must_use]
    pub const fn progress_style(mut self, style: ProgressStyle) -> Self {
        self.progress = style;
        self
    }

    /// Showing every album's edition after its title (`library.show_editions`), not only to
    /// tell albums with the same title apart.
    #[must_use]
    pub const fn show_editions(mut self, show: bool) -> Self {
        self.show_editions = show;
        self
    }

    /// With artwork from `painter` (none without it).
    #[must_use]
    pub const fn artwork(mut self, painter: &'a ArtPainter<'a>) -> Self {
        self.art = Some(painter);
        self
    }

    /// The keys that show the Library and the Queue, for the "nothing playing" hint.
    #[must_use]
    pub const fn idle_keys(mut self, library: &'a str, queue: &'a str) -> Self {
        self.idle_keys = (library, queue);
        self
    }

    /// The expanded Format line: the encoding, then the ReplayGain applied, unless it's 0 dB.
    fn format_line(&self, track: &Track) -> String {
        let format = track.audio.long();
        match track.replay_gain.applied(self.replay_gain) {
            Some(applied) if (applied.db * 10.0).round() != 0.0 => {
                format!("{format} · {}", fmt_gain(applied.db))
            }
            _ => format,
        }
    }

    /// A style to draw with. `text`'s background is left out: the player's rows already have
    /// theirs (`player.panel` in full screen), and the field values mustn't cover it.
    fn style(&self, key: StyleKey) -> Style {
        let style = self.theme.style(key);
        if key == StyleKey::Text {
            Style { bg: None, ..style }
        } else {
            style
        }
    }

    /// The artwork column's width, if it's shown.
    fn art_cols(&self, area: Rect) -> Option<u16> {
        let painter = self.art?;
        if !painter.shows_artwork() || area.width < ART_MIN_WIDTH {
            return None;
        }
        Some(painter.cols(self.layout.rows().min(area.height)))
    }

    fn state_icon(&self) -> &'a str {
        match self.status.state {
            PlayState::Playing => self.icons.playing,
            PlayState::Paused => self.icons.paused,
            PlayState::Stopped => self.icons.stopped,
        }
    }

    fn volume(&self) -> String {
        if self.status.muted {
            "mute".to_owned()
        } else {
            format!("vol {}%", self.status.volume)
        }
    }

    /// The compact status, `▶  3/12   ⇄ all   vol 70%`, giving up parts until the title has
    /// `title_room` columns: the volume first, then repeat, then the queue position.
    fn compact_status(&self, now: &NowPlaying<'_>, width: u16, title_room: u16) -> String {
        let position = now.position.map(|(index, len)| format!("  {index}/{len}"));
        let repeat = match self.repeat {
            RepeatMode::Off => None,
            RepeatMode::All => Some(format!("{} all", self.icons.repeat)),
            RepeatMode::One => Some(format!("{} one", self.icons.repeat)),
        };
        let mut volume = Some(self.volume());
        let mut repeat = repeat;
        let mut position = position;
        loop {
            let mut state = self.state_icon().to_owned();
            state.push_str(position.as_deref().unwrap_or(""));
            let parts: Vec<&str> = [Some(state.as_str()), repeat.as_deref(), volume.as_deref()]
                .into_iter()
                .flatten()
                .collect();
            let status = parts.join("   ");
            if width.saturating_sub(text_width(&status) + 2) >= title_room {
                return status;
            }
            if volume.take().is_none() && repeat.take().is_none() && position.take().is_none() {
                return status;
            }
        }
    }

    /// The expanded status column, one entry a line.
    fn expanded_status(&self, now: &NowPlaying<'_>) -> Vec<String> {
        let state = match self.status.state {
            PlayState::Playing => "Playing",
            PlayState::Paused => "Paused",
            PlayState::Stopped => "Stopped",
        };
        let mut lines = vec![format!("{} {state}", self.state_icon())];
        lines.extend(now.position.map(|(index, len)| format!("{index} of {len}")));
        match self.repeat {
            RepeatMode::Off => {}
            RepeatMode::All => lines.push(format!("{} Repeat all", self.icons.repeat)),
            RepeatMode::One => lines.push(format!("{} Repeat one", self.icons.repeat)),
        }
        lines.push(self.volume());
        lines
    }

    /// The times either side of the position bar, and the track's length; `None` when the
    /// length isn't known.
    fn times(&self) -> Option<(String, String, Duration)> {
        let duration = self
            .status
            .duration
            .filter(|duration| !duration.is_zero())?;
        let right = match self.time_right {
            TimeRight::Total => fmt_duration(duration),
            TimeRight::Remaining => {
                format!(
                    "-{}",
                    fmt_duration(duration.saturating_sub(self.status.position))
                )
            }
        };
        Some((fmt_duration(self.status.position), right, duration))
    }

    /// The bar's cells on the position line `row`, between the times; `None` when there's no
    /// bar.
    fn bar_on(&self, row: Rect) -> Option<Rect> {
        let (elapsed, right, _) = self.times()?;
        let left_width = text_width(&elapsed) + 1;
        let right_width = text_width(&right) + 1;
        (row.width >= left_width + right_width + 2).then(|| {
            Rect::new(
                row.x + left_width,
                row.y,
                row.width - left_width - right_width,
                1,
            )
        })
    }

    /// Where the position bar is when the panel is drawn in `area`: what a click seeks along.
    #[must_use]
    pub fn bar_area(&self, area: Rect) -> Option<Rect> {
        self.now.as_ref()?;
        let (_, text) = self.split(area)?;
        self.bar_on(self.progress_row(text)?)
    }

    /// The details line when the panel is drawn in `area`, if it has room for one: compact's
    /// third line (`Track 1 · 1981 · FLAC`), or expanded's last above the position bar. What a
    /// toast borrows when there's no help bar.
    #[must_use]
    pub fn details_row(&self, area: Rect) -> Option<Rect> {
        let (_, text) = self.split(area)?;
        let y = match self.layout {
            PlayerLayout::Compact if text.height > 2 => text.y + 2,
            PlayerLayout::Expanded if text.height > 2 => text.bottom() - 2,
            _ => return None,
        };
        Some(Rect {
            y,
            height: 1,
            ..text
        })
    }

    /// The position line in `text`, if it has room for one.
    fn progress_row(&self, text: Rect) -> Option<Rect> {
        let y = match self.layout {
            PlayerLayout::Compact if text.height > 3 => text.y + 3,
            PlayerLayout::Expanded if text.height > 1 => text.bottom() - 1,
            _ => return None,
        };
        Some(Rect {
            y,
            height: 1,
            ..text
        })
    }

    /// The position line: `2:41 ━━━━●···· 6:23`, or just the elapsed time when the length isn't
    /// known.
    fn render_progress(&self, area: Rect, buf: &mut Buffer) {
        let label = self.style(StyleKey::PlayerLabel);
        let (Some((elapsed, right, duration)), Some(bar)) = (self.times(), self.bar_on(area))
        else {
            let elapsed = fmt_duration(self.status.position);
            buf.set_stringn(area.x, area.y, &elapsed, usize::from(area.width), label);
            return;
        };
        buf.set_string(area.x, area.y, &elapsed, label);
        let ratio = self.status.position.as_secs_f64() / duration.as_secs_f64();
        ProgressBar::new(ratio, self.progress, self.theme)
            .knob(true)
            .paused(self.status.state == PlayState::Paused)
            .render(bar, buf);
        buf.set_string(bar.right() + 1, area.y, &right, label);
    }

    fn render_compact(&self, now: &NowPlaying<'_>, text: Rect, buf: &mut Buffer) {
        let track = now.track;
        let title = track.display_title();
        let wanted = text_width(&title).min(TITLE_ROOM);
        let status = self.compact_status(now, text.width, wanted);
        let status_width = text_width(&status);
        let title_room = text.width.saturating_sub(status_width + 2);
        put(
            buf,
            text.x,
            text.y,
            &title,
            title_room,
            self.style(StyleKey::PlayerTitle),
        );
        if status_width <= text.width {
            put(
                buf,
                text.right() - status_width,
                text.y,
                &status,
                status_width,
                self.style(StyleKey::PlayerStatus),
            );
        }
        if text.height > 1 {
            let artist = track
                .artist
                .as_deref()
                .or(track.album_artist.as_deref())
                .map(shown_joined);
            let artist = artist.as_deref();
            let album = track.shown_album(self.show_editions);
            let mut x = text.x;
            let mut room = text.width;
            if let Some(artist) = artist {
                let drawn = put(
                    buf,
                    x,
                    text.y + 1,
                    artist,
                    room,
                    self.style(StyleKey::PlayerArtist),
                );
                x += drawn;
                room -= drawn;
            }
            if let Some(album) = album {
                let separator = if artist.is_some() { " · " } else { "" };
                let drawn = put(
                    buf,
                    x,
                    text.y + 1,
                    separator,
                    room,
                    self.style(StyleKey::PlayerLabel),
                );
                put(
                    buf,
                    x + drawn,
                    text.y + 1,
                    &album,
                    room - drawn,
                    self.style(StyleKey::PlayerAlbum),
                );
            }
        }
        if text.height > 2 {
            put(
                buf,
                text.x,
                text.y + 2,
                &compact_details(track),
                text.width,
                self.style(StyleKey::PlayerLabel),
            );
        }
        if let Some(row) = self.progress_row(text) {
            self.render_progress(row, buf);
        }
    }

    fn render_expanded(&self, now: &NowPlaying<'_>, text: Rect, buf: &mut Buffer) {
        let track = now.track;
        let status = self.expanded_status(now);
        let label_style = self.style(StyleKey::PlayerLabel);
        // Each line: its label, its value and style, and a dim `+N` after it.
        let mut lines: Vec<(Option<&str>, String, StyleKey, Option<String>)> = vec![(
            None,
            track.display_title().into_owned(),
            StyleKey::PlayerTitle,
            None,
        )];
        if let Some(artist) = track.artist.as_deref().or(track.album_artist.as_deref()) {
            lines.push((None, shown_joined(artist), StyleKey::PlayerArtist, None));
        }
        if let Some(album) = track.shown_album(self.show_editions) {
            lines.push((None, album.into_owned(), StyleKey::PlayerAlbum, None));
        }
        if let Some(number) = track_line(track) {
            lines.push((Some("Track"), number, StyleKey::Text, None));
        }
        if let Some(year) = track.year {
            lines.push((Some("Year"), year.to_string(), StyleKey::Text, None));
        }
        if !track.genres.is_empty() {
            let (genres, left_out) = shown_values(&track.genres, EXPANDED_GENRES);
            let more = more_values(left_out);
            lines.push((Some("Genre"), genres, StyleKey::Text, more));
        }
        lines.push((
            Some("Format"),
            self.format_line(track),
            StyleKey::Text,
            None,
        ));
        // The last line is the position bar.
        let field_rows = usize::from(text.height.saturating_sub(1));
        for (row, (label, value, key, more)) in lines.iter().take(field_rows).enumerate() {
            let y = text.y + u16::try_from(row).unwrap_or(0);
            let status = status.get(row).map_or("", String::as_str);
            let status_width = text_width(status);
            let room = text.width.saturating_sub(if status.is_empty() {
                0
            } else {
                status_width + 2
            });
            let mut x = text.x;
            let mut left = room;
            if let Some(label) = label {
                let drawn = put(buf, x, y, &format!("{label:<8}"), left, label_style);
                x += drawn;
                left -= drawn;
            }
            // The `+N` keeps its room; the values are cut before it.
            let more = more.as_deref().map(|more| format!(" {more}"));
            let more_width = more.as_deref().map_or(0, text_width);
            let drawn = put(
                buf,
                x,
                y,
                value,
                left.saturating_sub(more_width),
                self.style(*key),
            );
            if let Some(more) = &more {
                put(buf, x + drawn, y, more, left - drawn, label_style);
            }
            if !status.is_empty() && status_width <= text.width {
                put(
                    buf,
                    text.right() - status_width,
                    y,
                    status,
                    status_width,
                    self.style(StyleKey::PlayerStatus),
                );
            }
        }
        // Status lines past the fields (a track with few tags).
        let first = lines.len().min(field_rows);
        for (row, entry) in status.iter().enumerate().take(field_rows).skip(first) {
            let y = text.y + u16::try_from(row).unwrap_or(0);
            let status_width = text_width(entry);
            if status_width <= text.width {
                put(
                    buf,
                    text.right() - status_width,
                    y,
                    entry,
                    status_width,
                    self.style(StyleKey::PlayerStatus),
                );
            }
        }
        if let Some(row) = self.progress_row(text) {
            self.render_progress(row, buf);
        }
    }

    fn render_idle(&self, text: Rect, buf: &mut Buffer) {
        let (library, queue) = self.idle_keys;
        let message = format!(
            "{} Nothing playing — press {library} to browse or {queue} for the queue",
            self.icons.stopped
        );
        put(
            buf,
            text.x,
            text.y,
            &message,
            text.width,
            self.style(StyleKey::TextDim),
        );
    }
}

impl PlayerPanel<'_> {
    /// The panel in `area` split into the artwork's columns, if it has them, and the text's.
    /// `None` when it's too small to draw.
    fn split(&self, area: Rect) -> Option<(Option<Rect>, Rect)> {
        let area = Rect {
            height: area.height.min(self.layout.rows()),
            ..area
        };
        if area.width < 3 || area.is_empty() {
            return None;
        }
        let mut text = Rect {
            x: area.x + 1,
            width: area.width - 2,
            ..area
        };
        let mut art = None;
        if let (Some(cols), Some(_)) = (self.art_cols(area), self.art) {
            let gap = match self.layout {
                PlayerLayout::Compact => 2,
                PlayerLayout::Expanded => 3,
            };
            if cols + gap < text.width {
                art = Some(Rect {
                    width: cols,
                    ..text
                });
                text.x += cols + gap;
                text.width -= cols + gap;
            }
        }
        Some((art, text))
    }
}

impl Widget for PlayerPanel<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let Some((art, text)) = self.split(area) else {
            return;
        };
        if let (Some(art), Some(painter)) = (art, self.art) {
            let key = self.now.map_or(&IDLE_ART, |now| now.art);
            painter.draw(art, buf, key);
        }
        match &self.now {
            None => self.render_idle(text, buf),
            Some(now) => match self.layout {
                PlayerLayout::Compact => self.render_compact(now, text, buf),
                PlayerLayout::Expanded => self.render_expanded(now, text, buf),
            },
        }
    }
}

/// `Disc 2 · Track 6 · 1979 · Progressive Rock · FLAC/16·44.1k`, without what's missing.
fn compact_details(track: &Track) -> String {
    let mut number = Vec::new();
    if let Some(disc) = shown_disc(track) {
        number.push(format!("Disc {disc}"));
    }
    if let Some(track_no) = track.track_no {
        number.push(format!("Track {track_no}"));
    }
    let groups: Vec<String> = [
        (!number.is_empty()).then(|| number.join(" · ")),
        track.year.map(|year| year.to_string()),
        values_field(&track.genres, COMPACT_GENRES),
        Some(track.audio.short()),
    ]
    .into_iter()
    .flatten()
    .filter(|group| !group.is_empty())
    .collect();
    groups.join(" · ")
}

/// `6 of 13 (Disc 2)`, without what's missing.
fn track_line(track: &Track) -> Option<String> {
    let number = track.track_no.map(|track_no| match track.track_total {
        Some(total) => format!("{track_no} of {total}"),
        None => track_no.to_string(),
    });
    let disc = shown_disc(track).map(|disc| format!("(Disc {disc})"));
    match (number, disc) {
        (Some(number), Some(disc)) => Some(format!("{number} {disc}")),
        (Some(number), None) => Some(number),
        (None, disc) => disc,
    }
}

/// The disc, when the album has more than one: the library knows it does, or the track's own
/// tags say so.
fn shown_disc(track: &Track) -> Option<u32> {
    let disc = track.disc();
    let several = track.multi_disc || disc > 1 || track.disc_total.is_some_and(|total| total > 1);
    several.then_some(disc)
}

fn text_width(text: &str) -> u16 {
    u16::try_from(width(text)).unwrap_or(u16::MAX)
}

/// Draws `text` at (`x`, `y`), cut to `room` columns with an ellipsis. Returns the columns used.
fn put(buf: &mut Buffer, x: u16, y: u16, text: &str, room: u16, style: Style) -> u16 {
    if room == 0 {
        return 0;
    }
    let text = ellipsize_end(text, usize::from(room));
    let (end, _) = buf.set_stringn(x, y, &text, usize::from(room), style);
    end - x
}
