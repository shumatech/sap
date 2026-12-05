// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use super::*;

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

fn frame(event: &'static str, wait_ms: u64, render_ms: u64, bytes: u64) -> Frame {
    Frame {
        event: Some(event),
        update: Duration::from_micros(100),
        render: ms(render_ms),
        flush: Duration::from_micros(200),
        wait: Some(ms(wait_ms)),
        bytes,
    }
}

#[test]
fn small_values_have_buckets_of_their_own() {
    for value in 0..8 {
        assert_eq!(Histogram::upper(Histogram::bucket(value)), value);
    }
}

#[test]
fn a_bucket_holds_its_values_within_an_eighth() {
    for value in (8..5_000_000u64)
        .step_by(997)
        .chain([u64::from(u32::MAX), 1 << 40])
    {
        let upper = Histogram::upper(Histogram::bucket(value));
        assert!(upper >= value, "{value} in a bucket up to {upper}");
        assert!(
            upper - value <= value / 8,
            "{value} in a bucket up to {upper}"
        );
    }
}

#[test]
fn values_past_the_top_go_in_the_last_bucket() {
    assert_eq!(Histogram::bucket(u64::MAX), BUCKETS - 1);
    let mut histogram = Histogram::new();
    histogram.record(u64::MAX);
    assert_eq!(histogram.percentile(50), u64::MAX, "the maximum is exact");
}

#[test]
fn percentiles_are_nearest_rank_and_never_past_the_maximum() {
    let mut histogram = Histogram::new();
    assert_eq!(histogram.percentile(50), 0, "empty");
    for value in 1..=100 {
        histogram.record(value);
    }
    assert_eq!(histogram.count(), 100);
    assert_eq!(histogram.percentile(0), 1);
    let p50 = histogram.percentile(50);
    assert!((50..=56).contains(&p50), "{p50}");
    let p90 = histogram.percentile(90);
    assert!((90..=100).contains(&p90), "{p90}");
    assert_eq!(histogram.percentile(100), 100);
    let mut one = Histogram::new();
    one.record(1_000);
    assert_eq!(one.percentile(99), 1_000);
}

#[test]
fn the_slowest_frames_are_kept_slowest_first() {
    let mut recorder = Recorder::new();
    for wait in 1..=20 {
        recorder.record(frame("key", wait * 3 % 20 + 1, 1, 10), None);
    }
    let kept: Vec<u64> = recorder
        .slowest
        .iter()
        .flatten()
        .map(|frame| frame.wait.unwrap().as_millis().try_into().unwrap())
        .collect();
    assert_eq!(kept, [20, 19, 18, 17, 16, 15, 14, 13, 12, 11]);
    assert_eq!(recorder.frames(), 20);
}

#[test]
fn a_frame_without_an_event_is_weighed_by_its_own_time() {
    let mut recorder = Recorder::new();
    let redraw = Frame {
        event: None,
        wait: None,
        ..frame("key", 0, 30, 10)
    };
    recorder.record(frame("key", 5, 1, 10), None);
    recorder.record(redraw, None);
    assert_eq!(recorder.slowest[0], Some(redraw));
}

#[test]
fn the_summary() {
    let mut recorder = Recorder::new();
    recorder.record(frame("key", 3, 2, 1_500), Some(ms(85)));
    recorder.record(frame("tick", 1, 1, 40), Some(ms(1_085)));
    recorder.record(
        Frame {
            event: None,
            wait: None,
            ..frame("key", 0, 12, 9_000)
        },
        Some(ms(2_000)),
    );
    let summary = recorder.to_string();
    // 1,500 bytes is in the bucket up to 1,535: percentiles are within an eighth.
    assert_eq!(
        summary,
        "frame timings: 3 frames, the first 85.0ms after launch
(p50, p90 and p99 are up to an eighth above the true value; max is exact)
                    p50      p90      p99      max
update            100µs    100µs    100µs    100µs
render            2.0ms   12.0ms   12.0ms   12.0ms
flush             200µs    200µs    200µs    200µs
event→flush       1.0ms    3.0ms    3.0ms    3.0ms
bytes              1535     9000     9000     9000
slowest (event: event→flush; update/render/flush; bytes):
  redraw: -; 100µs/12.0ms/200µs; 9000
  key: 3.0ms; 100µs/2.0ms/200µs; 1500
  tick: 1.0ms; 100µs/1.0ms/200µs; 40",
        "{summary}"
    );
}

#[test]
fn with_timings_off_the_clock_holds_nothing() {
    assert!(!enabled(), "nothing turned them on");
    let mut clock = FrameClock::new();
    assert!(!clock.runs());
    assert_eq!(clock.now(), None);
    clock.updated("key", None, None);
    clock.drawing(0);
    clock.drawn(None, 100);
    assert!(!clock.runs());
}

#[test]
fn a_running_clock_records_each_frame() {
    let mut clock = FrameClock(Some(Box::new(Clock {
        recorder: Recorder::new(),
        update: Duration::ZERO,
        oldest: None,
        drawing: None,
    })));
    let sent = Instant::now();
    let start = clock.now();
    clock.updated("key", Some(sent), start);
    clock.updated("tick", None, clock.now());
    clock.drawing(1_000);
    clock.drawn(Some(Duration::from_micros(10)), 1_250);
    let recorder = &clock.0.as_ref().unwrap().recorder;
    assert_eq!(recorder.frames(), 1);
    let frame = recorder.slowest[0].unwrap();
    assert_eq!(frame.event, Some("key"), "the oldest event");
    assert_eq!(frame.bytes, 250);
    assert!(frame.wait.is_some());
}
