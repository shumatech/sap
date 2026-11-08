// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

#![expect(clippy::cast_precision_loss, reason = "test signals are short")]

use super::*;

fn map(mapper: &ChannelMapper, input: &[f32]) -> Vec<f32> {
    let mut output = Vec::new();
    mapper.map(input, &mut output);
    output
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn equal_counts_pass_through() {
    for channels in 1..=8 {
        let mapper = ChannelMapper::new(channels, channels);
        assert!(mapper.is_identity());
        let input: Vec<f32> = (0..usize::from(channels) * 3).map(|n| n as f32).collect();
        assert_eq!(map(&mapper, &input), input);
    }
}

#[test]
fn mono_plays_on_left_and_right() {
    assert_eq!(
        map(&ChannelMapper::new(1, 2), &[0.5, -0.25]),
        [0.5, 0.5, -0.25, -0.25]
    );
    assert_eq!(
        map(&ChannelMapper::new(1, 6), &[0.5]),
        [0.5, 0.5, 0.0, 0.0, 0.0, 0.0],
        "on the front pair of a surround device"
    );
}

#[test]
fn stereo_becomes_mono_as_the_average() {
    assert_eq!(
        map(&ChannelMapper::new(2, 1), &[0.5, 0.25, 1.0, -1.0]),
        [0.375, 0.0]
    );
}

#[test]
fn surround_folds_down_to_stereo() {
    let mapper = ChannelMapper::new(6, 2);
    // FL FR FC LFE BL BR: left = FL + C/√2 + BL/√2, scaled by 1 / (1 + √2).
    let scale = 1.0 / (1.0 + 2.0 * MINUS_3DB);
    let left = [1.0, 0.0, MINUS_3DB, 0.0, MINUS_3DB, 0.0];
    let right = [0.0, 1.0, MINUS_3DB, 0.0, 0.0, MINUS_3DB];
    for column in 0..6 {
        assert!(
            close(mapper.weight(0, column), left[column] * scale),
            "{column}"
        );
        assert!(
            close(mapper.weight(1, column), right[column] * scale),
            "{column}"
        );
    }
    // Quad has no centre: left = FL + BL/√2.
    let quad = ChannelMapper::new(4, 2);
    assert!(close(quad.weight(0, 0), 1.0 / (1.0 + MINUS_3DB)));
    assert!(close(quad.weight(0, 3), 0.0));
}

#[test]
fn nothing_clips() {
    for from in 1..=10 {
        for to in 1..=8 {
            let mapper = ChannelMapper::new(from, to);
            let output = map(&mapper, &vec![1.0; usize::from(from)]);
            assert_eq!(output.len(), usize::from(to));
            assert!(
                output.iter().all(|sample| *sample <= 1.0 + 1e-6),
                "{from} to {to}: {output:?}"
            );
            assert!(
                output[0] > 0.0,
                "{from} to {to}: sound on the first channel"
            );
        }
    }
}

#[test]
fn a_device_with_more_channels_gets_the_tracks_on_its_first() {
    assert_eq!(
        map(&ChannelMapper::new(2, 6), &[0.5, -0.5]),
        [0.5, -0.5, 0.0, 0.0, 0.0, 0.0]
    );
    let mapper = ChannelMapper::new(6, 8);
    let input = [0.1, 0.2, 0.3, 0.4, 0.5, 0.6];
    assert_eq!(map(&mapper, &input)[..6], input);
}

#[test]
fn layouts_past_7_1_keep_left_and_right() {
    let mapper = ChannelMapper::new(10, 2);
    let mut frame = vec![0.0; 10];
    frame[0] = 0.25;
    frame[1] = 0.5;
    frame[9] = 1.0;
    assert_eq!(map(&mapper, &frame), [0.25, 0.5]);
}

#[test]
fn partial_frames_are_ignored() {
    assert_eq!(map(&ChannelMapper::new(2, 1), &[0.5, 0.5, 1.0]), [0.5]);
}
