// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

#![expect(clippy::cast_precision_loss, reason = "test signals are short")]

use super::*;

const STEREO: DeviceFormat = DeviceFormat {
    sample_rate: 48_000,
    channels: 2,
};

/// What an empty render gives.
const NOTHING: Vec<f32> = Vec::new();

/// 20 ms at 48 kHz: a gain ramp.
const RAMP: usize = 960;

/// Renders `frames` frames, returning what was written.
fn render(renderer: &mut Renderer, frames: usize) -> Vec<f32> {
    let mut out = vec![9.0; frames * 2];
    let written = renderer.render(&mut out);
    out.truncate(written * 2);
    out
}

/// `frames` stereo frames counting up from `start`, with both channels alike.
fn counting(start: usize, frames: usize) -> Vec<f32> {
    (start..start + frames)
        .flat_map(|frame| [frame as f32, frame as f32])
        .collect()
}

#[test]
fn frames_come_out_in_order_and_are_counted() {
    let (mut feeder, mut renderer) = ring(STEREO, 100);
    assert_eq!(feeder.free_frames(), 100);
    assert_eq!(feeder.push(&counting(0, 30)), 60);
    assert_eq!(feeder.buffered_frames(), 30);
    assert_eq!(render(&mut renderer, 20), counting(0, 20));
    assert_eq!(
        render(&mut renderer, 20),
        counting(20, 10),
        "only what there is"
    );
    assert_eq!(render(&mut renderer, 20), NOTHING);
    assert_eq!(feeder.frames_played(), 30);
    assert_eq!(feeder.buffered_frames(), 0);
}

#[test]
fn only_whole_frames_go_in_and_come_out() {
    let (mut feeder, mut renderer) = ring(STEREO, 10);
    assert_eq!(feeder.push(&[0.1, 0.2, 0.3]), 2, "half a frame stays out");
    assert_eq!(feeder.push(&counting(0, 20)), 18, "as much as fits");
    assert_eq!(feeder.free_frames(), 0);
    let mut odd = [0.0; 5];
    assert_eq!(renderer.render(&mut odd), 2);
}

#[test]
fn the_first_gain_is_taken_as_it_is() {
    let (mut feeder, mut renderer) = ring(STEREO, 100);
    feeder.set_gain(0.5);
    feeder.push(&vec![1.0; 100 * 2]);
    assert!(
        render(&mut renderer, 100)
            .iter()
            .all(|sample| (*sample - 0.5).abs() < 1e-6)
    );
}

#[test]
fn the_gain_ramps() {
    let (mut feeder, mut renderer) = ring(STEREO, 4000);
    feeder.push(&vec![1.0; 4000 * 2]);
    render(&mut renderer, 1);
    feeder.set_gain(0.5);
    let out = render(&mut renderer, 1999);
    assert!(out[0] > 0.99 && out[0] < 1.0, "from where it was");
    assert_eq!(out[(RAMP - 1) * 2], 0.5);
    assert!(
        out[RAMP * 2..]
            .iter()
            .all(|sample| (*sample - 0.5).abs() < 1e-6)
    );
}

#[test]
fn a_pause_fades_out_and_stops_taking_frames() {
    let (mut feeder, mut renderer) = ring(STEREO, 4000);
    feeder.push(&vec![1.0; 4000 * 2]);
    render(&mut renderer, 100);
    feeder.set_paused(true);
    assert!(!feeder.is_silent());
    let fade = render(&mut renderer, 2000);
    assert_eq!(fade.len(), RAMP * 2, "the fade, then nothing");
    assert_eq!(*fade.last().unwrap(), 0.0);
    assert!(fade.windows(2).all(|pair| pair[1] <= pair[0]));
    assert_eq!(render(&mut renderer, 100), NOTHING);
    assert!(feeder.is_silent());
    assert_eq!(feeder.frames_played(), 100 + RAMP as u64);
    // Resuming fades back in from silence and carries on.
    feeder.set_paused(false);
    assert!(!feeder.is_silent());
    let back = render(&mut renderer, 2000);
    assert!(back[0] < 0.01, "{}", back[0]);
    assert_eq!(back[(RAMP - 1) * 2], 1.0);
    assert_eq!(feeder.frames_played(), 100 + RAMP as u64 + 2000);
}

#[test]
fn pushed_and_taken_frames_index_the_ring() {
    let (mut feeder, mut renderer) = ring(STEREO, 100);
    assert_eq!((feeder.frames_pushed(), feeder.frames_taken()), (0, 0));
    feeder.push(&counting(0, 30));
    render(&mut renderer, 12);
    assert_eq!((feeder.frames_pushed(), feeder.frames_taken()), (30, 12));
    // Paused, nothing more is taken once the fade is done.
    feeder.pause_now();
    render(&mut renderer, 10);
    assert_eq!(feeder.frames_taken(), 12);
}

#[test]
fn clearing_drops_only_what_was_pushed_before() {
    let (mut feeder, mut renderer) = ring(STEREO, 100);
    feeder.push(&counting(0, 40));
    render(&mut renderer, 10);
    feeder.clear();
    feeder.push(&counting(1000, 5));
    assert_eq!(render(&mut renderer, 100), counting(1000, 5));
    assert_eq!(feeder.frames_played(), 15, "dropped frames weren't played");
    assert_eq!(feeder.frames_pushed(), 45);
    assert_eq!(feeder.frames_taken(), 45, "but were taken");
    // Clearing an empty ring changes nothing.
    feeder.clear();
    feeder.push(&counting(7, 1));
    assert_eq!(render(&mut renderer, 10), counting(7, 1));
}

#[test]
fn pausing_at_once_plays_nothing_and_resuming_fades_in() {
    let (mut feeder, mut renderer) = ring(STEREO, 4000);
    feeder.push(&vec![1.0; 4000 * 2]);
    feeder.pause_now();
    assert_eq!(render(&mut renderer, 100), NOTHING);
    assert!(feeder.is_silent());
    assert_eq!(feeder.frames_played(), 0);
    feeder.set_paused(false);
    let out = render(&mut renderer, 2000);
    assert!(out[0] < 0.01, "{}", out[0]);
    assert_eq!(out[(RAMP - 1) * 2], 1.0);
}

#[test]
fn pausing_at_zero_gain_is_silent_at_once() {
    let (mut feeder, mut renderer) = ring(STEREO, 4000);
    feeder.push(&vec![1.0; 4000 * 2]);
    feeder.set_gain(0.0);
    render(&mut renderer, 2000);
    feeder.set_paused(true);
    assert_eq!(render(&mut renderer, 100), NOTHING);
    assert!(feeder.is_silent());
}

#[test]
fn fading_in_starts_from_silence() {
    let (mut feeder, mut renderer) = ring(STEREO, 4000);
    feeder.push(&vec![1.0; 4000 * 2]);
    render(&mut renderer, 100);
    feeder.fade_in();
    let out = render(&mut renderer, 2000);
    assert!(out[0] < 0.01, "{}", out[0]);
    assert!(out.windows(2).all(|pair| pair[1] >= pair[0]));
    assert_eq!(out[(RAMP - 1) * 2], 1.0);
}
