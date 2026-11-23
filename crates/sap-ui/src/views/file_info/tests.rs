// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use sap_core::model::{
    AacProfile, AudioProperties, Channels, Codec, Container, InfoField, OtherItem, OtherValue,
    PictureInfo, PictureKind, TagFormat, Track,
};

use super::*;
use crate::graphics::testing::{FakeArt, blocks_cache};
use crate::graphics::{ArtPainter, ArtworkCache};
use crate::snapshot;
use crate::testing::World;

const PATH: &str = "/home/me/Music/Oingo Boingo/Boi-Ngo/01 Home Again.m4a";

/// A tagged file with a cover, modified three days before `world`'s time.
fn info(world: &World) -> FileInfo {
    let mut track = Track::untagged(
        Locator::File(PATH.into()),
        AudioProperties {
            bitrate_kbps: Some(266),
            sample_rate: Some(48_000),
            channels: Some(Channels::Stereo),
            ..AudioProperties::new(Codec::Aac(AacProfile::Lc))
        },
    );
    track.duration = Some(Duration::from_secs(313));
    track.title = Some("Home Again".to_owned());
    track.artist = Some("Oingo Boingo".to_owned());
    track.artists = vec!["Oingo Boingo".to_owned()];
    track.album = Some("Boi-Ngo".to_owned());
    track.album_artist = Some("Oingo Boingo".to_owned());
    track.track_no = Some(1);
    track.track_total = Some(9);
    track.disc_no = Some(1);
    track.disc_total = Some(1);
    track.genres = vec!["Rock".to_owned(), "New Wave".to_owned()];
    track.musicbrainz.recording = Some("4cd16971-c686-454a-bbe2-2e893f790618".to_owned());
    track.musicbrainz.release = Some("ac3751a1-02ea-4c57-8220-e4cdf5c7ff89".to_owned());
    FileInfo {
        track,
        container: Container::Mpeg4,
        brand: Some("M4A ".to_owned()),
        size: 10_412_359,
        modified: Some(world.wall - Duration::from_hours(72)),
        tag_formats: vec![TagFormat::Mp4],
        fields: vec![
            (InfoField::Encoder, vec!["Lavf63.1.102".to_owned()]),
            (InfoField::Date, vec!["1987".to_owned()]),
            (InfoField::OriginalDate, vec!["1987-03-02".to_owned()]),
            (
                InfoField::Comment,
                vec![
                    "Remastered from the original analog tapes for the 2024 reissue, with \
                     the single edit restored"
                        .to_owned(),
                ],
            ),
        ],
        pictures: vec![PictureInfo {
            kind: PictureKind::FrontCover,
            format: Some("JPEG".to_owned()),
            dimensions: Some((600, 600)),
            bytes: 160_768,
        }],
        other: vec![
            OtherItem {
                key: "ORIGINAL YEAR".to_owned(),
                value: OtherValue::Text(vec!["1987-03-02".to_owned()]),
            },
            OtherItem {
                key: "com.apple.iTunes:iTunNORM".to_owned(),
                value: OtherValue::Text(vec!["00000A2B 00000B17".to_owned()]),
            },
        ],
    }
}

fn dialog() -> FileInfoDialog {
    FileInfoDialog::new(Locator::File(PATH.into()), "/home/me".into())
}

fn draw_with(view: &mut FileInfoDialog, ctx: &ViewCtx<'_>, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| view.render(frame, frame.area(), ctx))
        .unwrap();
    snapshot::describe(terminal.backend().buffer())
}

fn draw(view: &mut FileInfoDialog, world: &World, width: u16, height: u16) -> String {
    draw_with(view, &world.ctx(), width, height)
}

/// Draws with text art, twice, so the cover is ready the second time.
fn draw_with_art(view: &mut FileInfoDialog, world: &World, width: u16, height: u16) -> String {
    let mut cache = blocks_cache(Arc::new(FakeArt::default()));
    let frame = |view: &mut FileInfoDialog, cache: &ArtworkCache| {
        let painter = ArtPainter::new(cache);
        let ctx = ViewCtx {
            art: Some(&painter),
            ..world.ctx()
        };
        let drawn = draw_with(view, &ctx, width, height);
        (drawn, painter.into_used())
    };
    let (_, used) = frame(view, &cache);
    cache.update(used);
    while cache.poll() {}
    frame(view, &cache).0
}

#[test]
fn snapshot_file_info() {
    let world = World::new();
    let mut out = String::new();
    let mut view = dialog();
    let _ = writeln!(out, "with the cover");
    view.show(Ok(Box::new(info(&world))), false);
    out.push_str(&draw_with_art(&mut view, &world, 100, 30));
    let _ = writeln!(out, "scrolled to the end");
    view.handle(Action::Bottom, &world.ctx());
    out.push_str(&draw_with_art(&mut view, &world, 100, 30));
    let _ = writeln!(out, "no artwork");
    let mut view = dialog();
    view.show(Ok(Box::new(info(&world))), false);
    out.push_str(&draw(&mut view, &world, 100, 30));
    let _ = writeln!(
        out,
        "no picture in the file, and changed since the last scan"
    );
    let mut bare = info(&world);
    bare.pictures.clear();
    let mut view = dialog();
    view.show(Ok(Box::new(bare)), true);
    out.push_str(&draw_with_art(&mut view, &world, 100, 30));
    insta::assert_snapshot!(out);
}

#[test]
fn snapshot_file_info_narrow_reading_and_failed() {
    let world = World::new();
    let mut out = String::new();
    let _ = writeln!(out, "59 columns: no cover");
    let mut view = dialog();
    view.show(Ok(Box::new(info(&world))), false);
    out.push_str(&draw_with_art(&mut view, &world, 59, 20));
    let _ = writeln!(out, "reading");
    out.push_str(&draw(&mut dialog(), &world, 100, 12));
    let _ = writeln!(out, "failed");
    let mut view = dialog();
    view.show(
        Err(format!(
            "couldn't read {PATH}: No such file or directory (os error 2)"
        )),
        false,
    );
    out.push_str(&draw(&mut view, &world, 100, 12));
    insta::assert_snapshot!(out);
}

#[test]
fn scrolling_stays_inside_the_rows() {
    let world = World::new();
    let mut view = dialog();
    view.show(Ok(Box::new(info(&world))), false);
    draw(&mut view, &world, 100, 16);
    let ctx = world.ctx();
    assert_eq!(view.handle(Action::Up, &ctx), Handled::Consumed);
    assert_eq!(view.scroll, 0);
    view.handle(Action::Bottom, &ctx);
    let end = view.scroll;
    assert!(end > 0);
    assert_eq!(end, view.lines - view.page, "the last line at the bottom");
    view.handle(Action::Down, &ctx);
    assert_eq!(view.scroll, end);
    view.handle(Action::PageUp, &ctx);
    assert_eq!(view.scroll, end.saturating_sub(view.page));
    view.handle(Action::Top, &ctx);
    assert_eq!(view.scroll, 0);
}

#[test]
fn esc_or_i_closes_it_and_global_keys_pass_through() {
    let world = World::new();
    let ctx = world.ctx();
    for close in [Action::Back, Action::FileInfo] {
        let mut view = dialog();
        assert!(!view.is_closed());
        assert_eq!(view.handle(close, &ctx), Handled::Consumed);
        assert!(view.is_closed(), "{close:?}");
    }
    let mut view = dialog();
    assert_eq!(view.handle(Action::PlayPause, &ctx), Handled::Ignored);
    assert!(!view.is_closed());
    assert_eq!(view.context(), KeyContext::FileInfo);
}

#[test]
fn only_its_own_files_result_fills_it() {
    let world = World::new();
    let mut view = dialog();
    let other = Locator::File("/home/me/Music/other.flac".into());
    view.answer(ViewCommand::FileInfo {
        locator: other,
        read: Err("gone".to_owned()),
        stale: false,
    });
    assert!(matches!(view.state, State::Reading), "another file's");
    view.answer(ViewCommand::FileInfo {
        locator: Locator::File(PATH.into()),
        read: Ok(Box::new(info(&world))),
        stale: true,
    });
    assert!(matches!(view.state, State::Ready { stale: true, .. }));
}

#[test]
fn showing_the_result_starts_at_the_top() {
    let world = World::new();
    let mut view = dialog();
    view.show(Ok(Box::new(info(&world))), false);
    draw(&mut view, &world, 100, 16);
    view.handle(Action::Bottom, &world.ctx());
    view.show(Ok(Box::new(info(&world))), true);
    assert_eq!(view.scroll, 0);
    assert_eq!(view.locator(), &Locator::File(PATH.into()));
}
