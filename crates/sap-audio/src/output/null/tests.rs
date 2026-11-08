// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::thread;

use super::*;
use crate::output::ring;

#[test]
fn it_takes_frames_in_real_time() {
    let format = DeviceFormat {
        sample_rate: 48_000,
        channels: 2,
    };
    let device = NullOutput::new(format).open(None, None).unwrap();
    assert_eq!(device.format(), format);
    let (mut feeder, renderer) = ring(format, 48_000);
    feeder.push(&vec![0.5; 48_000 * 2]);
    let stream = device.start(renderer).unwrap();
    thread::sleep(Duration::from_millis(250));
    let played = feeder.frames_played();
    // About 12,000 frames; a loaded machine may run a little behind.
    assert!(
        (4_800..=16_000).contains(&played),
        "{played} frames in 250 ms"
    );
    assert_eq!(stream.failure(), None);
    drop(stream);
    let stopped = feeder.frames_played();
    thread::sleep(Duration::from_millis(50));
    assert_eq!(
        feeder.frames_played(),
        stopped,
        "dropping the stream stops it"
    );
}

#[test]
fn it_plays_the_rate_asked_for() {
    let format = DeviceFormat {
        sample_rate: 48_000,
        channels: 2,
    };
    let output = NullOutput::new(format);
    let device = output.open(None, Some(44_100)).unwrap();
    assert_eq!(device.format().sample_rate, 44_100);
    assert_eq!(device.default_rate(), 48_000);
    assert_eq!(output.open(None, Some(1)).unwrap().format(), format);
}
