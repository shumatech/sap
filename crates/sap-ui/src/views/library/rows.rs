// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The Library's entries (DESIGN.md §3.6 *Entry styles*).
//!
//! ```text
//! artwork  ▓▓▓▓▓▓ Pink Floyd          text  Pink Floyd
//!          ▓▓▓▓▓▓ 15 albums                 Wish You Were Here (1975)
//!          ▓▓▓▓▓▓ 165 tracks                ▶4  Wish You Were Here
//!
//! details  Pink Floyd
//!          15 albums · 165 tracks
//!
//! tracks    4  Wish You Were Here            all albums   Shine On You Crazy Diamond
//!              5:34 · 1975 · Rock · FLAC/16·44.1k              Wish You Were Here (1975) · 13:38
//!
//! tracks,   4  Wish You Were Here
//! 3 lines      5:34 · 1975 · Progressive Rock / Psychedelic Rock
//!              FLAC · 16-bit · 44.1 kHz · Stereo · 1,011 kbps
//! ```
//!
//! Artists and albums take three lines beside their artwork, two (the details on one line), or
//! one; tracks take three lines (every genre, and the whole format), two, or one.
//! The *All artists* and *All albums* entries show totals where the others show counts,
//! and under *All albums* a track shows its album where it would show its number.

use std::borrow::Cow;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use sap_core::model::{AlbumRow, ArtKey, ArtistRow, GenericArt, TrackRow};
use sap_core::ports::Totals;
use sap_core::text::{
    count_noun, ellipsize_end, fmt_duration, fmt_total, shown_joined, values_field, width,
};

use crate::theme::StyleKey;
use crate::views::LIST_GENRES;
use crate::widgets::{ListRow, RowContext, put_found};

/// How a pane's entries look (`v` cycles them).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EntryStyle {
    /// Artists and albums in three lines beside their artwork, or as [`EntryStyle::Details`]
    /// when there's no artwork; tracks in three lines: the title, then the time, year and every
    /// genre, then the whole format.
    #[default]
    Artwork,
    /// Artists and albums in two lines, the name and then its details; tracks in two lines.
    Details,
    /// One line an entry.
    Text,
}

impl EntryStyle {
    /// The style after this one: one line, then two, then three when the pane has a `tall`
    /// style (the Tracks pane, or one showing artwork), then one line again. Without one, it's
    /// one line or two.
    #[must_use]
    pub const fn next(self, tall: bool) -> Self {
        match self {
            Self::Text => Self::Details,
            Self::Details if tall => Self::Artwork,
            Self::Details | Self::Artwork => Self::Text,
        }
    }

    /// Lines a track takes in this style.
    pub(super) const fn track_lines(self) -> u16 {
        match self {
            Self::Text => 1,
            Self::Details => 2,
            Self::Artwork => TALL_LINES,
        }
    }
}

/// Lines in an artist or album entry beside its artwork: as tall as the artwork.
pub(super) const TALL_LINES: u16 = 3;

/// Columns between a track's number and its title.
const NUMBER_GAP: u16 = 2;

/// How far a track's second line under *All albums* is indented.
const DETAIL_INDENT: u16 = 4;

/// How an artist or album pane's entries are drawn this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Look {
    /// One line, two, or [`TALL_LINES`].
    pub(super) lines: u16,
    /// The artwork's width, or 0 for none: only in [`TALL_LINES`].
    pub(super) art: u16,
}

/// An entry of the Artists or Albums pane.
#[derive(Debug, Clone, Copy)]
pub(super) enum Entry<'a> {
    /// *All artists*, with the view's totals.
    AllArtists(Totals),
    /// An artist.
    Artist(&'a ArtistRow),
    /// *All albums*, with the Artists entry's totals.
    AllAlbums(Totals),
    /// An album.
    Album(&'a AlbumRow),
}

/// An artist or album row.
#[derive(Debug, Clone, Copy)]
pub(super) struct EntryRow<'a> {
    pub(super) entry: Entry<'a>,
    pub(super) look: Look,
}

/// `165 tracks · 11h 52m`, the time left out when there's none.
fn tracks_and_time(tracks: u64, time: std::time::Duration) -> String {
    let tracks = count_noun(tracks, "track", "tracks");
    if time.is_zero() {
        tracks
    } else {
        format!("{tracks} · {}", fmt_total(time))
    }
}

impl EntryRow<'_> {
    /// The single line of the text style.
    fn line(&self) -> Cow<'_, str> {
        match self.entry {
            Entry::AllArtists(_) => "All artists".into(),
            Entry::AllAlbums(_) => "All albums".into(),
            Entry::Artist(artist) => artist.name.as_str().into(),
            Entry::Album(album) => match album.year {
                Some(year) => format!("{} ({year})", album.title).into(),
                None => album.title.as_str().into(),
            },
        }
    }

    /// The name and two lines of details, for the artwork style; the details style puts the two
    /// on one line.
    fn lines(&self) -> [Cow<'_, str>; 3] {
        match self.entry {
            Entry::AllArtists(totals) => [
                "All artists".into(),
                count_noun(totals.artists, "artist", "artists").into(),
                count_noun(totals.tracks, "track", "tracks").into(),
            ],
            Entry::Artist(artist) => [
                artist.name.as_str().into(),
                count_noun(artist.album_count, "album", "albums").into(),
                count_noun(artist.track_count, "track", "tracks").into(),
            ],
            Entry::AllAlbums(totals) => [
                "All albums".into(),
                count_noun(totals.albums, "album", "albums").into(),
                tracks_and_time(totals.tracks, totals.duration).into(),
            ],
            Entry::Album(album) => [
                album.title.as_str().into(),
                album
                    .year
                    .map(|year| year.to_string())
                    .unwrap_or_default()
                    .into(),
                tracks_and_time(album.track_count, album.duration).into(),
            ],
        }
    }

    fn art(&self) -> ArtKey {
        match self.entry {
            Entry::AllArtists(_) | Entry::AllAlbums(_) => ArtKey::Generic(GenericArt::Stack),
            Entry::Artist(artist) => ArtKey::Artist(artist.id),
            Entry::Album(album) => ArtKey::Album(album.id),
        }
    }
}

impl ListRow for EntryRow<'_> {
    fn height(&self) -> u16 {
        self.look.lines
    }

    fn render(&self, area: Rect, buf: &mut Buffer, context: &RowContext<'_>) {
        let theme = context.theme;
        let text = theme.style(StyleKey::Text);
        let matched = theme.style(StyleKey::ListMatch);
        if self.look.lines == 1 {
            let line = self.line();
            put_found(
                buf,
                area.x,
                area.y,
                area.right(),
                &line,
                text,
                context.highlights,
                matched,
            );
            return;
        }
        let mut x = area.x;
        if self.look.art > 0 {
            let art = Rect {
                width: self.look.art.min(area.width),
                height: TALL_LINES,
                ..area
            };
            context.draw_art(art, buf, &self.art());
            x = x.saturating_add(self.look.art + 1);
        }
        let secondary = theme.style(StyleKey::ListSecondary);
        let styles = [text.add_modifier(Modifier::BOLD), secondary, secondary];
        let mut lines = self.lines().to_vec();
        if self.look.lines < TALL_LINES {
            let details: Vec<Cow<'_, str>> = lines
                .drain(1..)
                .filter(|detail| !detail.is_empty())
                .collect();
            lines.push(details.join(" · ").into());
        }
        for (n, ((line, style), y)) in lines
            .iter()
            .zip(styles)
            .zip(area.y..area.bottom())
            .enumerate()
        {
            // Quick-find matches the name, the first line.
            let highlights = if n == 0 { context.highlights } else { &[] };
            put_found(buf, x, y, area.right(), line, style, highlights, matched);
        }
    }

    fn art_width(&self) -> u16 {
        self.look.art
    }

    fn search_text(&self) -> &str {
        match self.entry {
            Entry::Artist(artist) => &artist.name,
            Entry::Album(album) => &album.title,
            Entry::AllArtists(_) | Entry::AllAlbums(_) => "",
        }
    }
}

/// How the Tracks pane's rows are drawn this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TrackLook {
    /// One line, two, or [`TALL_LINES`].
    pub(super) lines: u16,
    /// Under *All albums*: the album instead of the number.
    pub(super) all_albums: bool,
    /// The widest track number.
    pub(super) number: u16,
}

impl TrackLook {
    /// For `rows`.
    pub(super) fn new(rows: &[TrackRow], lines: u16, all_albums: bool) -> Self {
        let number = rows
            .iter()
            .filter_map(|row| row.track_no)
            .map(|number| number.to_string().len())
            .max()
            .unwrap_or(1);
        Self {
            lines,
            all_albums,
            number: u16::try_from(number).unwrap_or(u16::MAX),
        }
    }
}

/// A row of the Tracks pane.
#[derive(Debug, Clone, Copy)]
pub(super) struct TrackEntry<'a> {
    pub(super) row: &'a TrackRow,
    pub(super) look: TrackLook,
    /// It's the track being heard.
    pub(super) playing: bool,
    /// The disc to head it with: it's the first track of a disc of an album with more than one.
    pub(super) heading: Option<u32>,
}

impl TrackEntry<'_> {
    /// The title, with the track artist when it isn't the album artist's.
    fn title(&self) -> Cow<'_, str> {
        let row = self.row;
        match &row.artist {
            Some(artist) => format!("{} — {}", row.title, shown_joined(artist)).into(),
            None => row.title.as_str().into(),
        }
    }

    /// `+1 copy`, `+2 copies`, when lower-quality copies are hidden.
    fn copies(&self) -> Option<String> {
        match self.row.alternates {
            0 => None,
            1 => Some("+1 copy".to_owned()),
            n => Some(format!("+{n} copies")),
        }
    }

    /// Under *All albums*, where it stands for the number: `Wish You Were Here (1975)`.
    fn album(&self) -> Option<String> {
        let row = self.row;
        self.look.all_albums.then(|| match row.album_year {
            Some(year) => format!("{} ({year})", row.album),
            None => row.album.clone(),
        })
    }

    /// Under *All albums*, on an album with more than one disc: `Disc 2`.
    fn disc(&self) -> Option<String> {
        let row = self.row;
        (self.look.all_albums && row.multi_disc).then(|| format!("Disc {}", row.disc()))
    }

    /// The track's own year; under *All albums*, only when the album's year doesn't already
    /// say it.
    fn year(&self) -> Option<String> {
        let row = self.row;
        row.year
            .filter(|&year| !self.look.all_albums || row.album_year != Some(year))
            .map(|year| year.to_string())
    }

    /// The second line in `room` columns: `5:34 · 1975 · Progressive Rock · FLAC/16·44.1k`, the
    /// track's own year; or under *All albums*, where the album shows its year,
    /// `Wish You Were Here (1975) · 13:38 · Progressive Rock · FLAC/16·44.1k`, the track's year
    /// shown only when it's another. Up to [`LIST_GENRES`] genres, `+N` for the rest. When it
    /// doesn't fit, the genres are cut to one, then what doesn't fit is left out whole: the
    /// genre first, then the year, then the format.
    fn details(&self, room: usize) -> String {
        let row = self.row;
        let genre = values_field(&row.genres, LIST_GENRES);
        let format = Some(row.audio.short()).filter(|format| !format.is_empty());
        // In the order shown, each with the round it goes in: 0 for never.
        let mut fields = [
            (self.album(), 0),
            (self.disc(), 0),
            (row.duration.map(fmt_duration), 0),
            (self.year(), 3),
            (genre, 2),
            (format, 4),
            (self.copies(), 0),
        ];
        let join = |fields: &[(Option<String>, u8)]| joined(fields.iter().map(|(field, _)| field));
        let mut line = join(&fields);
        for drop in 1..=4 {
            if width(&line) <= room {
                break;
            }
            if drop == 1 {
                let genre = fields.iter_mut().find(|(_, when)| *when == 2);
                if let Some((genre, _)) = genre.filter(|(genre, _)| genre.is_some()) {
                    *genre = values_field(&row.genres, 1);
                }
            }
            for (field, when) in &mut fields {
                if *when == drop {
                    *field = None;
                }
            }
            line = join(&fields);
        }
        line
    }

    /// The three-line style's second line: `5:34 · 1975 · Progressive Rock / Psychedelic
    /// Rock`, every genre; under *All albums*, after the album as [`Self::details`] has it.
    /// Nothing is left out to fit: it's cut at the end.
    fn facts(&self) -> String {
        let row = self.row;
        let fields = [
            self.album(),
            self.disc(),
            row.duration.map(fmt_duration),
            self.year(),
            values_field(&row.genres, usize::MAX),
        ];
        joined(&fields)
    }

    /// The three-line style's third line: the whole format, `FLAC · 16-bit · 44.1 kHz · Stereo
    /// · 1,011 kbps`, then `+1 copy` when lower-quality copies are hidden.
    fn format(&self) -> String {
        let format = Some(self.row.audio.long()).filter(|format| !format.is_empty());
        joined(&[format, self.copies()])
    }
}

/// The fields there are, joined with ` · `.
fn joined<'a>(fields: impl IntoIterator<Item = &'a Option<String>>) -> String {
    fields
        .into_iter()
        .filter_map(Option::as_deref)
        .collect::<Vec<_>>()
        .join(" · ")
}

impl ListRow for TrackEntry<'_> {
    fn height(&self) -> u16 {
        self.look.lines + self.heading()
    }

    fn heading(&self) -> u16 {
        u16::from(self.heading.is_some())
    }

    fn render(&self, area: Rect, buf: &mut Buffer, context: &RowContext<'_>) {
        let theme = context.theme;
        let mut area = area;
        if let Some(disc) = self.heading {
            let style = theme.style(StyleKey::ListHeading);
            put(
                buf,
                area.x + 1,
                area.y,
                area.right(),
                &format!("Disc {disc}"),
                style,
            );
            area.y += 1;
            area.height = area.height.saturating_sub(1);
            if area.height == 0 {
                return;
            }
        }
        let (text, secondary) = if self.playing {
            let playing = theme.style(StyleKey::ListPlaying);
            (playing, playing)
        } else {
            (
                theme.style(StyleKey::Text),
                theme.style(StyleKey::ListSecondary),
            )
        };
        let right = area.right();
        if self.playing {
            put(buf, area.x, area.y, right, context.icons.playing, text);
        }
        let x = area.x.saturating_add(1);
        let look = self.look;
        let title_x = if look.all_albums {
            x
        } else {
            let number = self
                .row
                .track_no
                .map(|number| number.to_string())
                .unwrap_or_default();
            let pad = look.number.saturating_sub(text_width(&number));
            put(
                buf,
                x.saturating_add(pad),
                area.y,
                right,
                &number,
                secondary,
            );
            x.saturating_add(look.number + NUMBER_GAP)
        };
        let title = if look.all_albums && look.lines == 1 {
            let row = self.row;
            if row.multi_disc {
                format!("{} · {} · Disc {}", self.title(), row.album, row.disc()).into()
            } else {
                format!("{} · {}", self.title(), row.album).into()
            }
        } else {
            self.title()
        };
        let matched = theme.style(StyleKey::ListMatch);
        put_found(
            buf,
            title_x,
            area.y,
            right,
            &title,
            text,
            context.highlights,
            matched,
        );
        if look.lines == 1 {
            return;
        }
        let detail_x = if look.all_albums {
            x.saturating_add(DETAIL_INDENT)
        } else {
            title_x
        };
        let details = if look.lines == 2 {
            let room = usize::from(right.saturating_sub(detail_x));
            vec![self.details(room)]
        } else {
            vec![self.facts(), self.format()]
        };
        for (line, y) in details.iter().zip(area.y + 1..area.bottom()) {
            put(buf, detail_x, y, right, line, secondary);
        }
    }

    fn search_text(&self) -> &str {
        &self.row.title
    }
}

fn text_width(text: &str) -> u16 {
    u16::try_from(width(text)).unwrap_or(u16::MAX)
}

/// Draws `text` at (`x`, `y`), cut with an ellipsis at `right`.
fn put(buf: &mut Buffer, x: u16, y: u16, right: u16, text: &str, style: Style) {
    let room = usize::from(right.saturating_sub(x));
    if room == 0 || text.is_empty() {
        return;
    }
    buf.set_stringn(x, y, ellipsize_end(text, room), room, style);
}
