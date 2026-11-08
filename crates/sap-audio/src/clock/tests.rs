// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::sync::Arc;

use sap_core::model::{AudioProperties, Codec, Locator, Track};
use sap_core::queue::{PlayQueue, QueueOp};

use super::*;

/// Three queue entries.
fn entries() -> [EntryId; 3] {
    let mut queue = PlayQueue::new();
    let tracks = (0..3)
        .map(|_| {
            Arc::new(Track::untagged(
                Locator::File("unused".into()),
                AudioProperties::new(Codec::Flac),
            ))
        })
        .collect();
    queue.apply(QueueOp::Append(tracks)).try_into().unwrap()
}

/// No track changes.
const NONE: [(EntryId, EntryId); 0] = [];

/// `entry` heard at `millis`.
fn at(entry: EntryId, millis: u64) -> Heard {
    Heard {
        entry,
        position: Duration::from_millis(millis),
    }
}

#[test]
fn nothing_is_heard_until_started() {
    let mut clock = PlaybackClock::new();
    assert_eq!(clock.heard(0), None);
    assert_eq!(clock.advance(1000), NONE);
    let [a, ..] = entries();
    clock.restart(0, 1000, a, Duration::ZERO);
    clock.clear();
    assert_eq!(clock.heard(10), None);
}

#[test]
fn the_position_counts_from_where_the_track_started() {
    let [a, ..] = entries();
    let mut clock = PlaybackClock::new();
    clock.restart(0, 48_000, a, Duration::ZERO);
    assert_eq!(clock.heard(0), Some(at(a, 0)));
    assert_eq!(clock.heard(48_000), Some(at(a, 1000)));
    assert_eq!(
        clock.heard(1),
        Some(Heard {
            entry: a,
            position: Duration::from_nanos(20_833)
        })
    );

    // A seek: the ring carries on from frame 5,000 at 30 s.
    clock.restart(5000, 48_000, a, Duration::from_secs(30));
    assert_eq!(
        clock.heard(4000),
        Some(at(a, 30_000)),
        "dropped frames still going"
    );
    assert_eq!(clock.heard(5000 + 24_000), Some(at(a, 30_500)));
}

#[test]
fn a_marked_track_is_heard_from_its_first_frame() {
    let [a, b, c] = entries();
    let mut clock = PlaybackClock::new();
    clock.restart(100, 1000, a, Duration::from_secs(10));
    clock.mark(600, b);
    clock.mark(900, c);
    assert_eq!(clock.heard(599), Some(at(a, 10_499)));
    assert_eq!(clock.heard(600), Some(at(b, 0)));
    assert_eq!(clock.heard(899), Some(at(b, 299)));
    assert_eq!(clock.heard(950), Some(at(c, 50)));
}

#[test]
fn advancing_reports_each_change_heard_once() {
    let [a, b, c] = entries();
    let mut clock = PlaybackClock::new();
    clock.restart(0, 1000, a, Duration::ZERO);
    clock.mark(500, b);
    clock.mark(700, c);
    assert_eq!(clock.advance(499), NONE);
    assert_eq!(clock.advance(500), [(a, b)]);
    assert_eq!(clock.advance(600), NONE, "only once");
    assert_eq!(clock.heard(600), Some(at(b, 100)));
    // Both at once, when the device takes a big block.
    clock.mark(800, a);
    assert_eq!(clock.advance(850), [(b, c), (c, a)]);
    assert_eq!(clock.heard(850), Some(at(a, 50)));
}

#[test]
fn restarting_forgets_the_marks() {
    let [a, b, _] = entries();
    let mut clock = PlaybackClock::new();
    clock.restart(0, 1000, a, Duration::ZERO);
    clock.mark(500, b);
    clock.restart(300, 1000, a, Duration::from_secs(2));
    assert_eq!(clock.advance(1000), NONE);
    assert_eq!(clock.heard(1000), Some(at(a, 2700)));
}

#[test]
fn frames_and_time_convert_both_ways() {
    assert_eq!(frames_to_time(44_100, 44_100), Duration::from_secs(1));
    assert_eq!(time_to_frames(Duration::from_millis(1500), 44_100), 66_150);
    assert_eq!(
        frames_to_time(5, 0),
        Duration::from_secs(5),
        "no rate: no panic"
    );
    for frames in [0, 1, 441, 48_001, 10_000_000] {
        assert_eq!(
            time_to_frames(frames_to_time(frames, 44_100), 44_100),
            frames
        );
    }
}
