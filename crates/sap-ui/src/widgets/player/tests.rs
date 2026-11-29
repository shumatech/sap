// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use sap_core::model::{AlbumId, AudioProperties, Channels, Codec, Locator};

use super::*;
use crate::graphics::testing::{FakeArt, blocks_cache, caps};
use crate::graphics::{Artwork, ArtworkCache};
use crate::snapshot;

/// DESIGN.md §3.4's track.
fn numb() -> Track {
    let mut audio = AudioProperties::new(Codec::Flac);
    audio.bit_depth = Some(16);
    audio.sample_rate = Some(44_100);
    audio.channels = Some(Channels::from_count(2));
    audio.bitrate_kbps = Some(1011);
    Track {
        title: Some("Comfortably Numb".into()),
        artist: Some("Pink Floyd".into()),
        album: Some("The Wall".into()),
        genres: vec!["Progressive Rock".into()],
        year: Some(1979),
        track_no: Some(6),
        track_total: Some(13),
        disc_no: Some(2),
        disc_total: Some(2),
        duration: Some(Duration::from_secs(6 * 60 + 23)),
        ..Track::untagged(Locator::File("/music/numb.flac".into()), audio)
    }
}

fn playing(state: PlayState) -> PlayerStatus {
    PlayerStatus {
        state,
        entry: None,
        position: Duration::from_secs(2 * 60 + 41),
        duration: Some(Duration::from_secs(6 * 60 + 23)),
        volume: 70,
        muted: false,
    }
}

const RED_ALBUM: ArtKey = ArtKey::Album(AlbumId(1));

/// Draws the panel twice, so the artwork is ready the second time.
fn render(
    make: impl Fn(Option<&ArtPainter<'_>>) -> String,
    cache: Option<&mut ArtworkCache>,
) -> String {
    match cache {
        None => make(None),
        Some(cache) => {
            let painter = ArtPainter::new(cache);
            make(Some(&painter));
            let used = painter.into_used();
            cache.update(used);
            while cache.poll() {}
            let painter = ArtPainter::new(cache);
            make(Some(&painter))
        }
    }
}

/// The text on each of the first `rows` lines, after `skip` columns of artwork.
fn text_after_art(rendered: &str, rows: u16, skip: usize) -> Vec<String> {
    rendered
        .lines()
        .take(usize::from(rows))
        .map(|line| {
            let line = line.trim_matches('│');
            line.chars()
                .skip(skip)
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect()
}

/// Checks a position line: the times at either end, the knob, and the bar between.
fn assert_bar(line: &str, elapsed: &str, right: &str) {
    assert!(line.starts_with(&format!("{elapsed} ━")), "{line}");
    assert!(line.ends_with(&format!("· {right}")), "{line}");
    assert_eq!(line.matches('●').count(), 1, "{line}");
}

struct Case {
    label: &'static str,
    track: Option<Track>,
    status: PlayerStatus,
    layout: PlayerLayout,
    repeat: RepeatMode,
    time_right: TimeRight,
    replay_gain: GainMode,
    show_editions: bool,
    width: u16,
}

impl Case {
    fn new(label: &'static str) -> Self {
        Self {
            label,
            track: Some(numb()),
            status: playing(PlayState::Playing),
            layout: PlayerLayout::Compact,
            repeat: RepeatMode::All,
            time_right: TimeRight::Total,
            replay_gain: GainMode::Off,
            show_editions: false,
            width: 96,
        }
    }

    fn draw(&self, theme: &Theme, cache: Option<&mut ArtworkCache>) -> String {
        let icons = Icons::default();
        let height = self.layout.rows();
        render(
            |painter| {
                let now = self.track.as_ref().map(|track| NowPlaying {
                    track,
                    art: &RED_ALBUM,
                    position: Some((3, 12)),
                });
                let mut panel = PlayerPanel::new(now, &self.status, theme, &icons)
                    .layout(self.layout)
                    .repeat(self.repeat)
                    .time_right(self.time_right)
                    .replay_gain(self.replay_gain)
                    .show_editions(self.show_editions);
                if let Some(painter) = painter {
                    panel = panel.artwork(painter);
                }
                snapshot::render(panel, self.width, height)
            },
            cache,
        )
    }
}

fn blocks() -> ArtworkCache {
    blocks_cache(Arc::new(FakeArt::default()))
}

fn ascii() -> ArtworkCache {
    let mut cache = ArtworkCache::synchronous(Arc::new(FakeArt::default()));
    cache.configure(Some(Artwork::Ascii), &caps());
    cache
}

#[test]
fn the_compact_player_matches_the_mockup() {
    // DESIGN.md §3.4 is 90 columns, plus the right margin.
    let mut case = Case::new("compact");
    case.width = 91;
    let text = case.draw(&Theme::default(), Some(&mut blocks()));
    let lines = text_after_art(&text, 4, 11);
    assert_eq!(
        lines[..3],
        [
            "Comfortably Numb                                      ▶  3/12   ⇄ all   vol 70%",
            "Pink Floyd · The Wall",
            "Disc 2 · Track 6 · 1979 · Progressive Rock · FLAC/16·44.1k",
        ]
    );
    assert_bar(&lines[3], "2:41", "6:23");
}

#[test]
fn the_expanded_player_matches_the_mockup() {
    let mut case = Case::new("expanded");
    case.layout = PlayerLayout::Expanded;
    case.width = 91;
    let text = case.draw(&Theme::default(), Some(&mut blocks()));
    let lines = text_after_art(&text, 8, 20);
    assert_eq!(
        lines[..7],
        [
            "Comfortably Numb                                             ▶ Playing",
            "Pink Floyd                                                     3 of 12",
            "The Wall                                                  ⇄ Repeat all",
            "Track   6 of 13 (Disc 2)                                       vol 70%",
            "Year    1979",
            "Genre   Progressive Rock",
            "Format  FLAC · 16-bit · 44.1 kHz · Stereo · 1,011 kbps",
        ]
    );
    assert_bar(&lines[7], "2:41", "6:23");
}

#[test]
fn the_disc_shows_when_the_album_has_more_than_one() {
    let details = |disc_no: Option<u32>, disc_total: Option<u32>, multi_disc: bool| {
        let track = Track {
            disc_no,
            disc_total,
            multi_disc,
            ..numb()
        };
        (compact_details(&track), track_line(&track))
    };
    let shown = |disc: &str| {
        (
            format!("Disc {disc} · Track 6 · 1979 · Progressive Rock · FLAC/16·44.1k"),
            Some(format!("6 of 13 (Disc {disc})")),
        )
    };
    let hidden = (
        "Track 6 · 1979 · Progressive Rock · FLAC/16·44.1k".to_owned(),
        Some("6 of 13".to_owned()),
    );
    assert_eq!(
        details(Some(1), None, true),
        shown("1"),
        "the library knows"
    );
    assert_eq!(details(None, None, true), shown("1"), "no number: disc 1");
    assert_eq!(details(Some(2), None, false), shown("2"), "past disc 1");
    assert_eq!(details(Some(1), None, false), hidden, "a single disc");
    assert_eq!(details(Some(1), Some(1), false), hidden);
    assert_eq!(
        details(Some(1), Some(2), false).1.as_deref(),
        Some("6 of 13 (Disc 1)"),
        "its tags say so"
    );
    assert_eq!(details(None, None, false), hidden);
}

#[test]
fn missing_fields_go_with_their_separators() {
    let mut track = numb();
    track.genres = Vec::new();
    track.disc_no = None;
    track.disc_total = None;
    track.year = None;
    track.artist = None;
    let mut case = Case::new("missing");
    case.track = Some(track);
    case.width = 70;
    let text = text_after_art(&case.draw(&Theme::default(), None), 4, 1);
    assert_eq!(text[1], "The Wall", "no artist, no separator");
    assert_eq!(text[2], "Track 6 · FLAC/16·44.1k");

    // An untagged file: its name and its folder.
    let untagged = Track::untagged(
        Locator::File("/music/Rush/Moving Pictures/03 YYZ.mp3".into()),
        AudioProperties::new(Codec::Mp3),
    );
    case.track = Some(untagged);
    case.status.duration = None;
    let text = text_after_art(&case.draw(&Theme::default(), None), 4, 1);
    assert!(text[0].starts_with("03 YYZ "), "{text:?}");
    assert_eq!(text[1], "Moving Pictures");
    assert_eq!(text[2], "MP3");
    assert_eq!(text[3], "2:41", "no length: no bar");
}

#[test]
fn several_genres_and_artists_are_shown_with_slashes_and_a_count() {
    let mut track = numb();
    track.artist = Some("Earth, Wind & Fire; The Emotions".into());
    track.genres = [
        "Rock",
        "Blues-Rock",
        "Hard Rock",
        "Classic Rock",
        "Heavy Metal",
    ]
    .map(Into::into)
    .to_vec();
    let mut case = Case::new("several");
    case.track = Some(track.clone());
    case.width = 91;
    let compact = text_after_art(&case.draw(&Theme::default(), None), 3, 1);
    assert_eq!(compact[1], "Earth, Wind & Fire / The Emotions · The Wall");
    assert_eq!(
        compact[2], "Disc 2 · Track 6 · 1979 · Rock / Blues-Rock +3 · FLAC/16·44.1k",
        "two genres where they share a line"
    );

    case.layout = PlayerLayout::Expanded;
    let expanded = text_after_art(&case.draw(&Theme::default(), None), 6, 1);
    assert!(
        expanded[1].starts_with("Earth, Wind & Fire / The Emotions "),
        "{expanded:?}"
    );
    assert_eq!(expanded[5], "Genre   Rock / Blues-Rock / Hard Rock +2");

    // The count is dim, as the labels are; the genres aren't.
    let theme = Theme::default();
    let icons = Icons::default();
    let status = playing(PlayState::Playing);
    let now = NowPlaying {
        track: &track,
        art: &RED_ALBUM,
        position: Some((3, 12)),
    };
    let area = Rect::new(0, 0, 91, 8);
    let mut buf = Buffer::empty(area);
    PlayerPanel::new(Some(now), &status, &theme, &icons)
        .layout(PlayerLayout::Expanded)
        .render(area, &mut buf);
    let column = |symbol: &str| {
        (0..area.width)
            .find(|&x| buf[(x, 5)].symbol() == symbol)
            .unwrap()
    };
    let style = |x: u16| buf[(x, 5)].style();
    assert_eq!(style(column("+")), style(column("G")), "like the label");
    assert_ne!(style(column("+")), style(column("R")));

    // Cut short, the genres give way and the count stays.
    case.width = 32;
    let narrow = text_after_art(&case.draw(&Theme::default(), None), 6, 1);
    assert!(narrow[5].ends_with("… +2"), "{narrow:?}");
}

#[test]
fn players() {
    let mut out = String::new();
    let theme = Theme::default();
    let mut cases = Vec::new();
    cases.push((Case::new("compact, blocks art"), Some(blocks())));
    let mut expanded = Case::new("expanded, blocks art");
    expanded.layout = PlayerLayout::Expanded;
    cases.push((expanded, Some(blocks())));
    let mut paused = Case::new("paused, ASCII art, repeat off, muted, time left");
    paused.status = playing(PlayState::Paused);
    paused.status.muted = true;
    paused.repeat = RepeatMode::Off;
    paused.time_right = TimeRight::Remaining;
    cases.push((paused, Some(ascii())));
    let mut no_art = Case::new("no art, repeat one");
    no_art.repeat = RepeatMode::One;
    no_art.width = 80;
    cases.push((no_art, None));
    let mut idle = Case::new("nothing playing");
    idle.track = None;
    idle.status = PlayerStatus::default();
    cases.push((idle, Some(blocks())));
    let mut long = Case::new("long names");
    let mut track = numb();
    track.title = Some("Shine On You Crazy Diamond (Parts I–V) [2011 Remastered Version]".into());
    track.artist = Some("Pink Floyd with the London Symphony Orchestra and Choir".into());
    long.track = Some(track);
    long.width = 60;
    cases.push((long, Some(blocks())));
    let mut narrow = Case::new("narrow: no art column");
    narrow.width = 36;
    cases.push((narrow, Some(blocks())));
    let mut stopped = Case::new("stopped, expanded, few tags");
    stopped.status = playing(PlayState::Stopped);
    stopped.layout = PlayerLayout::Expanded;
    let mut few = Track::untagged(
        Locator::File("/x/a.ogg".into()),
        AudioProperties::new(Codec::Vorbis),
    );
    few.title = Some("Song".into());
    stopped.track = Some(few);
    stopped.width = 60;
    cases.push((stopped, None));
    for (case, mut cache) in cases {
        let _ = writeln!(out, "{}", case.label);
        out.push_str(&case.draw(&theme, cache.as_mut()));
    }
    let mut mono = Case::new("mono, paused, expanded");
    mono.status = playing(PlayState::Paused);
    mono.layout = PlayerLayout::Expanded;
    let _ = writeln!(out, "{}", mono.label);
    out.push_str(&mono.draw(&Theme::builtin("mono").unwrap(), Some(&mut ascii())));
    insta::assert_snapshot!(out);
}

#[test]
fn the_expanded_format_line_ends_with_the_replaygain_applied() {
    use sap_core::model::ReplayGain;
    let format = |mode, gains: ReplayGain, layout| {
        let mut case = Case::new("replaygain");
        case.track = Some(Track {
            replay_gain: gains,
            ..numb()
        });
        case.layout = layout;
        case.replay_gain = mode;
        case.width = 91;
        case.draw(&Theme::default(), None)
    };
    let tagged = ReplayGain {
        track: Some(-6.5),
        album: Some(0.02),
        track_peak: Some(0.9),
        album_peak: Some(0.9),
    };
    let expanded = format(GainMode::Track, tagged, PlayerLayout::Expanded);
    assert!(
        expanded
            .contains("Format  FLAC · 16-bit · 44.1 kHz · Stereo · 1,011 kbps · \u{2212}6.5 dB"),
        "{expanded}"
    );
    for (mode, gains, layout, why) in [
        (GainMode::Off, tagged, PlayerLayout::Expanded, "off"),
        (GainMode::Album, tagged, PlayerLayout::Expanded, "0.0 dB"),
        (
            GainMode::Track,
            ReplayGain::default(),
            PlayerLayout::Expanded,
            "untagged",
        ),
        (GainMode::Track, tagged, PlayerLayout::Compact, "compact"),
    ] {
        let text = format(mode, gains, layout);
        assert!(!text.contains(" dB"), "{why}: {text}");
    }
}

#[test]
fn the_album_shows_its_edition_when_set_or_its_title_is_shared() {
    let mut track = numb();
    track.edition = Some("2011 Remaster".into());
    for layout in [PlayerLayout::Compact, PlayerLayout::Expanded] {
        let mut case = Case::new("edition");
        case.layout = layout;
        case.track = Some(track.clone());
        let album_line = |case: &Case| {
            text_after_art(&case.draw(&Theme::default(), None), layout.rows(), 1)
                .into_iter()
                .find(|line| line.contains("The Wall"))
                .unwrap()
        };
        assert!(!album_line(&case).contains("Remaster"), "{layout:?}");
        case.show_editions = true;
        assert!(
            album_line(&case).contains("The Wall (2011 Remaster)"),
            "{layout:?}: {}",
            album_line(&case)
        );
        case.show_editions = false;
        let mut shared = track.clone();
        shared.title_shared = true;
        case.track = Some(shared);
        assert!(
            album_line(&case).contains("The Wall (2011 Remaster)"),
            "{layout:?}: another album has its title"
        );
    }
}
