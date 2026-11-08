// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

#![expect(clippy::cast_precision_loss, reason = "test signals are short")]

use super::*;

/// The gain applied to each frame of `frames` frames of full-scale stereo, in blocks of `block`.
fn run(gain: &mut Gain, frames: usize, block: usize) -> Vec<f32> {
    let mut samples = vec![1.0; frames * 2];
    for chunk in samples.chunks_mut(block * 2) {
        gain.apply(chunk, 2);
    }
    samples
        .as_chunks::<2>()
        .0
        .iter()
        .map(|frame| {
            assert_eq!(frame[0], frame[1], "both channels alike");
            frame[0]
        })
        .collect()
}

#[test]
fn the_volume_curve_is_cubic() {
    assert_eq!(volume_gain(0), 0.0);
    assert_eq!(volume_gain(100), 1.0);
    assert!((volume_gain(50) - 0.125).abs() < 1e-6);
    assert_eq!(volume_gain(255), 1.0, "past 100 % is 100 %");
    for percent in 0..100 {
        assert!(volume_gain(percent) < volume_gain(percent + 1));
    }
}

#[test]
fn a_change_ramps_over_20_ms_without_jumps() {
    let mut gain = Gain::new(1.0, 48_000);
    gain.set(0.0);
    assert_eq!(gain.target(), 0.0);
    assert_eq!(gain.current(), 1.0, "nothing changes until frames pass");
    let applied = run(&mut gain, 2000, 2000);
    let ramp = 960;
    assert!(applied[0] < 1.0);
    assert_eq!(applied[ramp - 1], 0.0, "there after 20 ms");
    assert!(applied[ramp - 2] > 0.0, "and not before");
    assert!(applied[ramp..].iter().all(|gain| *gain == 0.0));
    let biggest = applied
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f32::max);
    assert!(biggest <= 1.0 / ramp as f32 + 1e-6, "steps of {biggest}");
}

#[test]
fn block_sizes_dont_change_the_ramp() {
    let mut whole = Gain::new(0.2, 44_100);
    whole.set(0.9);
    let expected = run(&mut whole, 1500, 1500);
    for block in [1, 64, 881] {
        let mut gain = Gain::new(0.2, 44_100);
        gain.set(0.9);
        assert_eq!(run(&mut gain, 1500, block), expected, "blocks of {block}");
    }
}

#[test]
fn a_new_target_mid_ramp_turns_from_where_the_gain_is() {
    let mut gain = Gain::new(1.0, 48_000);
    gain.set(0.0);
    let down = run(&mut gain, 480, 480);
    let halfway = gain.current();
    assert!((halfway - 0.5).abs() < 0.01, "{halfway}");
    gain.set(1.0);
    let up = run(&mut gain, 2000, 2000);
    assert!(
        (up[0] - halfway).abs() < 2.0 / 960.0,
        "no jump: {} after {halfway}",
        up[0]
    );
    assert_eq!(up[959], 1.0);
    assert!(down[479] >= halfway);
}

#[test]
fn set_now_jumps_and_unity_leaves_samples_alone() {
    let mut gain = Gain::new(1.0, 48_000);
    let mut samples = [0.3, -0.7];
    gain.apply(&mut samples, 2);
    assert_eq!(samples, [0.3, -0.7]);
    gain.set_now(0.5);
    gain.apply(&mut samples, 2);
    assert_eq!(samples, [0.15, -0.35]);
    gain.set(0.5);
    assert_eq!(
        run(&mut gain, 10, 10),
        [0.5; 10],
        "setting the same gain doesn't ramp"
    );
}
