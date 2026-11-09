// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::time::Duration;

use sap_audio::engine::{NextTrack, PlayerCommand, PlayerEvent};
use sap_core::model::{AudioProperties, Codec, Locator, Track};
use sap_core::queue::{EntryId, RepeatMode};

use crate::config::Config;
use crate::harness::AppHarness;

fn track(name: &str) -> Track {
    let mut track = Track::untagged(
        Locator::File(format!("/music/{name}.flac").into()),
        AudioProperties::new(Codec::Flac),
    );
    track.duration = Some(Duration::from_secs(200));
    track
}

fn locator(name: &str) -> Locator {
    Locator::File(format!("/music/{name}.flac").into())
}

fn load(entry: EntryId, name: &str) -> PlayerCommand {
    PlayerCommand::Load {
        entry,
        locator: locator(name),
        gain: 1.0,
        start_at: Duration::ZERO,
        paused: false,
    }
}

fn next(entry: EntryId, name: &str) -> PlayerCommand {
    PlayerCommand::SetNext(Some(NextTrack {
        entry,
        locator: locator(name),
        gain: 1.0,
    }))
}

fn started(entry: EntryId) -> PlayerEvent {
    PlayerEvent::Started {
        entry,
        duration: Some(Duration::from_secs(200)),
    }
}

fn advanced(from: EntryId, to: EntryId) -> PlayerEvent {
    PlayerEvent::Advanced {
        from,
        to,
        duration: Some(Duration::from_secs(200)),
    }
}

/// A harness with tracks a, b and c queued.
fn abc(config: &Config) -> (AppHarness, [EntryId; 3]) {
    let mut harness = AppHarness::with_config(config);
    let ids = harness.queue(vec![track("a"), track("b"), track("c")]);
    (harness, [ids[0], ids[1], ids[2]])
}

fn current(harness: &AppHarness) -> Option<EntryId> {
    harness.app().state().queue.current()
}

fn at(harness: &mut AppHarness, seconds: u64) {
    harness
        .player()
        .set_status(|status| status.position = Duration::from_secs(seconds));
}

#[test]
fn the_queue_plays_through_gaplessly() {
    let (mut harness, [a, b, c]) = abc(&Config::default());
    harness.keys("space");
    assert_eq!(
        harness.take_commands(),
        [load(a, "a")],
        "play starts the queue"
    );
    assert_eq!(current(&harness), Some(a));
    harness.engine(started(a));
    assert_eq!(harness.take_commands(), [next(b, "b")], "b follows a");
    harness.engine(advanced(a, b));
    assert_eq!(current(&harness), Some(b));
    assert_eq!(harness.take_commands(), [next(c, "c")]);
    harness.engine(advanced(b, c));
    assert_eq!(
        harness.take_commands(),
        [],
        "nothing follows the last, and the engine has nothing queued after advancing"
    );
    harness.engine(PlayerEvent::Finished(c));
    assert_eq!(harness.take_commands(), [], "the end of the queue");
    assert_eq!(current(&harness), Some(c), "the last played stays current");
    harness.keys("space");
    assert_eq!(
        harness.take_commands(),
        [load(c, "c")],
        "play starts it again"
    );
}

#[test]
fn next_and_previous() {
    let (mut harness, [a, b, c]) = abc(&Config::default());
    harness.keys("space").engine(started(a));
    harness.take_commands();
    harness.keys(".");
    assert_eq!(harness.take_commands(), [load(b, "b")]);
    harness.engine(started(b));
    harness.take_commands();
    at(&mut harness, 1);
    harness.event(crate::app::AppEvent::Tick).keys(",");
    assert_eq!(
        harness.take_commands(),
        [load(a, "a")],
        "early on: the previous track"
    );
    harness.engine(started(a));
    harness.take_commands();
    at(&mut harness, 10);
    harness.event(crate::app::AppEvent::Tick).keys(",");
    assert_eq!(
        harness.take_commands(),
        [PlayerCommand::Seek(Duration::ZERO)],
        "after 3 s: the start of this one"
    );
    at(&mut harness, 1);
    harness.event(crate::app::AppEvent::Tick).keys(",");
    assert_eq!(
        harness.take_commands(),
        [PlayerCommand::Seek(Duration::ZERO)],
        "nothing before the first: restart it"
    );
    harness.keys(". .");
    harness.engine(started(c));
    harness.take_commands();
    harness.keys(".");
    assert_eq!(
        harness.take_commands(),
        [],
        "repeat off: nothing after the last"
    );
}

#[test]
fn next_keeps_a_paused_player_paused() {
    let (mut harness, [a, b, _]) = abc(&Config::default());
    harness.keys("space").engine(started(a)).keys("space");
    harness.take_commands();
    harness.keys(".");
    assert_eq!(
        harness.take_commands(),
        [PlayerCommand::Load {
            entry: b,
            locator: locator("b"),
            gain: 1.0,
            start_at: Duration::ZERO,
            paused: true,
        }]
    );
}

#[test]
fn repeat_all_wraps_and_repeat_one_replays() {
    let (mut harness, [a, b, c]) = abc(&Config::default());
    harness.keys("ctrl-r");
    assert_eq!(harness.app().state().ui.repeat, RepeatMode::All);
    harness
        .keys("space")
        .engine(started(a))
        .engine(advanced(a, b));
    harness.engine(advanced(b, c));
    harness.take_commands();
    // c is playing: a follows it, once repeat is all.
    harness.keys("ctrl-r");
    assert_eq!(harness.app().state().ui.repeat, RepeatMode::One);
    assert_eq!(
        harness.take_commands(),
        [PlayerCommand::SetNext(None)],
        "repeat one: c plays again, not a"
    );
    harness.engine(PlayerEvent::Finished(c));
    assert_eq!(harness.take_commands(), [load(c, "c")], "loaded again");
    harness.engine(started(c));
    assert_eq!(harness.take_commands(), []);
    harness.keys(".");
    assert_eq!(
        harness.take_commands(),
        [load(a, "a")],
        "next still moves on, wrapping"
    );
    harness.engine(started(a));
    harness.keys("ctrl-r");
    assert_eq!(harness.app().state().ui.repeat, RepeatMode::Off);
    assert_eq!(
        harness.take_commands(),
        [next(b, "b")],
        "repeat off: b follows"
    );
}

#[test]
fn a_one_entry_queue_on_repeat_all_loads_itself_again() {
    let mut harness = AppHarness::new();
    let only = harness.queue(vec![track("a")])[0];
    harness.keys("ctrl-r space").engine(started(only));
    assert_eq!(
        harness.take_commands(),
        [load(only, "a")],
        "no SetNext of itself"
    );
    harness.engine(PlayerEvent::Finished(only));
    assert_eq!(harness.take_commands(), [load(only, "a")]);
}

#[test]
fn missing_files_are_skipped() {
    let (mut harness, [a, b, c]) = abc(&Config::default());
    harness.app_mut().state_mut().queue.set_available(b, false);
    harness.keys("space").engine(started(a));
    assert_eq!(
        harness.take_commands(),
        [load(a, "a"), next(c, "c")],
        "b is marked missing"
    );

    // A track that won't load.
    let (mut harness, [a, b, _]) = abc(&Config::default());
    harness.keys("space");
    harness.take_commands();
    harness.engine(PlayerEvent::Error {
        entry: a,
        message: "no such file".into(),
    });
    assert_eq!(harness.take_commands(), [load(b, "b")], "skipped to b");
    let queue = &harness.app().state().queue;
    assert!(!queue.get(a).unwrap().available, "marked missing");

    // A track that won't open as the next one.
    let (mut harness, [a, b, c]) = abc(&Config::default());
    harness.keys("space").engine(started(a));
    harness.take_commands();
    harness.engine(PlayerEvent::Error {
        entry: b,
        message: "unsupported".into(),
    });
    assert_eq!(harness.take_commands(), [next(c, "c")], "c follows instead");
    assert!(!harness.app().state().queue.get(b).unwrap().available);

    // A track that stops partway ends as usual.
    harness.engine(PlayerEvent::Error {
        entry: a,
        message: "corrupt frame".into(),
    });
    assert_eq!(harness.take_commands(), []);
    assert!(harness.app().state().queue.get(a).unwrap().available);
}

#[test]
fn without_gapless_each_track_loads_when_the_last_finishes() {
    let mut config = Config::default();
    config.playback.gapless = false;
    let (mut harness, [a, b, _]) = abc(&config);
    harness.keys("space").engine(started(a));
    assert_eq!(harness.take_commands(), [load(a, "a")], "no SetNext");
    harness.engine(PlayerEvent::Finished(a));
    assert_eq!(harness.take_commands(), [load(b, "b")]);
}

#[test]
fn stopping_keeps_the_current_entry() {
    let (mut harness, [a, b, _]) = abc(&Config::default());
    harness
        .keys("space")
        .engine(started(a))
        .engine(advanced(a, b));
    harness.take_commands();
    harness.keys("ctrl-x").engine(PlayerEvent::Stopped);
    assert_eq!(harness.take_commands(), [PlayerCommand::Stop]);
    assert_eq!(current(&harness), Some(b));
    harness.keys("space");
    assert_eq!(
        harness.take_commands(),
        [load(b, "b")],
        "play resumes from it"
    );
}
