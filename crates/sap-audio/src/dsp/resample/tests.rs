// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

#![expect(clippy::cast_precision_loss, reason = "test signals are short")]

use std::f32::consts::TAU;

use super::*;

/// `frames` of a `frequency` Hz sine at half scale, on the first of `channels` channels.
fn tone(frequency: f32, rate: u32, frames: usize, channels: usize) -> Vec<f32> {
    let mut samples = vec![0.0; frames * channels];
    for (frame, chunk) in samples.chunks_exact_mut(channels).enumerate() {
        chunk[0] = 0.5 * (TAU * frequency * frame as f32 / rate as f32).sin();
    }
    samples
}

/// Resamples `input` in blocks of `block` frames, then flushes.
fn resample(resampler: &mut Resampler, input: &[f32], block: usize) -> Vec<f32> {
    let channels = usize::from(resampler.channels());
    let mut output = Vec::new();
    for chunk in input.chunks(block * channels) {
        resampler.process(chunk, &mut output).unwrap();
    }
    resampler.flush(&mut output).unwrap();
    output
}

#[test]
fn output_is_exactly_the_input_length_at_the_new_rate() {
    let rates = [
        (44_100, 48_000),
        (48_000, 44_100),
        (96_000, 48_000),
        (48_000, 96_000),
        (22_050, 48_000),
        (8_000, 44_100),
        (44_100, 44_100),
    ];
    for (from, to) in rates {
        let mut resampler = Resampler::new(from, to, 2).unwrap();
        for frames in [0, 1, 100, 1023, 1024, 1025, 44_100, 100_003] {
            let input = tone(440.0, from, frames, 2);
            let output = resample(&mut resampler, &input, 333);
            let expected =
                (frames as u64 * u64::from(to) * 2 + u64::from(from)) / (u64::from(from) * 2);
            assert_eq!(resampler.output_frames(frames as u64), expected);
            assert_eq!(
                output.len() as u64,
                expected * 2,
                "{frames} frames from {from} to {to} Hz"
            );
        }
    }
}

#[test]
fn a_tone_keeps_its_frequency_and_its_phase() {
    for (from, to) in [
        (44_100, 48_000),
        (48_000, 44_100),
        (96_000, 44_100),
        (22_050, 48_000),
    ] {
        let mut resampler = Resampler::new(from, to, 1).unwrap();
        let output = resample(&mut resampler, &tone(1000.0, from, from as usize, 1), 4096);
        // The startup delay is gone: the output lines up with the same tone at the new rate,
        // within a frame (rubato rounds its delay to whole frames; 96 → 44.1 kHz is off by
        // about half of one). A tone at amplitude A moves by at most 2πfA/rate per frame.
        let expected = tone(1000.0, to, to as usize, 1);
        let one_frame = TAU * 1000.0 * 0.5 / to as f32;
        let edge = 1000;
        let worst = output[edge..output.len() - edge]
            .iter()
            .zip(&expected[edge..])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(worst < one_frame, "{from} to {to} Hz: off by {worst}");
        let crossings = output
            .windows(2)
            .filter(|pair| (pair[0] < 0.0) != (pair[1] < 0.0))
            .count();
        assert!(crossings.abs_diff(2000) <= 2, "{crossings} zero crossings");
    }
}

#[test]
fn block_sizes_dont_change_the_output() {
    let input = tone(440.0, 44_100, 10_000, 2);
    let mut resampler = Resampler::new(44_100, 48_000, 2).unwrap();
    let whole = resample(&mut resampler, &input, 10_000);
    for block in [1, 7, 1024, 3000] {
        assert_eq!(
            resample(&mut resampler, &input, block),
            whole,
            "blocks of {block}"
        );
    }
}

#[test]
fn flushing_starts_a_new_stream() {
    let input = tone(440.0, 44_100, 5000, 1);
    let mut used = Resampler::new(44_100, 48_000, 1).unwrap();
    let first = resample(&mut used, &input, 512);
    assert_eq!(resample(&mut used, &input, 512), first);
    // So does resetting, which drops what was held back.
    let mut output = Vec::new();
    used.process(&input[..700], &mut output).unwrap();
    used.reset();
    assert_eq!(resample(&mut used, &input, 512), first);
}

#[test]
fn channels_stay_apart() {
    let input = tone(440.0, 44_100, 20_000, 2);
    let mut resampler = Resampler::new(44_100, 48_000, 2).unwrap();
    let output = resample(&mut resampler, &input, 1000);
    let left = output
        .iter()
        .step_by(2)
        .fold(0.0_f32, |m, s| m.max(s.abs()));
    let right = output
        .iter()
        .skip(1)
        .step_by(2)
        .fold(0.0_f32, |m, s| m.max(s.abs()));
    assert!(left > 0.4);
    assert!(right < 1e-6, "{right}");
}

#[test]
fn matching_rates_copy() {
    let input = tone(440.0, 48_000, 3000, 2);
    let mut resampler = Resampler::new(48_000, 48_000, 2).unwrap();
    let mut output = Vec::new();
    resampler.process(&input, &mut output).unwrap();
    assert_eq!(output, input, "nothing is held back");
    resampler.flush(&mut output).unwrap();
    assert_eq!(output, input);
}

#[test]
fn zero_rates_and_channels_are_refused() {
    for (from, to, channels) in [(0, 48_000, 2), (44_100, 0, 2), (44_100, 48_000, 0)] {
        assert!(matches!(
            Resampler::new(from, to, channels),
            Err(ResampleError::Invalid { .. })
        ));
    }
}

#[test]
fn what_is_owed_is_what_a_flush_gives() {
    for (from, to) in [
        (44_100, 48_000),
        (48_000, 44_100),
        (22_050, 96_000),
        (44_100, 44_100),
    ] {
        let mut resampler = Resampler::new(from, to, 2).unwrap();
        let input = tone(440.0, from, 3001, 2);
        let mut output = Vec::new();
        resampler.process(&input, &mut output).unwrap();
        let owed = resampler.owed();
        let before = output.len() / 2;
        resampler.flush(&mut output).unwrap();
        assert_eq!(owed, (output.len() / 2 - before) as u64, "{from} -> {to}");
        assert_eq!(resampler.owed(), 0);
    }
}

#[test]
fn a_stream_fed_on_through_a_join_lands_where_owed_says() {
    // A then B through one resampler: B's first frame comes out where `owed` said after A.
    let a = tone(440.0, 44_100, 5000, 1);
    let mut b = vec![0.0; 5000];
    b[0] = 1.0;
    let mut resampler = Resampler::new(44_100, 44_100, 1).unwrap();
    let mut output = Vec::new();
    resampler.process(&a, &mut output).unwrap();
    let boundary = output.len() as u64 + resampler.owed();
    resampler.process(&b, &mut output).unwrap();
    resampler.flush(&mut output).unwrap();
    assert_eq!(boundary, 5000);
    assert_eq!(output[5000].to_bits(), 1.0_f32.to_bits());
    // Resampled, the joined stream is as long as the two at the new rate.
    let mut resampler = Resampler::new(44_100, 48_000, 1).unwrap();
    let mut output = Vec::new();
    resampler.process(&a, &mut output).unwrap();
    let boundary = output.len() as u64 + resampler.owed();
    resampler.process(&a, &mut output).unwrap();
    resampler.flush(&mut output).unwrap();
    assert_eq!(boundary, resampler.output_frames(5000));
    assert_eq!(output.len() as u64, resampler.output_frames(10_000));
}
