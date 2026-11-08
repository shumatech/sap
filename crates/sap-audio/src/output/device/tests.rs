// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

#![expect(clippy::cast_precision_loss, reason = "test signals are short")]

use std::f32::consts::TAU;
use std::thread;
use std::time::Duration;

use super::*;
use crate::output::ring;

#[test]
fn backends_parse_and_print() {
    for backend in [
        Backend::Auto,
        Backend::PipeWire,
        Backend::PulseAudio,
        Backend::Alsa,
        Backend::Jack,
    ] {
        assert_eq!(backend.to_string().parse::<Backend>(), Ok(backend));
    }
    assert_eq!("PipeWire".parse::<Backend>(), Ok(Backend::PipeWire));
    assert_eq!("pulse".parse::<Backend>(), Ok(Backend::PulseAudio));
    assert_eq!(
        "oss".parse::<Backend>(),
        Err(UnknownBackend("oss".to_owned()))
    );
}

#[test]
fn devices_are_found_by_id_or_name() {
    let devices: Vec<(String, String)> = [
        ("pipewire:output_default", "default_output"),
        (
            "pipewire:alsa_output.usb-AMP.analog-stereo",
            "USB AMP Analog Stereo",
        ),
        ("pipewire:hdmi", "HDMI"),
    ]
    .iter()
    .map(|(id, name)| ((*id).to_owned(), (*name).to_owned()))
    .collect();
    assert_eq!(find(&devices, "pipewire:hdmi"), Some(2));
    assert_eq!(
        find(&devices, "alsa_output.usb-AMP.analog-stereo"),
        Some(1),
        "without the host"
    );
    assert_eq!(
        find(&devices, "usb amp analog stereo"),
        Some(1),
        "by name, any case"
    );
    assert_eq!(find(&devices, "speakers"), None);
}

#[test]
fn an_unbuilt_backend_is_unavailable() {
    #[cfg(not(feature = "jack"))]
    assert!(matches!(
        CpalOutput::new(Backend::Jack).open(None),
        Err(OutputError::HostUnavailable(_))
    ));
}

/// Plays a quiet 440 Hz tone for a second on the default device of each backend this build
/// has, for listening.
#[test]
#[ignore = "plays sound on the default audio device"]
fn a_tone_plays_on_the_default_device() {
    for backend in [
        Backend::Auto,
        Backend::PipeWire,
        Backend::PulseAudio,
        Backend::Alsa,
    ] {
        let output = CpalOutput::new(backend);
        let Ok(device) = output.open(None) else {
            eprintln!("{backend}: not available");
            continue;
        };
        let format = device.format();
        eprintln!("{backend}: {} at {format:?}", device.name());
        let rate = format.sample_rate as usize;
        let channels = usize::from(format.channels);
        let (mut feeder, renderer) = ring(format, rate);
        let tone: Vec<f32> = (0..rate)
            .flat_map(|frame| {
                let sample = 0.1 * (TAU * 440.0 * frame as f32 / rate as f32).sin();
                std::iter::repeat_n(sample, channels)
            })
            .collect();
        feeder.push(&tone);
        let stream = device.start(renderer).unwrap();
        thread::sleep(Duration::from_millis(1200));
        assert_eq!(stream.failure(), None, "{backend}");
        assert_eq!(
            feeder.frames_played(),
            rate as u64,
            "{backend}: the whole tone"
        );
        thread::sleep(Duration::from_millis(300));
    }
}

/// A real cpal stream, silently: ALSA's `null` device discards what it's given.
#[test]
fn a_stream_plays_on_the_alsa_null_device() {
    let output = CpalOutput::new(Backend::Alsa);
    let Ok(device) = output.open(Some("alsa:null")) else {
        eprintln!("no ALSA null device here");
        return;
    };
    let format = device.format();
    let frames = format.sample_rate as usize / 5;
    let (mut feeder, renderer) = ring(format, frames);
    feeder.push(&vec![0.0; frames * usize::from(format.channels)]);
    let stream = device.start(renderer).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while feeder.frames_played() < frames as u64 && std::time::Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(feeder.frames_played(), frames as u64);
    assert_eq!(stream.failure(), None);
}
