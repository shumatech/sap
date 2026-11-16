// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

use sap_core::model::{AudioProperties, Codec, Track};
use sap_core::ports::{MediaStream, SourceError};
use sap_core::queue::{PlayQueue, QueueOp};

use super::*;
use crate::output::{Capture, CaptureOutput};

const DEVICE: DeviceFormat = DeviceFormat {
    sample_rate: 48_000,
    channels: 2,
};

/// 20 ms at the device rate: a fade.
const RAMP: usize = 960;

const WAIT: Duration = Duration::from_secs(10);

/// A local file as a stream.
struct FileStream(File);

impl Read for FileStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Seek for FileStream {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.0.seek(pos)
    }
}

impl MediaStream for FileStream {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        self.0.metadata().ok().map(|metadata| metadata.len())
    }
}

/// Opens local files.
struct Files;

impl StreamOpener for Files {
    fn open(&self, locator: &Locator) -> Result<Box<dyn MediaStream>, SourceError> {
        let path = locator.as_path().unwrap();
        let file = File::open(path).map_err(|error| SourceError::Item {
            location: locator.to_string(),
            source: Box::new(error),
        })?;
        Ok(Box::new(FileStream(file)))
    }
}

/// The events the engine sent.
#[derive(Clone, Default)]
struct Events(Arc<Mutex<Vec<PlayerEvent>>>);

impl Events {
    fn sink(&self) -> EventSink {
        let events = Arc::clone(&self.0);
        Arc::new(move |event| events.lock().unwrap().push(event))
    }

    fn all(&self) -> Vec<PlayerEvent> {
        self.0.lock().unwrap().clone()
    }

    /// Waits for an event matching `wanted`.
    fn wait_for(&self, wanted: impl Fn(&PlayerEvent) -> bool) -> PlayerEvent {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(event) = self.all().into_iter().find(&wanted) {
                return event;
            }
            assert!(
                Instant::now() < deadline,
                "no such event in {:?}",
                self.all()
            );
            thread::sleep(Duration::from_millis(1));
        }
    }
}

/// An engine on a capture device, with queue entries to load.
struct Harness {
    engine: AudioEngine,
    capture: Capture,
    events: Events,
    entries: Vec<EntryId>,
}

impl Harness {
    fn new() -> Self {
        Self::with(|_| {}, 100)
    }

    /// An engine at `volume`, after `setup` prepares the capture device.
    fn with(setup: impl FnOnce(&Capture), volume: u8) -> Self {
        Self::on(CaptureOutput::new(DEVICE), setup, volume)
    }

    /// An engine on a device that plays `rates` as well as 48 kHz.
    fn with_rates(rates: &[u32], setup: impl FnOnce(&Capture)) -> Self {
        Self::on(CaptureOutput::with_rates(DEVICE, rates), setup, 100)
    }

    fn on(
        (output, capture): (CaptureOutput, Capture),
        setup: impl FnOnce(&Capture),
        volume: u8,
    ) -> Self {
        setup(&capture);
        let events = Events::default();
        let options = EngineOptions {
            backend: Box::new(output),
            device: None,
            opener: Arc::new(Files),
            volume,
            muted: false,
        };
        let engine = AudioEngine::spawn(options, events.sink()).unwrap();
        let mut queue = PlayQueue::new();
        let tracks = (0..6)
            .map(|_| {
                Arc::new(Track::untagged(
                    Locator::File("unused".into()),
                    AudioProperties::new(Codec::Flac),
                ))
            })
            .collect();
        let entries = queue.apply(QueueOp::Append(tracks));
        Self {
            engine,
            capture,
            events,
            entries,
        }
    }

    fn send(&self, command: PlayerCommand) {
        self.engine.handle().send(command).unwrap();
    }

    /// Loads fixture `path` as entry `index`.
    fn load(&self, index: usize, path: &str, paused: bool) {
        self.load_at(index, path, Duration::ZERO, paused);
    }

    fn load_at(&self, index: usize, path: &str, start_at: Duration, paused: bool) {
        self.send(PlayerCommand::Load {
            entry: self.entries[index],
            locator: Locator::File(sap_fixtures::path(path)),
            gain: 1.0,
            start_at,
            paused,
        });
    }

    /// Sets fixture `path`, as entry `index`, to follow the current track.
    fn set_next(&self, index: usize, path: &str) {
        self.send(PlayerCommand::SetNext(Some(NextTrack {
            entry: self.entries[index],
            locator: Locator::File(sap_fixtures::path(path)),
            gain: 1.0,
        })));
    }

    /// The `Advanced` events so far, as (from, to) entry indexes.
    fn advanced(&self) -> Vec<(usize, usize)> {
        let index = |entry| self.entries.iter().position(|e| *e == entry).unwrap();
        self.events
            .all()
            .into_iter()
            .filter_map(|event| match event {
                PlayerEvent::Advanced { from, to, .. } => Some((index(from), index(to))),
                _ => None,
            })
            .collect()
    }

    fn status(&self) -> PlayerStatus {
        self.engine.handle().status()
    }

    /// Waits until entry `index` has finished.
    fn finished(&self, index: usize) {
        let entry = self.entries[index];
        self.events
            .wait_for(|event| *event == PlayerEvent::Finished(entry));
    }

    /// Waits until the engine has done what it was sent: until the status shows `wanted`.
    fn settle(&self, wanted: impl Fn(&PlayerStatus) -> bool) {
        let deadline = Instant::now() + WAIT;
        while !wanted(&self.status()) {
            assert!(Instant::now() < deadline, "{:?}", self.status());
            thread::sleep(Duration::from_millis(1));
        }
        // Let it fill the ring.
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_track_plays_to_its_end_at_the_device_format() {
    let harness = Harness::new();
    harness.load(0, "audio/same-song.flac", false);
    harness.finished(0);
    assert_eq!(
        harness.events.all()[0],
        PlayerEvent::Started {
            entry: harness.entries[0],
            duration: Some(Duration::from_secs(1))
        }
    );
    // 44.1 kHz resampled to exactly a second at 48 kHz.
    assert_eq!(harness.capture.frames(), 48_000);
    let status = harness.status();
    assert_eq!(status.state, PlayState::Stopped);
    assert_eq!(status.entry, None);

    // Mono at 22.05 kHz plays on both channels.
    let mono = harness.capture.take();
    assert!(mono.iter().any(|sample| sample.abs() > 0.05));
    harness.load(1, "audio/mono.mp3", false);
    harness.finished(1);
    let samples = harness.capture.take();
    assert_eq!(samples.len(), 48_000 * 2);
    assert!(
        samples
            .as_chunks::<2>()
            .0
            .iter()
            .all(|[left, right]| left.to_bits() == right.to_bits())
    );
}

#[test]
fn a_paused_load_plays_nothing_until_play() {
    let harness = Harness::new();
    harness.load(0, "audio/same-song.flac", true);
    harness.settle(|status| status.state == PlayState::Paused);
    assert_eq!(harness.capture.frames(), 0);
    assert_eq!(harness.status().duration, Some(Duration::from_secs(1)));
    harness.send(PlayerCommand::Play);
    harness.finished(0);
    assert_eq!(harness.capture.frames(), 48_000);
    assert!(harness.events.all().contains(&PlayerEvent::Resumed));
}

#[test]
fn pausing_fades_out_and_plays_nothing_more() {
    let harness = Harness::with(|capture| capture.hold(true), 100);
    harness.load(0, "audio/chirp.flac", false);
    harness.settle(|status| status.state == PlayState::Playing);
    harness.capture.allow(1000);
    assert!(harness.capture.wait_for(1000, WAIT));
    harness.send(PlayerCommand::Pause);
    harness.settle(|status| status.state == PlayState::Paused);
    harness.capture.hold(false);
    thread::sleep(Duration::from_millis(100));
    assert_eq!(harness.capture.frames(), 1000 + RAMP, "then only the fade");
    let fade = harness.capture.samples();
    assert!(fade[fade.len() - 2].abs() < 1e-3, "ends silent");
    // 1,960 frames at 48 kHz.
    assert_eq!(harness.status().position, Duration::from_nanos(40_833_333));
    harness.send(PlayerCommand::Toggle);
    harness.finished(0);
    assert_eq!(harness.capture.frames(), 96_000, "nothing lost");
    let events = harness.events.all();
    assert!(events.contains(&PlayerEvent::Paused) && events.contains(&PlayerEvent::Resumed));
}

#[test]
fn stopping_fades_out_and_unloads() {
    let harness = Harness::with(|capture| capture.hold(true), 100);
    harness.load(0, "audio/chirp.flac", false);
    harness.settle(|status| status.state == PlayState::Playing);
    harness.capture.allow(1000);
    assert!(harness.capture.wait_for(1000, WAIT));
    harness.send(PlayerCommand::Stop);
    harness.settle(|status| status.state == PlayState::Stopped);
    harness.capture.hold(false);
    thread::sleep(Duration::from_millis(100));
    assert_eq!(harness.capture.frames(), 1000 + RAMP);
    assert_eq!(harness.status().entry, None);
    let events = harness.events.all();
    assert!(events.contains(&PlayerEvent::Stopped));
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, PlayerEvent::Finished(_)))
    );
    // Play does nothing with nothing loaded; a new load plays.
    harness.send(PlayerCommand::Play);
    harness.load(1, "audio/same-song.flac", false);
    harness.finished(1);
    assert_eq!(harness.capture.frames(), 1000 + RAMP + 48_000);
}

#[test]
fn seeking_plays_from_there() {
    let harness = Harness::new();
    harness.load(0, "audio/chirp.flac", true);
    harness.settle(|status| status.state == PlayState::Paused);
    harness.send(PlayerCommand::Seek(Duration::from_millis(1500)));
    harness.settle(|status| status.position == Duration::from_millis(1500));
    assert_eq!(harness.capture.frames(), 0);
    harness.send(PlayerCommand::Play);
    harness.finished(0);
    assert_eq!(harness.capture.frames(), 24_000, "the last half second");
}

#[test]
fn seeking_while_playing_drops_what_was_queued() {
    let harness = Harness::with(|capture| capture.hold(true), 100);
    harness.load(0, "audio/chirp.flac", false);
    harness.settle(|status| status.state == PlayState::Playing);
    harness.send(PlayerCommand::Seek(Duration::from_secs(1)));
    harness.settle(|status| status.position == Duration::from_secs(1));
    harness.capture.hold(false);
    harness.finished(0);
    assert_eq!(harness.capture.frames(), 48_000);
    // It fades in from silence.
    assert!(harness.capture.samples()[0].abs() < 1e-3);
}

#[test]
fn loading_can_start_partway() {
    let harness = Harness::new();
    harness.load_at(0, "audio/chirp.flac", Duration::from_millis(500), true);
    harness.settle(|status| status.state == PlayState::Paused);
    let status = harness.status();
    assert_eq!(status.position, Duration::from_millis(500));
    assert_eq!(status.duration, Some(Duration::from_secs(2)));
    harness.send(PlayerCommand::Play);
    harness.finished(0);
    assert_eq!(harness.capture.frames(), 72_000);
}

/// The samples of `path` played at full volume.
fn reference(path: &str) -> Vec<f32> {
    let harness = Harness::new();
    harness.load(0, path, false);
    harness.finished(0);
    harness.capture.samples()
}

#[test]
fn volume_and_mute_ramp_and_are_reported() {
    let full = reference("audio/same-song.flac");
    let quarter = volume_gain(50);

    // Started at 50 %: no ramp from full volume.
    let harness = Harness::with(|_| {}, 50);
    assert_eq!(harness.status().volume, 50);
    harness.load(0, "audio/same-song.flac", false);
    harness.finished(0);
    let quiet = harness.capture.take();
    assert!(
        quiet
            .iter()
            .zip(&full)
            .all(|(a, b)| (a - b * quarter).abs() < 1e-5)
    );

    // Changed while playing: a ramp, then the new volume.
    let harness = Harness::with(|capture| capture.hold(true), 100);
    harness.load(0, "audio/same-song.flac", false);
    harness.settle(|status| status.state == PlayState::Playing);
    harness.send(PlayerCommand::SetVolume(50));
    harness.settle(|status| status.volume == 50);
    harness.capture.hold(false);
    harness.finished(0);
    let changed = harness.capture.take();
    let after = RAMP * 2;
    assert!(
        changed[after..]
            .iter()
            .zip(&full[after..])
            .all(|(a, b)| (a - b * quarter).abs() < 1e-5)
    );
    let biggest = changed
        .windows(4)
        .step_by(2)
        .map(|pair| (pair[2] - pair[0]).abs())
        .fold(0.0, f32::max);
    let source = full
        .windows(4)
        .step_by(2)
        .map(|pair| (pair[2] - pair[0]).abs())
        .fold(0.0, f32::max);
    assert!(biggest <= source + 1e-3, "no jump: {biggest} vs {source}");

    // Muting keeps the volume.
    let harness = Harness::with(|capture| capture.hold(true), 100);
    harness.load(0, "audio/same-song.flac", false);
    harness.settle(|status| status.state == PlayState::Playing);
    harness.send(PlayerCommand::SetMute(true));
    harness.settle(|status| status.muted);
    assert_eq!(harness.status().volume, 100);
    harness.capture.hold(false);
    harness.finished(0);
    assert!(
        harness.capture.samples()[after..]
            .iter()
            .all(|sample| *sample == 0.0)
    );
}

#[test]
fn setting_the_volume_is_an_event_once_the_status_has_it() {
    let harness = Harness::new();
    harness.send(PlayerCommand::SetVolume(35));
    let event = harness
        .events
        .wait_for(|event| matches!(event, PlayerEvent::VolumeChanged { .. }));
    assert_eq!(
        event,
        PlayerEvent::VolumeChanged {
            volume: 35,
            muted: false
        }
    );
    assert_eq!(harness.status().volume, 35, "the status first");
    harness.send(PlayerCommand::SetMute(true));
    let event = harness
        .events
        .wait_for(|event| matches!(event, PlayerEvent::VolumeChanged { muted: true, .. }));
    assert_eq!(
        event,
        PlayerEvent::VolumeChanged {
            volume: 35,
            muted: true
        }
    );
    assert!(harness.status().muted);
}

#[test]
fn a_track_that_wont_play_is_an_error() {
    let harness = Harness::new();
    harness.load(0, "audio/gone.flac", false);
    let entry = harness.entries[0];
    let PlayerEvent::Error { message, .. } = harness
        .events
        .wait_for(|event| matches!(event, PlayerEvent::Error { entry: e, .. } if *e == entry))
    else {
        unreachable!();
    };
    assert!(message.contains("couldn't read"), "{message}");
    assert_eq!(harness.status().state, PlayState::Stopped);

    harness.load(1, "images/cover.jpg", false);
    let entry = harness.entries[1];
    harness
        .events
        .wait_for(|event| matches!(event, PlayerEvent::Error { entry: e, .. } if *e == entry));
    assert_eq!(harness.capture.frames(), 0);
}

#[test]
fn a_lost_device_is_reopened_and_playback_carries_on() {
    let harness = Harness::with(|capture| capture.hold(true), 100);
    harness.load(0, "audio/chirp.flac", false);
    harness.settle(|status| status.state == PlayState::Playing);
    harness.capture.refuse_opens(2);
    harness.capture.lose("unplugged");
    harness.events.wait_for(|event| {
        *event
            == PlayerEvent::DeviceLost {
                reason: "unplugged".to_owned(),
            }
    });
    harness.events.wait_for(|event| {
        *event
            == PlayerEvent::DeviceChanged {
                name: "Capture".to_owned(),
            }
    });
    assert_eq!(harness.capture.opens(), 2, "two refused, then reopened");
    harness.capture.hold(false);
    harness.finished(0);
    assert_eq!(harness.capture.frames(), 96_000, "from where it was heard");
}

#[test]
fn another_device_can_be_chosen() {
    let harness = Harness::new();
    harness.load(0, "audio/chirp.flac", true);
    harness.settle(|status| status.state == PlayState::Paused);
    harness.send(PlayerCommand::SetDevice(Some("other".to_owned())));
    harness
        .events
        .wait_for(|event| matches!(event, PlayerEvent::DeviceChanged { .. }));
    assert_eq!(harness.capture.opens(), 2);
    assert_eq!(harness.status().state, PlayState::Paused, "still paused");
    harness.send(PlayerCommand::Play);
    harness.finished(0);
    assert_eq!(harness.capture.frames(), 96_000);
}

#[test]
fn a_device_that_wont_open_is_refused_and_the_one_before_used_again() {
    let harness = Harness::new();
    harness.load(0, "audio/chirp.flac", true);
    harness.settle(|status| status.state == PlayState::Paused);
    harness.capture.refuse_opens(1);
    harness.send(PlayerCommand::SetDevice(Some("missing".to_owned())));
    harness.events.wait_for(|event| {
        matches!(
            event,
            PlayerEvent::DeviceRefused { device: Some(device), .. } if device == "missing"
        )
    });
    harness
        .events
        .wait_for(|event| matches!(event, PlayerEvent::DeviceChanged { .. }));
    assert_eq!(
        harness.capture.opens(),
        2,
        "the first, then the one before again"
    );
    harness.send(PlayerCommand::Play);
    harness.finished(0);
    assert_eq!(harness.capture.frames(), 96_000, "playback carried on");
}

#[test]
fn no_device_at_startup_is_an_error() {
    let (output, capture) = CaptureOutput::new(DEVICE);
    capture.refuse_opens(1);
    let options = EngineOptions {
        backend: Box::new(output),
        device: None,
        opener: Arc::new(Files),
        volume: 100,
        muted: false,
    };
    assert!(matches!(
        AudioEngine::spawn(options, Events::default().sink()),
        Err(StartError::Output(OutputError::NoDevice(_)))
    ));
}

#[test]
fn dropping_the_engine_stops_it() {
    let harness = Harness::new();
    let handle = harness.engine.handle();
    harness.load(0, "audio/chirp.flac", false);
    drop(harness);
    assert_eq!(handle.send(PlayerCommand::Play), Err(Stopped));
}

/// The samples of the fixture at `path`, decoded.
fn decoded(path: &str) -> Vec<f32> {
    let locator = Locator::File(sap_fixtures::path(path));
    let mut decoder = TrackDecoder::open(&Files, &locator).unwrap();
    let mut samples = Vec::new();
    while let Some(block) = decoder.next_block().unwrap() {
        samples.extend_from_slice(block.samples);
    }
    samples
}

#[test]
fn the_device_plays_at_the_tracks_rate_when_it_can() {
    let harness = Harness::with_rates(&[44_100, 96_000], |_| {});
    assert_eq!(harness.capture.rates(), [48_000], "opened at its default");

    // Reopened at 44.1 kHz: the decoded samples, untouched once the fade-in is done.
    harness.load(0, "audio/same-song.flac", false);
    harness.finished(0);
    assert_eq!(harness.capture.rates(), [48_000, 44_100]);
    let played = harness.capture.take();
    let source = decoded("audio/same-song.flac");
    assert_eq!(played.len(), source.len(), "44,100 frames");
    let after = 882 * 2;
    assert!(
        played[after..]
            .iter()
            .zip(&source[after..])
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );

    // Reopened at 96 kHz, and not again for another track at that rate.
    harness.load(1, "audio/same-song-24-96.flac", false);
    harness.finished(1);
    harness.load(2, "audio/same-song-24-96.flac", false);
    harness.finished(2);
    assert_eq!(harness.capture.rates(), [48_000, 44_100, 96_000]);
    assert_eq!(harness.capture.take().len(), 2 * 96_000 * 2);

    // 22.05 kHz isn't a rate it plays: back to its default, and resampled.
    harness.load(3, "audio/mono.mp3", false);
    harness.finished(3);
    harness.load(4, "audio/mono.mp3", false);
    harness.finished(4);
    assert_eq!(harness.capture.rates(), [48_000, 44_100, 96_000, 48_000]);
    assert_eq!(harness.capture.take().len(), 2 * 48_000 * 2);
}

#[test]
fn a_device_that_plays_one_rate_is_never_reopened() {
    let harness = Harness::new();
    harness.load(0, "audio/same-song.flac", false);
    harness.finished(0);
    harness.load(1, "audio/same-song-24-96.flac", false);
    harness.finished(1);
    assert_eq!(harness.capture.rates(), [48_000]);
    assert_eq!(
        harness.capture.frames(),
        2 * 48_000,
        "both resampled to 48 kHz"
    );
}

#[test]
fn a_failed_reopen_at_a_new_rate_is_retried() {
    let harness = Harness::with_rates(&[44_100], |_| {});
    harness.capture.refuse_opens(1);
    harness.load(0, "audio/same-song.flac", false);
    harness
        .events
        .wait_for(|event| matches!(event, PlayerEvent::DeviceLost { .. }));
    harness.finished(0);
    assert_eq!(harness.capture.rates(), [48_000, 44_100]);
    assert_eq!(harness.capture.frames(), 44_100, "all of it, at its rate");
    assert!(harness.events.all().contains(&PlayerEvent::DeviceChanged {
        name: "Capture".to_owned()
    }));
}

#[test]
fn a_lost_device_comes_back_at_the_tracks_rate() {
    let harness = Harness::with_rates(&[44_100], |capture| capture.hold(true));
    harness.load(0, "audio/chirp.flac", false);
    harness.settle(|status| status.state == PlayState::Playing);
    harness.capture.lose("unplugged");
    harness
        .events
        .wait_for(|event| matches!(event, PlayerEvent::DeviceChanged { .. }));
    harness.capture.hold(false);
    harness.finished(0);
    assert_eq!(harness.capture.rates(), [48_000, 44_100, 44_100]);
    assert_eq!(harness.capture.frames(), 88_200);
}

const A: &str = "audio/same-song.flac";

/// No `Advanced` events.
const NONE: [(usize, usize); 0] = [];
const B: &str = "audio/chirp.flac";

/// 20 ms at 44.1 kHz: the fade-in at the start of a load.
const RAMP_44: usize = 882;

/// Whether `played` is `expected` bit for bit, after `skip` frames of stereo.
fn same_after(played: &[f32], expected: &[f32], skip: usize) -> bool {
    played.len() == expected.len()
        && played[skip * 2..]
            .iter()
            .zip(&expected[skip * 2..])
            .all(|(a, b)| a.to_bits() == b.to_bits())
}

#[test]
fn the_next_track_follows_without_a_gap() {
    let harness = Harness::with_rates(&[44_100], |_| {});
    harness.load(0, A, false);
    harness.set_next(1, B);
    harness.finished(1);
    let expected: Vec<f32> = decoded(A).into_iter().chain(decoded(B)).collect();
    assert!(same_after(&harness.capture.samples(), &expected, RAMP_44));
    assert_eq!(harness.advanced(), [(0, 1)]);
    let events = harness.events.all();
    assert!(events.contains(&PlayerEvent::Advanced {
        from: harness.entries[0],
        to: harness.entries[1],
        duration: Some(Duration::from_secs(2)),
    }));
    assert!(!events.contains(&PlayerEvent::Finished(harness.entries[0])));
    assert_eq!(
        harness.capture.rates(),
        [48_000, 44_100],
        "one rate for both"
    );
}

#[test]
fn advanced_fires_at_the_boundary_frame() {
    let harness = Harness::with_rates(&[44_100], |capture| capture.hold(true));
    harness.load(0, A, false);
    harness.set_next(1, B);
    harness.settle(|status| status.state == PlayState::Playing);
    harness.capture.allow(44_099);
    assert!(harness.capture.wait_for(44_099, WAIT));
    thread::sleep(Duration::from_millis(50));
    assert_eq!(harness.advanced(), NONE, "a frame before");
    let status = harness.status();
    assert_eq!(status.entry, Some(harness.entries[0]));
    assert_eq!(status.position, frames_to_time(44_099, 44_100));
    assert_eq!(status.duration, Some(Duration::from_secs(1)));

    harness.capture.allow(1);
    harness
        .events
        .wait_for(|event| matches!(event, PlayerEvent::Advanced { .. }));
    let status = harness.status();
    assert_eq!(status.entry, Some(harness.entries[1]));
    assert_eq!(status.position, Duration::ZERO);
    assert_eq!(status.duration, Some(Duration::from_secs(2)));
}

#[test]
fn resampled_tracks_follow_without_a_gap() {
    // The same source rate: one resampler carries on through the join.
    let harness = Harness::with(|capture| capture.hold(true), 100);
    harness.load(0, A, false);
    harness.set_next(1, A);
    harness.settle(|status| status.state == PlayState::Playing);
    harness.capture.allow(47_999);
    assert!(harness.capture.wait_for(47_999, WAIT));
    thread::sleep(Duration::from_millis(50));
    assert_eq!(harness.advanced(), NONE);
    harness.capture.hold(false);
    harness.finished(1);
    assert_eq!(harness.capture.frames(), 96_000, "two seconds at 48 kHz");
    assert_eq!(harness.advanced(), [(0, 1)]);

    // Another source format: flushed and rebuilt at the join.
    let harness = Harness::new();
    harness.load(0, A, false);
    harness.set_next(1, "audio/mono.mp3");
    harness.finished(1);
    assert_eq!(harness.capture.frames(), 96_000);
    assert_eq!(harness.advanced(), [(0, 1)]);
}

#[test]
fn a_rate_change_reopens_the_device_between_tracks() {
    let harness = Harness::with_rates(&[44_100, 96_000], |_| {});
    harness.load(0, A, false);
    harness.set_next(1, "audio/same-song-24-96.flac");
    harness.finished(1);
    assert_eq!(harness.capture.rates(), [48_000, 44_100, 96_000]);
    let played = harness.capture.samples();
    let first = decoded(A);
    assert_eq!(played.len(), first.len() + 96_000 * 2);
    assert!(
        same_after(
            &played[first.len()..],
            &decoded("audio/same-song-24-96.flac"),
            0
        ),
        "untouched, with no fade-in"
    );
    assert_eq!(harness.advanced(), [(0, 1)]);
}

/// A harness that has played `frames` of A, with B set to follow, and has had time to start
/// decoding B after A.
fn near_the_end_of_a(frames: usize) -> Harness {
    let harness = Harness::with_rates(&[44_100], |capture| capture.hold(true));
    harness.load(0, A, false);
    harness.set_next(1, B);
    harness.settle(|status| status.state == PlayState::Playing);
    harness.capture.allow(frames);
    assert!(harness.capture.wait_for(frames, WAIT));
    thread::sleep(Duration::from_millis(50));
    harness
}

#[test]
fn seeking_near_the_end_of_a_track_brings_it_back() {
    let harness = near_the_end_of_a(40_000);
    harness.send(PlayerCommand::Seek(Duration::from_millis(900)));
    harness.settle(|status| status.position == Duration::from_millis(900));
    assert_eq!(harness.status().entry, Some(harness.entries[0]));
    harness.capture.hold(false);
    harness.finished(1);
    // 40,000 frames, then from 39,690 to the end, then all of B.
    let played = harness.capture.samples();
    assert_eq!(played.len(), (40_000 + 4410 + 88_200) * 2);
    let a = decoded(A);
    assert!(same_after(
        &played[40_000 * 2..44_410 * 2],
        &a[39_690 * 2..],
        RAMP_44
    ));
    assert!(same_after(&played[44_410 * 2..], &decoded(B), 0));
    assert_eq!(harness.advanced(), [(0, 1)], "once");
}

#[test]
fn a_next_track_changed_late_follows_instead() {
    let harness = near_the_end_of_a(40_000);
    harness.set_next(2, A);
    // Held until the engine has taken it: what the device takes meanwhile isn't heard twice.
    thread::sleep(Duration::from_millis(50));
    harness.capture.hold(false);
    harness.finished(2);
    let expected: Vec<f32> = decoded(A).into_iter().chain(decoded(A)).collect();
    assert!(
        same_after(&harness.capture.samples(), &expected, RAMP_44),
        "the first track carries on seamlessly"
    );
    assert_eq!(harness.advanced(), [(0, 2)]);

    // Cleared late, the first track finishes.
    let harness = near_the_end_of_a(40_000);
    harness.send(PlayerCommand::SetNext(None));
    thread::sleep(Duration::from_millis(50));
    harness.capture.hold(false);
    harness.finished(0);
    assert!(same_after(&harness.capture.samples(), &decoded(A), RAMP_44));
    assert_eq!(harness.advanced(), NONE);
}

#[test]
fn a_next_track_that_wont_open_is_an_error_and_another_can_follow() {
    let harness = Harness::with_rates(&[44_100], |capture| capture.hold(true));
    harness.load(0, A, false);
    harness.set_next(1, "audio/gone.flac");
    let entry = harness.entries[1];
    harness
        .events
        .wait_for(|event| matches!(event, PlayerEvent::Error { entry: e, .. } if *e == entry));
    assert_eq!(harness.status().entry, Some(harness.entries[0]), "plays on");
    harness.set_next(2, B);
    thread::sleep(Duration::from_millis(50));
    harness.capture.hold(false);
    harness.finished(2);
    assert_eq!(harness.capture.frames(), 44_100 + 88_200);
    assert_eq!(harness.advanced(), [(0, 2)]);
}

#[test]
fn a_next_track_set_after_the_current_one_is_decoded_still_follows() {
    let harness = Harness::with_rates(&[44_100], |capture| capture.hold(true));
    harness.load(0, A, false);
    harness.settle(|status| status.state == PlayState::Playing);
    harness.capture.allow(40_000);
    assert!(harness.capture.wait_for(40_000, WAIT));
    thread::sleep(Duration::from_millis(50));
    harness.set_next(1, B);
    thread::sleep(Duration::from_millis(50));
    harness.capture.hold(false);
    harness.finished(1);
    let expected: Vec<f32> = decoded(A).into_iter().chain(decoded(B)).collect();
    assert!(same_after(&harness.capture.samples(), &expected, RAMP_44));
    assert_eq!(harness.advanced(), [(0, 1)]);
}

#[test]
fn a_device_lost_near_the_end_of_a_track_carries_on_from_it() {
    let harness = near_the_end_of_a(40_000);
    harness.capture.lose("unplugged");
    harness
        .events
        .wait_for(|event| matches!(event, PlayerEvent::DeviceChanged { .. }));
    harness.capture.hold(false);
    harness.finished(1);
    let expected: Vec<f32> = decoded(A).into_iter().chain(decoded(B)).collect();
    assert!(
        same_after(&harness.capture.samples(), &expected, RAMP_44),
        "nothing lost or repeated"
    );
    assert_eq!(harness.advanced(), [(0, 1)]);
}

/// The largest step between a channel's neighbouring samples in interleaved stereo.
fn biggest_step(samples: &[f32]) -> f32 {
    samples
        .windows(4)
        .step_by(2)
        .map(|pair| (pair[2] - pair[0]).abs())
        .fold(0.0, f32::max)
}

#[test]
fn set_gain_ramps_the_playing_track_to_its_new_level() {
    let harness = Harness::with_rates(&[44_100], |capture| capture.hold(true));
    harness.load(0, A, false);
    harness.settle(|status| status.state == PlayState::Playing);
    harness.send(PlayerCommand::SetGain {
        entry: harness.entries[0],
        gain: 0.5,
    });
    // Another entry's gain changes nothing here.
    harness.send(PlayerCommand::SetGain {
        entry: harness.entries[5],
        gain: 0.1,
    });
    harness.settle(|_| true);
    harness.capture.hold(false);
    harness.finished(0);
    let played = harness.capture.samples();
    let source = decoded(A);
    assert_eq!(played.len(), source.len());
    // What was decoded before is as it was; the last half second is at the new level.
    let early = RAMP_44 * 2..4_410 * 2;
    assert!(
        played[early.clone()]
            .iter()
            .zip(&source[early])
            .all(|(a, b)| a.to_bits() == b.to_bits()),
        "already decoded"
    );
    let late = 22_050 * 2;
    assert!(
        played[late..]
            .iter()
            .zip(&source[late..])
            .all(|(a, b)| (a - b * 0.5).abs() < 1e-6),
        "at the new gain"
    );
    assert!(
        biggest_step(&played) <= biggest_step(&source) + 1e-3,
        "no jump"
    );
}

#[test]
fn set_gain_for_the_next_track_applies_from_its_start() {
    let harness = Harness::with_rates(&[44_100], |_| {});
    harness.load(0, A, false);
    harness.set_next(1, B);
    harness.send(PlayerCommand::SetGain {
        entry: harness.entries[1],
        gain: 0.25,
    });
    harness.finished(1);
    let first = decoded(A);
    let expected: Vec<f32> = first
        .iter()
        .copied()
        .chain(decoded(B).into_iter().map(|sample| sample * 0.25))
        .collect();
    let played = harness.capture.samples();
    assert!(
        same_after(&played[..first.len()], &first, RAMP_44),
        "a as it was"
    );
    assert!(
        played.len() == expected.len()
            && played[first.len()..]
                .iter()
                .zip(&expected[first.len()..])
                .all(|(a, b)| (a - b).abs() < 1e-6),
        "b at its new gain from its first sample"
    );
}
