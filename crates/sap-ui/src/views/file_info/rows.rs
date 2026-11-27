// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! File info's rows (DESIGN.md §3.6c): what a [`FileInfo`] holds, in four groups, each value as
//! text. A field the file doesn't have is left out.

use std::time::SystemTime;

use sap_core::model::{FileInfo, InfoField, OtherValue, PictureInfo};
use sap_core::text::{
    SHOWN_JOINED, count_noun, fmt_binary_bytes, fmt_duration, fmt_gain, fmt_relative_time,
    shown_joined,
};

/// One row of File info.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Row {
    /// A gap between groups.
    Blank,
    /// A group's heading.
    Heading(&'static str),
    /// A labelled value.
    Field {
        /// What it is: a field's name, or an item's key as written.
        label: String,
        /// The value, as one line of text; wrapped when drawn.
        value: String,
    },
}

impl Row {
    fn field(label: &str, value: impl Into<String>) -> Self {
        Self::Field {
            label: label.to_owned(),
            value: value.into(),
        }
    }
}

/// How many rows the file's own group has: the rows beside the cover.
#[cfg(test)]
pub(super) fn file_rows(rows: &[Row]) -> usize {
    rows.iter().take_while(|row| **row != Row::Blank).count()
}

/// The rows for `info`, with times relative to `now`.
pub(super) fn rows(info: &FileInfo, now: SystemTime) -> Vec<Row> {
    let track = &info.track;
    let joined = |values: &[String]| (!values.is_empty()).then(|| values.join(SHOWN_JOINED));
    let field = |field| joined(info.field(field));

    let mut rows = Vec::new();
    let file = [
        ("Format", Some(format(info))),
        ("Audio", Some(track.audio.long())),
        ("Duration", track.duration.map(fmt_duration)),
        ("File size", Some(fmt_binary_bytes(info.size))),
        (
            "Modified",
            info.modified
                .map(|modified| fmt_relative_time(modified, now)),
        ),
        ("Tag format", tag_formats(info)),
        ("Encoder", field(InfoField::Encoder)),
        ("Cover", Some(cover(&info.pictures))),
    ];
    push_fields(&mut rows, file);

    let artists = track.artists.join("; ");
    let credited = (!track.artists.is_empty() && track.artist.as_deref() != Some(&artists))
        .then(|| track.artists.join(SHOWN_JOINED));
    let lyrics = info.field(InfoField::Lyrics);
    let lyrics = (!lyrics.is_empty()).then(|| {
        let lines = lyrics
            .iter()
            .map(|text| text.lines().count())
            .sum::<usize>();
        count_noun(lines as u64, "line", "lines")
    });
    group(
        &mut rows,
        "Tags",
        [
            ("Title", track.title.clone()),
            ("Artist", track.artist.as_deref().map(shown_joined)),
            ("Artists", credited),
            ("Album", track.album.clone()),
            ("Edition", track.edition.clone()),
            (
                "Album artist",
                track.album_artist.as_deref().map(shown_joined),
            ),
            ("Track", of(track.track_no, track.track_total)),
            ("Disc", of(track.disc_no, track.disc_total)),
            ("Date", field(InfoField::Date)),
            ("Original date", field(InfoField::OriginalDate)),
            ("Release date", field(InfoField::ReleaseDate)),
            ("Genre", joined(&track.genres)),
            ("Compilation", track.compilation.then(|| "yes".to_owned())),
            ("Composer", field(InfoField::Composer)),
            ("Comment", field(InfoField::Comment)),
            ("Publisher", field(InfoField::Publisher)),
            ("Copyright", field(InfoField::Copyright)),
            ("ISRC", field(InfoField::Isrc)),
            ("Sort title", track.sort_title.clone()),
            ("Sort artist", track.sort_artist.clone()),
            ("Sort album artist", track.sort_album_artist.clone()),
            ("Sort album", track.sort_album.clone()),
            ("Lyrics", lyrics),
        ],
    );
    let gain = &track.replay_gain;
    group(
        &mut rows,
        "ReplayGain",
        [
            ("Track", gain_and_peak(gain.track, gain.track_peak)),
            ("Album", gain_and_peak(gain.album, gain.album_peak)),
        ],
    );
    let ids = &track.musicbrainz;
    group(
        &mut rows,
        "MusicBrainz",
        [
            ("Recording", ids.recording.clone()),
            ("Release", ids.release.clone()),
            ("Release group", ids.release_group.clone()),
            ("Artist", field(InfoField::MusicBrainzArtist)),
            ("Album artist", field(InfoField::MusicBrainzAlbumArtist)),
        ],
    );
    if !info.other.is_empty() {
        rows.extend([Row::Blank, Row::Heading("Other tags")]);
        rows.extend(info.other.iter().map(|item| {
            let value = match &item.value {
                OtherValue::Text(values) => values.join(SHOWN_JOINED),
                OtherValue::Binary(Some(bytes)) => {
                    format!("binary, {}", fmt_binary_bytes(*bytes as u64))
                }
                OtherValue::Binary(None) => "binary".to_owned(),
            };
            Row::field(&item.key, value)
        }));
    }
    rows
}

/// The fields that have a value.
fn push_fields<const N: usize>(rows: &mut Vec<Row>, fields: [(&str, Option<String>); N]) {
    rows.extend(fields.into_iter().filter_map(|(label, value)| {
        value
            .filter(|value| !value.is_empty())
            .map(|value| Row::field(label, value))
    }));
}

/// A group under `heading`, after a gap, when any of its fields has a value.
fn group<const N: usize>(
    rows: &mut Vec<Row>,
    heading: &'static str,
    fields: [(&str, Option<String>); N],
) {
    let mut fields_rows = Vec::new();
    push_fields(&mut fields_rows, fields);
    if !fields_rows.is_empty() {
        rows.extend([Row::Blank, Row::Heading(heading)]);
        rows.extend(fields_rows);
    }
}

/// The container, and an MP4's brand: `MPEG-4 · Apple audio with iTunes info`.
fn format(info: &FileInfo) -> String {
    let container = info.container.to_string();
    match info
        .brand
        .as_deref()
        .map(str::trim)
        .filter(|brand| !brand.is_empty())
    {
        Some(brand) => format!("{container} · {}", brand_name(brand)),
        None => container,
    }
}

/// An MP4 major brand as `mediainfo` names it, or as written.
fn brand_name(brand: &str) -> &str {
    match brand {
        "M4A" => "Apple audio with iTunes info",
        "M4B" => "Apple audiobook",
        "M4P" => "Apple protected audio",
        "isom" => "Base Media",
        "mp42" => "Base Media / Version 2",
        other => other,
    }
}

/// The tag formats joined with ` + `: `ID3v2.3 + ID3v1`.
fn tag_formats(info: &FileInfo) -> Option<String> {
    let formats: Vec<String> = info.tag_formats.iter().map(ToString::to_string).collect();
    (!formats.is_empty()).then(|| formats.join(" + "))
}

/// The cover: the first picture's kind, format, pixel size and bytes, and how many pictures
/// there are when there's more than one; `none` without one.
fn cover(pictures: &[PictureInfo]) -> String {
    let Some(first) = pictures.first() else {
        return "none".to_owned();
    };
    let mut parts = vec![first.kind.to_string()];
    parts.extend(first.format.clone());
    parts.extend(
        first
            .dimensions
            .map(|(width, height)| format!("{width}×{height}")),
    );
    parts.push(fmt_binary_bytes(first.bytes as u64));
    if pictures.len() > 1 {
        parts.push(format!("{} pictures", pictures.len()));
    }
    parts.join(" · ")
}

/// A number and its total: `6 of 13`, `6`, or `of 13`.
fn of(number: Option<u32>, total: Option<u32>) -> Option<String> {
    match (number, total) {
        (Some(number), Some(total)) => Some(format!("{number} of {total}")),
        (Some(number), None) => Some(number.to_string()),
        (None, Some(total)) => Some(format!("of {total}")),
        (None, None) => None,
    }
}

/// A ReplayGain adjustment and peak: `−7.2 dB · peak 0.988`.
fn gain_and_peak(gain: Option<f32>, peak: Option<f32>) -> Option<String> {
    let peak = peak.map(|peak| format!("peak {peak:.3}"));
    match (gain.map(fmt_gain), peak) {
        (Some(gain), Some(peak)) => Some(format!("{gain} · {peak}")),
        (gain, peak) => gain.or(peak),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use sap_core::model::{
        AudioProperties, Codec, Container, Locator, OtherItem, PictureKind, TagFormat, Track,
    };

    use super::*;

    fn info() -> FileInfo {
        let mut track = Track::untagged(
            Locator::File("/music/song.m4a".into()),
            AudioProperties {
                bitrate_kbps: Some(266),
                sample_rate: Some(48_000),
                ..AudioProperties::new(Codec::Aac(sap_core::model::AacProfile::Lc))
            },
        );
        track.duration = Some(Duration::from_secs(313));
        FileInfo {
            track,
            container: Container::Mpeg4,
            brand: Some("M4A ".to_owned()),
            size: 10_412_359,
            modified: Some(SystemTime::UNIX_EPOCH),
            tag_formats: vec![TagFormat::Mp4],
            fields: Vec::new(),
            pictures: Vec::new(),
            other: Vec::new(),
        }
    }

    fn labels(rows: &[Row]) -> Vec<&str> {
        rows.iter()
            .map(|row| match row {
                Row::Blank => "",
                Row::Heading(heading) => heading,
                Row::Field { label, .. } => label,
            })
            .collect()
    }

    fn value<'a>(rows: &'a [Row], label: &str) -> Option<&'a str> {
        rows.iter().find_map(|row| match row {
            Row::Field { label: l, value } if l == label => Some(value.as_str()),
            _ => None,
        })
    }

    #[test]
    fn an_untagged_file_has_only_its_own_group() {
        let rows = rows(&info(), SystemTime::UNIX_EPOCH + Duration::from_hours(72));
        assert_eq!(
            labels(&rows),
            [
                "Format",
                "Audio",
                "Duration",
                "File size",
                "Modified",
                "Tag format",
                "Cover"
            ]
        );
        assert_eq!(file_rows(&rows), 7);
        assert_eq!(
            value(&rows, "Format"),
            Some("MPEG-4 · Apple audio with iTunes info")
        );
        assert_eq!(value(&rows, "Duration"), Some("5:13"));
        assert_eq!(value(&rows, "File size"), Some("9.93 MiB"));
        assert_eq!(value(&rows, "Modified"), Some("3 days ago"));
        assert_eq!(value(&rows, "Tag format"), Some("iTunes (MP4)"));
        assert_eq!(value(&rows, "Cover"), Some("none"), "shown when empty");
    }

    #[test]
    fn brands_and_containers() {
        let mut info = info();
        for (brand, shown) in [
            (Some("M4B "), "MPEG-4 · Apple audiobook"),
            (Some("dash"), "MPEG-4 · dash"),
            (Some("    "), "MPEG-4"),
            (None, "MPEG-4"),
        ] {
            info.brand = brand.map(str::to_owned);
            assert_eq!(format(&info), shown, "{brand:?}");
        }
        info.container = Container::MpegAudio;
        info.brand = None;
        assert_eq!(format(&info), "MPEG Audio");
        info.tag_formats = vec![TagFormat::Id3v2(Some(3)), TagFormat::Id3v1];
        assert_eq!(tag_formats(&info).as_deref(), Some("ID3v2.3 + ID3v1"));
    }

    #[test]
    fn the_cover_row_describes_the_first_picture() {
        let picture = |kind, format: Option<&str>, dimensions| PictureInfo {
            kind,
            format: format.map(str::to_owned),
            dimensions,
            bytes: 160_768,
        };
        assert_eq!(
            cover(&[picture(
                PictureKind::FrontCover,
                Some("JPEG"),
                Some((600, 600))
            )]),
            "Front cover · JPEG · 600×600 · 157 KiB"
        );
        assert_eq!(
            cover(&[
                picture(PictureKind::FrontCover, Some("PNG"), Some((300, 300))),
                picture(PictureKind::BackCover, None, None),
                picture(PictureKind::Artist, None, None),
            ]),
            "Front cover · PNG · 300×300 · 157 KiB · 3 pictures"
        );
        assert_eq!(
            cover(&[picture(PictureKind::Other, None, None)]),
            "Other · 157 KiB",
            "what isn't known is left out"
        );
    }

    fn others() -> Vec<OtherItem> {
        let item = |key: &str, value| OtherItem {
            key: key.to_owned(),
            value,
        };
        vec![
            item("iTunSMPB", OtherValue::Text(vec!["00000000".to_owned()])),
            item(
                "MOOD",
                OtherValue::Text(vec!["Upbeat".to_owned(), "Quirky".to_owned()]),
            ),
            item("PRIV:com.example", OtherValue::Binary(Some(2150))),
            item("ETCO", OtherValue::Binary(None)),
        ]
    }

    #[test]
    fn the_groups_follow_with_their_headings() {
        let mut info = info();
        let track = &mut info.track;
        track.title = Some("Home Again".to_owned());
        track.artist = Some("Daft Punk; Pharrell Williams".to_owned());
        track.artists = vec!["Daft Punk".to_owned(), "Pharrell Williams".to_owned()];
        track.track_no = Some(1);
        track.track_total = Some(9);
        track.disc_total = Some(2);
        track.genres = vec!["Rock".to_owned(), "New Wave".to_owned()];
        track.compilation = true;
        track.replay_gain.track = Some(-7.21);
        track.replay_gain.track_peak = Some(0.988_525);
        track.replay_gain.album_peak = Some(1.0);
        track.musicbrainz.recording = Some("4cd1".to_owned());
        info.fields = vec![
            (InfoField::Encoder, vec!["Lavf63.1.102".to_owned()]),
            (InfoField::Date, vec!["1987-03-02".to_owned()]),
            (
                InfoField::Lyrics,
                vec!["One\nTwo".to_owned(), "Three".to_owned()],
            ),
            (InfoField::MusicBrainzArtist, vec!["166b".to_owned()]),
        ];
        info.other = others();
        let rows = rows(&info, SystemTime::UNIX_EPOCH);
        assert_eq!(
            labels(&rows),
            [
                "Format",
                "Audio",
                "Duration",
                "File size",
                "Modified",
                "Tag format",
                "Encoder",
                "Cover",
                "",
                "Tags",
                "Title",
                "Artist",
                "Track",
                "Disc",
                "Date",
                "Genre",
                "Compilation",
                "Lyrics",
                "",
                "ReplayGain",
                "Track",
                "Album",
                "",
                "MusicBrainz",
                "Recording",
                "Artist",
                "",
                "Other tags",
                "iTunSMPB",
                "MOOD",
                "PRIV:com.example",
                "ETCO",
            ],
            "the credited artists are the Artist's values, so no Artists row"
        );
        assert_eq!(
            value(&rows, "Artist"),
            Some("Daft Punk / Pharrell Williams")
        );
        assert_eq!(value(&rows, "Track"), Some("1 of 9"));
        assert_eq!(value(&rows, "Disc"), Some("of 2"));
        assert_eq!(value(&rows, "Genre"), Some("Rock / New Wave"));
        assert_eq!(value(&rows, "Lyrics"), Some("3 lines"));
        assert_eq!(value(&rows, "MOOD"), Some("Upbeat / Quirky"));
        assert_eq!(value(&rows, "PRIV:com.example"), Some("binary, 2.10 KiB"));
        assert_eq!(value(&rows, "ETCO"), Some("binary"));
        let gains: Vec<&str> = rows
            .iter()
            .filter_map(|row| match row {
                Row::Field { label, value } if label == "Track" || label == "Album" => {
                    Some(value.as_str())
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            gains,
            ["1 of 9", "\u{2212}7.2 dB · peak 0.989", "peak 1.000"]
        );
    }

    #[test]
    fn credited_artists_that_differ_get_a_row() {
        let mut info = info();
        info.track.artist = Some("Daft Punk feat. Pharrell Williams".to_owned());
        info.track.artists = vec!["Daft Punk".to_owned(), "Pharrell Williams".to_owned()];
        let rows = rows(&info, SystemTime::UNIX_EPOCH);
        assert_eq!(
            value(&rows, "Artists"),
            Some("Daft Punk / Pharrell Williams")
        );
    }

    #[test]
    fn the_edition_follows_the_album() {
        let mut info = info();
        info.track.album = Some("Fear of the Dark".to_owned());
        info.track.edition = Some("2015 Remaster".to_owned());
        info.track.album_artist = Some("Iron Maiden".to_owned());
        let rows = rows(&info, SystemTime::UNIX_EPOCH);
        let labels = labels(&rows);
        let tags = labels.iter().position(|&label| label == "Tags").unwrap();
        assert_eq!(
            labels[tags + 1..tags + 4],
            ["Album", "Edition", "Album artist"]
        );
        assert_eq!(value(&rows, "Edition"), Some("2015 Remaster"));
    }
}
