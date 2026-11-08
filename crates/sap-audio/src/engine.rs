// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The audio engine thread (DESIGN.md §4.3, §4.4): decodes the loaded track, maps its channels
//! and resamples it to the device's format, and keeps the device's ring about 200 ms full. The
//! device callback applies the volume, so volume changes are heard at once. The device plays at
//! the track's sample rate when it can, so a track is resampled only when the device can't play
//! its rate.
//!
//! It takes [`PlayerCommand`]s through a [`PlayerHandle`], reports [`PlayerEvent`]s to a sink,
//! and publishes a [`PlayerStatus`] the handle reads. A lost device is reopened with backoff,
//! and playback carries on from where it was heard.

use std::io;
use std::ops::RangeInclusive;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use sap_core::model::Locator;
use sap_core::ports::StreamOpener;
use sap_core::queue::EntryId;
use sap_core::status::{PlayState, PlayerStatus};

use crate::clock::{PlaybackClock, frames_to_time, time_to_frames};
use crate::decode::{AudioFormat, DecodeError, TrackDecoder};
use crate::dsp::{ChannelMapper, ResampleError, Resampler, volume_gain};
use crate::output::{
    DeviceFormat, Feeder, OutputBackend, OutputError, OutputStream, rate_for, ring,
};

#[cfg(test)]
mod tests;

/// How much audio the engine keeps ahead of the device.
const AHEAD: Duration = Duration::from_millis(200);

/// The ring's size: room to keep [`AHEAD`] full with a block to spare.
const RING: Duration = Duration::from_millis(400);

/// How often the engine wakes while audio is moving, and while it isn't.
const BUSY_WAIT: Duration = Duration::from_millis(5);
const IDLE_WAIT: Duration = Duration::from_millis(50);

/// The first and longest waits between attempts to reopen a lost device.
const FIRST_RETRY: Duration = Duration::from_millis(100);
const LAST_RETRY: Duration = Duration::from_secs(5);

/// Commands for the engine.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayerCommand {
    /// Plays `locator` as queue entry `entry`, from `start_at`, or holds it paused there.
    /// `gain` (linear, 1.0 for none) is applied to the track, for ReplayGain.
    Load {
        /// The queue entry, reported back in events.
        entry: EntryId,
        /// The track.
        locator: Locator,
        /// The track's gain.
        gain: f32,
        /// Where to start.
        start_at: Duration,
        /// Hold it paused instead of playing.
        paused: bool,
    },
    /// Resumes a paused track.
    Play,
    /// Pauses, fading out.
    Pause,
    /// Pauses or resumes.
    Toggle,
    /// Stops and unloads the track.
    Stop,
    /// Moves to a position in the track.
    Seek(Duration),
    /// Sets the volume, 0 to 100 %.
    SetVolume(u8),
    /// Mutes or unmutes, keeping the volume.
    SetMute(bool),
    /// Plays through another device (`None` for the default).
    SetDevice(Option<String>),
}

/// What the engine reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayerEvent {
    /// A track was loaded, playing or paused.
    Started {
        /// Its queue entry.
        entry: EntryId,
        /// Its length, if its format records it.
        duration: Option<Duration>,
    },
    /// Playback paused.
    Paused,
    /// Playback resumed.
    Resumed,
    /// Playback stopped on request.
    Stopped,
    /// The track played to its end.
    Finished(EntryId),
    /// The track couldn't be played, or stopped partway; nothing more of it plays.
    Error {
        /// Its queue entry.
        entry: EntryId,
        /// Why.
        message: String,
    },
    /// The device stopped working; the engine is retrying.
    DeviceLost {
        /// Why.
        reason: String,
    },
    /// A device was opened: at a [`PlayerCommand::SetDevice`], or again after it was lost.
    DeviceChanged {
        /// Its description.
        name: String,
    },
}

/// Receives the engine's events, on the engine's thread.
pub type EventSink = Arc<dyn Fn(PlayerEvent) + Send + Sync>;

/// How to start the engine.
pub struct EngineOptions {
    /// Opens the device.
    pub backend: Box<dyn OutputBackend>,
    /// The device's id or name, or `None` for the default.
    pub device: Option<String>,
    /// Opens tracks.
    pub opener: Arc<dyn StreamOpener>,
    /// The starting volume, 0 to 100 %.
    pub volume: u8,
    /// Whether it starts muted.
    pub muted: bool,
}

/// Why the engine didn't start.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    /// The device couldn't be opened.
    #[error("couldn't open the audio device")]
    Output(#[from] OutputError),
    /// The thread couldn't be started.
    #[error("couldn't start the audio engine")]
    Thread(#[from] io::Error),
}

/// The engine has stopped, so it takes no more commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the audio engine has stopped")]
pub struct Stopped;

enum Message {
    Command(PlayerCommand),
    Quit,
}

/// Sends commands to the engine and reads its status. Cheap to clone.
#[derive(Clone)]
pub struct PlayerHandle {
    sender: Sender<Message>,
    status: Arc<Mutex<PlayerStatus>>,
}

impl std::fmt::Debug for PlayerHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlayerHandle").finish_non_exhaustive()
    }
}

impl PlayerHandle {
    /// Sends `command`.
    ///
    /// # Errors
    ///
    /// [`Stopped`] once the engine has stopped.
    pub fn send(&self, command: PlayerCommand) -> Result<(), Stopped> {
        self.sender
            .send(Message::Command(command))
            .map_err(|_| Stopped)
    }

    /// The player's status now, with the position as heard.
    #[must_use]
    pub fn status(&self) -> PlayerStatus {
        self.status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// The engine thread. Dropping it stops playback and joins the thread.
pub struct AudioEngine {
    handle: PlayerHandle,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for AudioEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioEngine").finish_non_exhaustive()
    }
}

impl AudioEngine {
    /// Starts the engine and opens the device, sending events to `sink`.
    ///
    /// # Errors
    ///
    /// The device can't be opened (a fatal startup error), or the thread can't start.
    pub fn spawn(options: EngineOptions, sink: EventSink) -> Result<Self, StartError> {
        let (sender, receiver) = mpsc::channel();
        let status = Arc::new(Mutex::new(PlayerStatus {
            volume: options.volume.min(100),
            muted: options.muted,
            ..PlayerStatus::default()
        }));
        let handle = PlayerHandle {
            sender,
            status: Arc::clone(&status),
        };
        let (opened, open_result) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("sap-audio".to_owned())
            .spawn(move || {
                // The device is opened here: a cpal stream stays on the thread that made it.
                let mut worker = Worker::new(options, sink, status);
                let result = worker.open_output(None);
                let started = result.is_ok();
                let _ = opened.send(result);
                if started {
                    worker.run(&receiver);
                }
            })?;
        let result = open_result
            .recv()
            .unwrap_or_else(|_| Err(OutputError::HostUnavailable("the audio engine".to_owned())));
        if let Err(error) = result {
            let _ = thread.join();
            return Err(error.into());
        }
        Ok(Self {
            handle,
            thread: Some(thread),
        })
    }

    /// A handle for sending commands and reading the status.
    #[must_use]
    pub fn handle(&self) -> PlayerHandle {
        self.handle.clone()
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        let _ = self.handle.sender.send(Message::Quit);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("the audio engine panicked");
        }
    }
}

/// An open device and the engine's end of its ring.
struct Output {
    stream: Box<dyn OutputStream>,
    feeder: Feeder,
    /// The rates it can play, and the one it plays unless asked.
    rates: Vec<RangeInclusive<u32>>,
    default_rate: u32,
}

/// The loaded track and its way to the device.
struct Current {
    entry: EntryId,
    decoder: TrackDecoder,
    mapper: ChannelMapper,
    resampler: Resampler,
    gain: f32,
    /// Device-format samples not yet in the ring, from `pushed`.
    pending: Vec<f32>,
    pushed: usize,
    /// Mapped samples on their way to the resampler.
    mapped: Vec<f32>,
    /// Everything is decoded (or failed), and flushed into `pending`.
    drained: bool,
    /// An error ended it, so it doesn't finish.
    failed: bool,
    duration: Option<Duration>,
}

impl Current {
    /// Rebuilds the mapper and resampler for `from` decoded audio to `to` at the device,
    /// flushing what the old resampler holds.
    fn prepare(&mut self, from: AudioFormat, to: DeviceFormat) -> Result<(), ResampleError> {
        if self.mapper.from_channels() != from.channels || self.mapper.to_channels() != to.channels
        {
            self.mapper = ChannelMapper::new(from.channels, to.channels);
        }
        if self.resampler.from_rate() != from.sample_rate
            || self.resampler.to_rate() != to.sample_rate
            || self.resampler.channels() != to.channels
        {
            self.resampler.flush(&mut self.pending)?;
            self.resampler = Resampler::new(from.sample_rate, to.sample_rate, to.channels)?;
        }
        Ok(())
    }
}

struct Worker {
    backend: Box<dyn OutputBackend>,
    device: Option<String>,
    opener: Arc<dyn StreamOpener>,
    sink: EventSink,
    status: Arc<Mutex<PlayerStatus>>,
    output: Option<Output>,
    /// The device's format, kept while it's lost.
    format: DeviceFormat,
    /// When to try reopening a lost device, and the wait after that.
    retry: Option<(Instant, Duration)>,
    current: Option<Current>,
    /// What's heard, from the frames the device has taken.
    clock: PlaybackClock,
    state: PlayState,
    volume: u8,
    muted: bool,
    /// After a stop, the ring is cleared once the fade-out is done.
    clear_when_silent: bool,
}

impl Worker {
    fn new(options: EngineOptions, sink: EventSink, status: Arc<Mutex<PlayerStatus>>) -> Self {
        Self {
            backend: options.backend,
            device: options.device,
            opener: options.opener,
            sink,
            status,
            output: None,
            format: DeviceFormat {
                sample_rate: 48_000,
                channels: 2,
            },
            retry: None,
            current: None,
            clock: PlaybackClock::new(),
            state: PlayState::Stopped,
            volume: options.volume.min(100),
            muted: options.muted,
            clear_when_silent: false,
        }
    }

    fn emit(&self, event: PlayerEvent) {
        (self.sink)(event);
    }

    fn run(&mut self, receiver: &Receiver<Message>) {
        loop {
            let wait = if self.output.is_none() || self.state == PlayState::Playing {
                BUSY_WAIT
            } else {
                IDLE_WAIT
            };
            match receiver.recv_timeout(wait) {
                Ok(Message::Command(command)) => {
                    self.handle(command);
                    // Take every command waiting before doing anything slow.
                    while let Ok(message) = receiver.try_recv() {
                        match message {
                            Message::Command(command) => self.handle(command),
                            Message::Quit => return,
                        }
                    }
                }
                Ok(Message::Quit) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.watch_device();
            self.fill();
            self.finish();
            self.publish();
        }
    }

    fn handle(&mut self, command: PlayerCommand) {
        match command {
            PlayerCommand::Load {
                entry,
                locator,
                gain,
                start_at,
                paused,
            } => self.load(entry, &locator, gain, start_at, paused),
            PlayerCommand::Play => self.resume(),
            PlayerCommand::Pause => self.pause(),
            PlayerCommand::Toggle => match self.state {
                PlayState::Playing => self.pause(),
                PlayState::Paused => self.resume(),
                PlayState::Stopped => {}
            },
            PlayerCommand::Stop => self.stop(),
            PlayerCommand::Seek(to) => self.seek(to),
            PlayerCommand::SetVolume(volume) => {
                self.volume = volume.min(100);
                self.apply_gain();
            }
            PlayerCommand::SetMute(muted) => {
                self.muted = muted;
                self.apply_gain();
            }
            PlayerCommand::SetDevice(device) => {
                self.device = device;
                self.lose_output(None);
                self.retry = Some((Instant::now(), FIRST_RETRY));
                self.watch_device();
            }
        }
        self.publish();
    }

    fn gain(&self) -> f32 {
        if self.muted {
            0.0
        } else {
            volume_gain(self.volume)
        }
    }

    fn apply_gain(&self) {
        if let Some(output) = &self.output {
            output.feeder.set_gain(self.gain());
        }
    }

    fn load(
        &mut self,
        entry: EntryId,
        locator: &Locator,
        gain: f32,
        start_at: Duration,
        paused: bool,
    ) {
        self.unload();
        self.clear_when_silent = false;
        if let Some(output) = &self.output {
            output.feeder.clear();
        }
        let mut decoder = match TrackDecoder::open(self.opener.as_ref(), locator) {
            Ok(decoder) => decoder,
            Err(error) => {
                self.state = PlayState::Stopped;
                self.emit(track_error(entry, &error));
                return;
            }
        };
        let format = decoder.format();
        self.match_rate(format.sample_rate);
        let duration = decoder
            .frames()
            .map(|frames| frames_to_time(frames, format.sample_rate));
        let mut base = Duration::ZERO;
        if !start_at.is_zero() {
            match decoder.seek(time_to_frames(start_at, format.sample_rate)) {
                Ok(frame) => base = frames_to_time(frame, format.sample_rate),
                Err(DecodeError::NotSeekable) => {}
                Err(error) => {
                    self.state = PlayState::Stopped;
                    self.emit(track_error(entry, &error));
                    return;
                }
            }
        }
        let resampler = match Resampler::new(
            format.sample_rate,
            self.format.sample_rate,
            self.format.channels,
        ) {
            Ok(resampler) => resampler,
            Err(error) => {
                self.state = PlayState::Stopped;
                self.emit(PlayerEvent::Error {
                    entry,
                    message: error.to_string(),
                });
                return;
            }
        };
        self.current = Some(Current {
            entry,
            decoder,
            mapper: ChannelMapper::new(format.channels, self.format.channels),
            resampler,
            gain,
            pending: Vec::new(),
            pushed: 0,
            mapped: Vec::new(),
            drained: false,
            failed: false,
            duration,
        });
        self.clock
            .restart(self.next_frame(), self.format.sample_rate, entry, base);
        if let Some(output) = &self.output {
            if paused {
                output.feeder.pause_now();
            } else {
                output.feeder.set_paused(false);
                output.feeder.fade_in();
            }
        }
        self.state = if paused {
            PlayState::Paused
        } else {
            PlayState::Playing
        };
        self.emit(PlayerEvent::Started { entry, duration });
    }

    fn resume(&mut self) {
        if self.state != PlayState::Paused {
            return;
        }
        if let Some(output) = &self.output {
            output.feeder.set_paused(false);
        }
        self.state = PlayState::Playing;
        self.emit(PlayerEvent::Resumed);
    }

    fn pause(&mut self) {
        if self.state != PlayState::Playing {
            return;
        }
        if let Some(output) = &self.output {
            output.feeder.set_paused(true);
        }
        self.state = PlayState::Paused;
        self.emit(PlayerEvent::Paused);
    }

    fn stop(&mut self) {
        if self.current.is_none() && self.state == PlayState::Stopped {
            return;
        }
        self.unload();
        if let Some(output) = &self.output {
            // Fade out, then drop what's left.
            output.feeder.set_paused(true);
            self.clear_when_silent = true;
        }
        self.state = PlayState::Stopped;
        self.emit(PlayerEvent::Stopped);
    }

    fn seek(&mut self, to: Duration) {
        let Some(current) = &mut self.current else {
            return;
        };
        let rate = current.decoder.format().sample_rate;
        let frame = match current.decoder.seek(time_to_frames(to, rate)) {
            Ok(frame) => frame,
            Err(DecodeError::NotSeekable) => {
                tracing::debug!("the track can't seek");
                return;
            }
            Err(error) => {
                let event = track_error(current.entry, &error);
                self.unload();
                self.state = PlayState::Stopped;
                self.emit(event);
                return;
            }
        };
        current.resampler.reset();
        current.pending.clear();
        current.pushed = 0;
        current.drained = false;
        let entry = current.entry;
        if let Some(output) = &self.output {
            output.feeder.clear();
            output.feeder.fade_in();
        }
        self.clock.restart(
            self.next_frame(),
            self.format.sample_rate,
            entry,
            frames_to_time(frame, rate),
        );
    }

    /// Drops the loaded track: nothing is heard.
    fn unload(&mut self) {
        self.current = None;
        self.clock.clear();
    }

    /// Frames the device has taken from the ring.
    fn taken(&self) -> u64 {
        self.output
            .as_ref()
            .map_or(0, |output| output.feeder.frames_taken())
    }

    /// The ring index the next frame pushed will have, once what's waiting has been pushed.
    fn next_frame(&self) -> u64 {
        let waiting = self.current.as_ref().map_or(0, |current| {
            (current.pending.len() - current.pushed) / usize::from(self.format.channels.max(1))
        });
        self.output
            .as_ref()
            .map_or(0, |output| output.feeder.frames_pushed())
            + waiting as u64
    }

    /// The position heard.
    fn position(&self) -> Duration {
        self.clock
            .heard(self.taken())
            .map_or(Duration::ZERO, |heard| heard.position)
    }

    /// Reopens the device at `rate`, a track's, if it can play that and isn't already, or at
    /// its default rate if it can't and isn't. Nothing is loaded, so nothing carries on.
    fn match_rate(&mut self, rate: u32) {
        let Some(output) = &self.output else {
            // Reopening a lost device asks for the loaded track's rate.
            return;
        };
        if rate_for(&output.rates, output.default_rate, Some(rate)) == self.format.sample_rate {
            return;
        }
        self.output = None;
        match self.open_output(Some(rate)) {
            Ok(_) => tracing::debug!(
                rate = self.format.sample_rate,
                "reopened at the track's rate"
            ),
            Err(error) => {
                let reason = error.to_string();
                tracing::warn!(%reason, "lost the audio device");
                self.emit(PlayerEvent::DeviceLost { reason });
                self.retry = Some((Instant::now() + FIRST_RETRY, FIRST_RETRY));
            }
        }
    }

    /// The loaded track's sample rate.
    fn track_rate(&self) -> Option<u32> {
        self.current
            .as_ref()
            .map(|current| current.decoder.format().sample_rate)
    }

    /// Opens the device, at `rate` if it can play it, and starts its stream, then carries on
    /// with the loaded track from where it was heard, in the new device's format. Returns the
    /// device's name.
    fn open_output(&mut self, rate: Option<u32>) -> Result<String, OutputError> {
        let resume_at = self.position();
        let device = self.backend.open(self.device.as_deref(), rate)?;
        let format = device.format();
        let name = device.name().to_owned();
        let (rates, default_rate) = (device.rates(), device.default_rate());
        let frames =
            usize::try_from(time_to_frames(RING, format.sample_rate)).unwrap_or(usize::MAX);
        let (feeder, renderer) = ring(format, frames);
        feeder.set_gain(self.gain());
        if self.state != PlayState::Playing {
            feeder.pause_now();
        }
        let stream = device.start(renderer)?;
        self.output = Some(Output {
            stream,
            feeder,
            rates,
            default_rate,
        });
        self.format = format;
        self.retry = None;
        if let Some(current) = &mut self.current {
            // What was in the old ring is gone: decode it again from what was heard.
            let from = current.decoder.format();
            let position = match current
                .decoder
                .seek(time_to_frames(resume_at, from.sample_rate))
            {
                Ok(frame) => frames_to_time(frame, from.sample_rate),
                // An unseekable stream carries on from where decoding was.
                Err(_) => resume_at,
            };
            self.clock
                .restart(0, format.sample_rate, current.entry, position);
            current.resampler.reset();
            // The device may play another rate or channel count now.
            let prepared = current.prepare(from, format);
            current.pending.clear();
            current.pushed = 0;
            current.drained = false;
            if let Err(error) = prepared {
                let entry = current.entry;
                self.unload();
                self.state = PlayState::Stopped;
                self.emit(PlayerEvent::Error {
                    entry,
                    message: error.to_string(),
                });
            }
        }
        tracing::info!(device = %name, rate = format.sample_rate, "audio device ready");
        Ok(name)
    }

    /// Drops the device, keeping where playback was, and reports why if it failed.
    fn lose_output(&mut self, reason: Option<String>) {
        if self.output.is_none() {
            return;
        }
        // Hold the position where it was heard while there's no device, which takes no frames.
        if let Some(heard) = self.clock.heard(self.taken()) {
            self.clock
                .restart(0, self.format.sample_rate, heard.entry, heard.position);
        }
        self.output = None;
        if let Some(reason) = reason {
            tracing::warn!(%reason, "lost the audio device");
            self.emit(PlayerEvent::DeviceLost { reason });
        }
    }

    /// Notices a failed stream, and reopens a lost device when it's time to try again.
    fn watch_device(&mut self) {
        if let Some(output) = &self.output {
            if let Some(reason) = output.stream.failure() {
                self.lose_output(Some(reason));
                self.retry = Some((Instant::now() + FIRST_RETRY, FIRST_RETRY));
            }
            return;
        }
        let Some((when, wait)) = self.retry else {
            return;
        };
        if Instant::now() < when {
            return;
        }
        match self.open_output(self.track_rate()) {
            Ok(name) => self.emit(PlayerEvent::DeviceChanged { name }),
            Err(error) => {
                tracing::debug!(%error, "the audio device is still unavailable");
                let wait = (wait * 2).min(LAST_RETRY);
                self.retry = Some((Instant::now() + wait, wait));
            }
        }
    }

    /// Decodes and pushes until the ring holds [`AHEAD`] or the track is all in.
    fn fill(&mut self) {
        let (Some(output), Some(current)) = (&mut self.output, &mut self.current) else {
            return;
        };
        let format = self.format;
        let ahead =
            usize::try_from(time_to_frames(AHEAD, format.sample_rate)).unwrap_or(usize::MAX);
        loop {
            if current.pushed < current.pending.len() {
                current.pushed += output.feeder.push(&current.pending[current.pushed..]);
                if current.pushed < current.pending.len() {
                    return;
                }
                current.pending.clear();
                current.pushed = 0;
            }
            if current.drained || output.feeder.buffered_frames() >= ahead {
                return;
            }
            let result = match current.decoder.next_block() {
                Ok(Some(block)) => {
                    let (from, samples) = (block.format, block.samples);
                    current.mapped.clear();
                    if current.mapper.from_channels() == from.channels
                        && current.resampler.from_rate() == from.sample_rate
                    {
                        current.mapper.map(samples, &mut current.mapped);
                        Ok(())
                    } else {
                        // A chained stream changed format: copy before rebuilding.
                        let samples = samples.to_vec();
                        current.prepare(from, format).map(|()| {
                            current.mapper.map(&samples, &mut current.mapped);
                        })
                    }
                    .and_then(|()| {
                        let start = current.pending.len();
                        current
                            .resampler
                            .process(&current.mapped, &mut current.pending)?;
                        apply_track_gain(&mut current.pending[start..], current.gain);
                        Ok(())
                    })
                    .map_err(|error| error.to_string())
                }
                Ok(None) => {
                    let start = current.pending.len();
                    let flushed = current.resampler.flush(&mut current.pending);
                    apply_track_gain(&mut current.pending[start..], current.gain);
                    current.drained = true;
                    flushed.map_err(|error| error.to_string())
                }
                Err(error) => Err(describe(&error)),
            };
            if let Err(message) = result {
                current.drained = true;
                current.failed = true;
                (self.sink)(PlayerEvent::Error {
                    entry: current.entry,
                    message,
                });
            }
        }
    }

    /// Reports a track that has played out, and clears a stopped ring once it's silent.
    fn finish(&mut self) {
        let Some(output) = &self.output else {
            return;
        };
        if self.clear_when_silent && output.feeder.is_silent() {
            output.feeder.clear();
            self.clear_when_silent = false;
        }
        let Some(current) = &self.current else {
            return;
        };
        let done = current.drained
            && current.pushed >= current.pending.len()
            && output.feeder.buffered_frames() == 0;
        if !done {
            return;
        }
        let (entry, failed) = (current.entry, current.failed);
        self.unload();
        self.state = PlayState::Stopped;
        if !failed {
            self.emit(PlayerEvent::Finished(entry));
        }
    }

    fn publish(&self) {
        let status = PlayerStatus {
            state: self.state,
            entry: self.clock.heard(self.taken()).map(|heard| heard.entry),
            position: self.position(),
            duration: self.current.as_ref().and_then(|current| current.duration),
            volume: self.volume,
            muted: self.muted,
        };
        *self.status.lock().unwrap_or_else(PoisonError::into_inner) = status;
    }
}

fn apply_track_gain(samples: &mut [f32], gain: f32) {
    if (gain - 1.0).abs() > f32::EPSILON {
        for sample in samples {
            *sample *= gain;
        }
    }
}

/// A decode error with its cause, for a message.
fn describe(error: &DecodeError) -> String {
    match std::error::Error::source(error) {
        Some(source) => format!("{error}: {source}"),
        None => error.to_string(),
    }
}

fn track_error(entry: EntryId, error: &DecodeError) -> PlayerEvent {
    PlayerEvent::Error {
        entry,
        message: describe(error),
    }
}
