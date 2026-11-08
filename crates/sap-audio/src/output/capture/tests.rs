// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

#![expect(clippy::cast_precision_loss, reason = "test signals are short")]

use super::*;
use crate::output::ring;

const FORMAT: DeviceFormat = DeviceFormat {
    sample_rate: 44_100,
    channels: 2,
};

const WAIT: Duration = Duration::from_secs(5);

#[test]
fn it_records_what_it_is_given() {
    let (output, capture) = CaptureOutput::new(FORMAT);
    let device = output.open(None, None).unwrap();
    let (mut feeder, renderer) = ring(device.format(), 10_000);
    let _stream = device.start(renderer).unwrap();
    let samples: Vec<f32> = (0..20_000).map(|n| n as f32 / 20_000.0).collect();
    feeder.push(&samples);
    assert!(capture.wait_for(10_000, WAIT));
    assert_eq!(capture.samples(), samples);
    assert_eq!(capture.take(), samples);
    assert_eq!(capture.frames(), 0);
}

#[test]
fn a_paused_ring_records_nothing_more() {
    let (output, capture) = CaptureOutput::new(FORMAT);
    let device = output.open(None, None).unwrap();
    let (mut feeder, renderer) = ring(device.format(), 50_000);
    feeder.pause_now();
    feeder.push(&vec![0.5; 50_000 * 2]);
    let _stream = device.start(renderer).unwrap();
    thread::sleep(Duration::from_millis(50));
    assert!(feeder.is_silent());
    assert_eq!(capture.frames(), 0, "nothing while paused");
    feeder.set_paused(false);
    assert!(capture.wait_for(50_000, WAIT));
}

#[test]
fn faults_can_be_injected() {
    let (output, capture) = CaptureOutput::new(FORMAT);
    capture.refuse_opens(2);
    assert!(output.open(None, None).is_err());
    assert!(output.open(None, None).is_err());
    let device = output.open(None, None).unwrap();
    assert_eq!(capture.opens(), 1);
    let (mut feeder, renderer) = ring(device.format(), 1000);
    let stream = device.start(renderer).unwrap();
    assert_eq!(stream.failure(), None);
    capture.lose("unplugged");
    assert_eq!(stream.failure().as_deref(), Some("unplugged"));
    thread::sleep(Duration::from_millis(20));
    feeder.push(&[0.5; 200]);
    thread::sleep(Duration::from_millis(20));
    assert_eq!(capture.frames(), 0, "a lost device plays nothing");
    drop(stream);
    let _again = output.open(None, None).unwrap();
    assert_eq!(capture.opens(), 2);
}

#[test]
fn a_held_device_takes_nothing() {
    let (output, capture) = CaptureOutput::new(FORMAT);
    capture.hold(true);
    let device = output.open(None, None).unwrap();
    let (mut feeder, renderer) = ring(device.format(), 1000);
    let _stream = device.start(renderer).unwrap();
    feeder.push(&[0.5; 2000]);
    thread::sleep(Duration::from_millis(20));
    assert_eq!(capture.frames(), 0);
    capture.hold(false);
    assert!(capture.wait_for(1000, WAIT));
}

#[test]
fn a_device_can_be_allowed_a_number_of_frames() {
    let (output, capture) = CaptureOutput::new(FORMAT);
    capture.hold(true);
    let device = output.open(None, None).unwrap();
    let (mut feeder, renderer) = ring(device.format(), 5000);
    let _stream = device.start(renderer).unwrap();
    feeder.push(&vec![0.5; 10_000]);
    capture.allow(1500);
    assert!(capture.wait_for(1500, WAIT));
    thread::sleep(Duration::from_millis(20));
    assert_eq!(capture.frames(), 1500, "then it holds");
    capture.hold(false);
    assert!(capture.wait_for(5000, WAIT));
}

#[test]
fn it_plays_the_rates_it_was_given() {
    let (output, capture) = CaptureOutput::with_rates(FORMAT, &[48_000, 96_000]);
    let device = output.open(None, Some(96_000)).unwrap();
    assert_eq!(device.format().sample_rate, 96_000);
    assert_eq!(device.default_rate(), 44_100);
    assert_eq!(
        device.rates(),
        [44_100..=44_100, 48_000..=48_000, 96_000..=96_000]
    );
    let device = output.open(None, Some(22_050)).unwrap();
    assert_eq!(device.format(), FORMAT, "not one it plays: its default");
    let _device = output.open(None, None).unwrap();
    assert_eq!(capture.rates(), [96_000, 44_100, 44_100]);
}
