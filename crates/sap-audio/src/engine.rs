// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The audio engine thread (DESIGN.md §4.3, §4.4, §4.6): decodes the loaded track, maps its
//! channels and resamples it to the device's format, and keeps the device's ring about 200 ms
//! full. The device callback applies the volume, so volume changes are heard at once. The device
//! plays at the track's sample rate when it can, so a track is resampled only when the device
//! can't play its rate.
//!
//! Gapless playback: the next track ([`PlayerCommand::SetNext`]) is opened on a helper thread,
//! and when the current one has been decoded, its audio follows in the same ring. A
//! [`PlaybackClock`] mark at its first frame makes [`PlayerEvent::Advanced`] fire when it's
//! heard. When the device would be reopened for the next track's rate, the current track plays
//! out first.
//!
//! It takes [`PlayerCommand`]s through a [`PlayerHandle`], reports [`PlayerEvent`]s to a sink,
//! and publishes a [`PlayerStatus`] the handle reads. A lost device is reopened with backoff,
//! and playback carries on from where it was heard.

use std::io;
use std::ops::RangeInclusive;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use sap_core::model::Locator;
use sap_core::ports::StreamOpener;
use sap_core::queue::EntryId;
use sap_core::status::{PlayState, PlayerStatus};

use crate::clock::{PlaybackClock, frames_to_time, time_to_frames};
use crate::decode::{AudioFormat, DecodeError, TrackDecoder};
use crate::dsp::{ChannelMapper, Gain, ResampleError, Resampler, volume_gain};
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
    /// Changes the gain of queue entry `entry` (linear, 1.0 for none), for ReplayGain: ramped
    /// over 20 ms if it's the track being decoded (heard within what's already decoded), from its
    /// start if it's the next track. Ignored for any other entry.
    SetGain {
        /// The queue entry.
        entry: EntryId,
        /// Its new gain.
        gain: f32,
    },
    /// Sets the volume, 0 to 100 %.
    SetVolume(u8),
    /// Mutes or unmutes, keeping the volume.
    SetMute(bool),
    /// Plays through another device (`None` for the default).
    SetDevice(Option<String>),
    /// The track to play after the current one without a gap, or none: the current one then
    /// finishes. Can be sent at any time before the current track has played out; a different
    /// one replaces it, even once it has started to follow on, until it's heard.
    SetNext(Option<NextTrack>),
}

/// The track to play next ([`PlayerCommand::SetNext`]).
#[derive(Debug, Clone, PartialEq)]
pub struct NextTrack {
    /// The queue entry, reported back in events.
    pub entry: EntryId,
    /// The track.
    pub locator: Locator,
    /// The track's gain (linear, 1.0 for none).
    pub gain: f32,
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
    /// The next track is being heard: it followed `from` without a gap, or after the device
    /// was reopened at its rate.
    Advanced {
        /// The track that ended.
        from: EntryId,
        /// The track now playing.
        to: EntryId,
        /// Its length, if its format records it.
        duration: Option<Duration>,
    },
    /// The track played to its end, with nothing set to follow it.
    Finished(EntryId),
    /// A track couldn't be opened (by a load or as the next track), or stopped partway. One
    /// that stopped partway still ends as usual, with [`PlayerEvent::Advanced`] or
    /// [`PlayerEvent::Finished`] once what was decoded has played.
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
    /// The device a [`PlayerCommand::SetDevice`] asked for wouldn't open; the one before it is
    /// used again.
    DeviceRefused {
        /// The device asked for (`None` for the default).
        device: Option<String>,
        /// The device used again (`None` for the default).
        kept: Option<String>,
        /// Why.
        reason: String,
    },
    /// The volume or mute was set ([`PlayerCommand::SetVolume`], [`PlayerCommand::SetMute`]),
    /// once the status has it: what shows the volume can follow at once.
    VolumeChanged {
        /// 0 to 100 %.
        volume: u8,
        /// Whether it's muted.
        muted: bool,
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

/// A track opened for decoding.
struct Track {
    entry: EntryId,
    locator: Locator,
    /// Its ReplayGain, ramped to a new one.
    gain: Gain,
    decoder: TrackDecoder,
    duration: Option<Duration>,
}

impl Track {
    /// Opens `locator` as queue entry `entry`, to play with `gain`.
    fn open(
        opener: &dyn StreamOpener,
        entry: EntryId,
        locator: Locator,
        gain: f32,
    ) -> Result<Self, DecodeError> {
        let decoder = TrackDecoder::open(opener, &locator)?;
        let rate = decoder.format().sample_rate;
        let duration = decoder.frames().map(|frames| frames_to_time(frames, rate));
        Ok(Self {
            entry,
            locator,
            gain: Gain::new(gain, rate),
            decoder,
            duration,
        })
    }

    /// What it takes to open it again.
    fn reopen(&self) -> NextTrack {
        NextTrack {
            entry: self.entry,
            locator: self.locator.clone(),
            gain: self.gain.target(),
        }
    }
}

/// The next track: opening on a helper thread, or open.
struct Next {
    entry: EntryId,
    /// Its gain: the one it was sent with, or a [`PlayerCommand::SetGain`] since.
    gain: f32,
    opening: Opening,
}

enum Opening {
    Waiting(Receiver<Result<Box<Track>, DecodeError>>),
    Ready(Box<Track>),
}

impl Next {
    /// Starts opening `next` on a helper thread, so a slow source doesn't hold up the engine.
    fn open(next: NextTrack, opener: &Arc<dyn StreamOpener>) -> Self {
        let (sender, receiver) = mpsc::channel();
        let opener = Arc::clone(opener);
        let (entry, gain) = (next.entry, next.gain);
        let spawned = thread::Builder::new()
            .name("sap-audio-open".to_owned())
            .spawn(move || {
                let track = Track::open(opener.as_ref(), next.entry, next.locator, next.gain);
                let _ = sender.send(track.map(Box::new));
            });
        if let Err(error) = spawned {
            // The sender went with the closure, so the track reports that it couldn't open.
            tracing::warn!(%error, "couldn't start opening the next track");
        }
        Self {
            entry,
            gain,
            opening: Opening::Waiting(receiver),
        }
    }
}

/// The track being decoded and its way to the device.
struct Current {
    track: Track,
    mapper: ChannelMapper,
    resampler: Resampler,
    /// Device-format samples not yet in the ring, from `pushed`.
    pending: Vec<f32>,
    pushed: usize,
    /// Mapped samples on their way to the resampler.
    mapped: Vec<f32>,
    /// Everything is decoded (or failed), and flushed into `pending`.
    drained: bool,
}

impl Current {
    /// `track` on its way to a device playing `to`.
    fn new(track: Track, to: DeviceFormat) -> Result<Self, ResampleError> {
        let from = track.decoder.format();
        Ok(Self {
            mapper: ChannelMapper::new(from.channels, to.channels),
            resampler: Resampler::new(from.sample_rate, to.sample_rate, to.channels)?,
            track,
            pending: Vec::new(),
            pushed: 0,
            mapped: Vec::new(),
            drained: false,
        })
    }

    /// Whether audio in `from` goes through the mapper and resampler as they are.
    fn fits(&self, from: AudioFormat) -> bool {
        self.mapper.from_channels() == from.channels
            && self.resampler.from_rate() == from.sample_rate
    }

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

    /// Drops what's on its way, to decode again from a new place (a seek, a new ring) in `to`.
    fn restart(&mut self, to: DeviceFormat) -> Result<(), ResampleError> {
        self.resampler.reset();
        let prepared = self.prepare(self.track.decoder.format(), to);
        self.pending.clear();
        self.pushed = 0;
        self.drained = false;
        prepared
    }

    /// Ends its audio: what the resampler holds goes into `pending`.
    fn drain(&mut self) -> Result<(), ResampleError> {
        self.drained = true;
        self.resampler.flush(&mut self.pending)
    }

    /// Frames in `pending` not yet pushed.
    fn waiting(&self, channels: u16) -> u64 {
        ((self.pending.len() - self.pushed) / usize::from(channels.max(1))) as u64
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
    /// The track still heard after the next one has started to follow it in the ring.
    previous: Option<Track>,
    next: Option<Next>,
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
            previous: None,
            next: None,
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
            self.advance();
            self.finish();
            self.publish();
        }
    }

    fn handle(&mut self, command: PlayerCommand) {
        let volume = matches!(
            command,
            PlayerCommand::SetVolume(_) | PlayerCommand::SetMute(_)
        );
        match command {
            PlayerCommand::Load {
                entry,
                locator,
                gain,
                start_at,
                paused,
            } => self.load(entry, locator, gain, start_at, paused),
            PlayerCommand::SetNext(next) => self.set_next(next),
            PlayerCommand::Play => self.resume(),
            PlayerCommand::Pause => self.pause(),
            PlayerCommand::Toggle => match self.state {
                PlayState::Playing => self.pause(),
                PlayState::Paused => self.resume(),
                PlayState::Stopped => {}
            },
            PlayerCommand::Stop => self.stop(),
            PlayerCommand::Seek(to) => self.seek(to),
            PlayerCommand::SetGain { entry, gain } => self.set_track_gain(entry, gain),
            PlayerCommand::SetVolume(volume) => {
                self.volume = volume.min(100);
                self.apply_gain();
            }
            PlayerCommand::SetMute(muted) => {
                self.muted = muted;
                self.apply_gain();
            }
            PlayerCommand::SetDevice(device) => {
                let before = std::mem::replace(&mut self.device, device);
                self.lose_output(None);
                match self.open_output(self.track_rate()) {
                    Ok(name) => self.emit(PlayerEvent::DeviceChanged { name }),
                    Err(error) => {
                        // Back to the one before, as a lost device comes back.
                        let refused = std::mem::replace(&mut self.device, before);
                        self.emit(PlayerEvent::DeviceRefused {
                            device: refused,
                            kept: self.device.clone(),
                            reason: error.to_string(),
                        });
                        self.retry = Some((Instant::now(), FIRST_RETRY));
                        self.watch_device();
                    }
                }
            }
        }
        self.publish();
        if volume {
            self.emit(PlayerEvent::VolumeChanged {
                volume: self.volume,
                muted: self.muted,
            });
        }
    }

    fn gain(&self) -> f32 {
        if self.muted {
            0.0
        } else {
            volume_gain(self.volume)
        }
    }

    /// A track's new gain: the decoding track's ramps to it; the next track and the heard one
    /// (should it come back) take it as it is.
    fn set_track_gain(&mut self, entry: EntryId, gain: f32) {
        if let Some(current) = &mut self.current
            && current.track.entry == entry
        {
            current.track.gain.set(gain);
        }
        if let Some(previous) = &mut self.previous
            && previous.entry == entry
        {
            previous.gain.set_now(gain);
        }
        if let Some(next) = &mut self.next
            && next.entry == entry
        {
            next.gain = gain;
            if let Opening::Ready(track) = &mut next.opening {
                track.gain.set_now(gain);
            }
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
        locator: Locator,
        gain: f32,
        start_at: Duration,
        paused: bool,
    ) {
        self.unload();
        self.clear_when_silent = false;
        if let Some(output) = &self.output {
            output.feeder.clear();
        }
        let mut track = match Track::open(self.opener.as_ref(), entry, locator, gain) {
            Ok(track) => track,
            Err(error) => {
                self.state = PlayState::Stopped;
                self.emit(track_error(entry, &error));
                return;
            }
        };
        let rate = track.decoder.format().sample_rate;
        self.match_rate(rate);
        let mut position = Duration::ZERO;
        if !start_at.is_zero() {
            match track.decoder.seek(time_to_frames(start_at, rate)) {
                Ok(frame) => position = frames_to_time(frame, rate),
                Err(DecodeError::NotSeekable) => {}
                Err(error) => {
                    self.state = PlayState::Stopped;
                    self.emit(track_error(entry, &error));
                    return;
                }
            }
        }
        let duration = track.duration;
        if !self.make_current(track) {
            self.state = PlayState::Stopped;
            return;
        }
        self.clock
            .restart(self.next_frame(), self.format.sample_rate, entry, position);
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

    /// Makes `track` the one decoded, on its way to the device; false, with an error, if it
    /// can't be.
    fn make_current(&mut self, track: Track) -> bool {
        let entry = track.entry;
        match Current::new(track, self.format) {
            Ok(current) => {
                self.current = Some(current);
                true
            }
            Err(error) => {
                self.emit(PlayerEvent::Error {
                    entry,
                    message: error.to_string(),
                });
                false
            }
        }
    }

    fn set_next(&mut self, next: Option<NextTrack>) {
        self.advance();
        let wanted = next.as_ref().map(|next| next.entry);
        if self.previous.is_some() {
            // The next track is already following the heard one: unless it's another now, the
            // heard track comes back, from where it's heard. A device callback that runs between
            // reading that and clearing the ring is heard again: a period, at most, and only
            // when the next track changes in the last moments of this one.
            if wanted == self.current.as_ref().map(|current| current.track.entry) {
                return;
            }
            let heard = self.clock.heard(self.taken());
            if self.restore_heard().is_some()
                && let Some(heard) = heard
            {
                self.reposition(heard.position, false);
            }
        } else if wanted == self.next.as_ref().map(|next| next.entry) {
            return;
        }
        self.next = next.map(|next| Next::open(next, &self.opener));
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
        if let Some(next) = self.restore_heard() {
            self.next = Some(Next::open(next.reopen(), &self.opener));
        }
        self.reposition(to, true);
    }

    /// Plays the decoded track from `to`, dropping what's in the ring, and fading in if `fade`.
    fn reposition(&mut self, to: Duration, fade: bool) {
        let format = self.format;
        let Some(current) = &mut self.current else {
            return;
        };
        let entry = current.track.entry;
        let rate = current.track.decoder.format().sample_rate;
        let frame = match current.track.decoder.seek(time_to_frames(to, rate)) {
            Ok(frame) => frame,
            Err(DecodeError::NotSeekable) => {
                tracing::debug!("the track can't seek");
                return;
            }
            Err(error) => {
                self.unload();
                self.state = PlayState::Stopped;
                self.emit(track_error(entry, &error));
                return;
            }
        };
        if let Err(error) = current.restart(format) {
            self.fail(entry, &error);
            return;
        }
        if let Some(output) = &self.output {
            output.feeder.clear();
            if fade {
                output.feeder.fade_in();
            }
        }
        self.clock.restart(
            self.next_frame(),
            format.sample_rate,
            entry,
            frames_to_time(frame, rate),
        );
    }

    /// Brings back the heard track when the next one has started to follow it in the ring but
    /// isn't heard yet, so the heard one can be moved, and returns the next one. Not for a heard
    /// track that can't seek: the next one carries on.
    fn restore_heard(&mut self) -> Option<Track> {
        self.advance();
        if !self
            .previous
            .as_ref()
            .is_some_and(|previous| previous.decoder.is_seekable())
        {
            return None;
        }
        let previous = self.previous.take()?;
        let current = self.current.as_mut()?;
        current.drained = false;
        Some(std::mem::replace(&mut current.track, previous))
    }

    /// Unloads after the decoded track can't go on.
    fn fail(&mut self, entry: EntryId, error: &ResampleError) {
        self.unload();
        self.state = PlayState::Stopped;
        self.emit(PlayerEvent::Error {
            entry,
            message: error.to_string(),
        });
    }

    /// Drops the loaded tracks: nothing is heard.
    fn unload(&mut self) {
        self.current = None;
        self.previous = None;
        self.next = None;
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
        let waiting = self
            .current
            .as_ref()
            .map_or(0, |current| current.waiting(self.format.channels));
        self.output
            .as_ref()
            .map_or(0, |output| output.feeder.frames_pushed())
            + waiting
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
        if !self.needs_reopen(rate) {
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

    /// Whether the device would be reopened at another rate for a track at `rate`. A lost device
    /// is reopened at the loaded track's rate anyway.
    fn needs_reopen(&self, rate: u32) -> bool {
        self.output.as_ref().is_some_and(|output| {
            rate_for(&output.rates, output.default_rate, Some(rate)) != self.format.sample_rate
        })
    }

    /// The loaded track's sample rate.
    fn track_rate(&self) -> Option<u32> {
        self.current
            .as_ref()
            .map(|current| current.track.decoder.format().sample_rate)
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
            let rate = current.track.decoder.format().sample_rate;
            let position = match current.track.decoder.seek(time_to_frames(resume_at, rate)) {
                Ok(frame) => frames_to_time(frame, rate),
                // An unseekable stream carries on from where decoding was.
                Err(_) => resume_at,
            };
            let entry = current.track.entry;
            self.clock.restart(0, format.sample_rate, entry, position);
            // The device may play another rate or channel count now.
            if let Err(error) = current.restart(format) {
                self.fail(entry, &error);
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
        // The next track is decoded again after the heard one when the device is back.
        if let Some(next) = self.restore_heard() {
            self.next = Some(Next::open(next.reopen(), &self.opener));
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

    /// Takes the next track if it has opened, or reports that it couldn't be.
    fn poll_next(&mut self) {
        let Some(next) = &mut self.next else {
            return;
        };
        let Opening::Waiting(receiver) = &next.opening else {
            return;
        };
        let message = match receiver.try_recv() {
            Ok(Ok(mut track)) => {
                // Opened with the gain it was sent with: a `SetGain` may have come since.
                track.gain.set_now(next.gain);
                next.opening = Opening::Ready(track);
                return;
            }
            Err(TryRecvError::Empty) => return,
            Ok(Err(error)) => describe(&error),
            Err(TryRecvError::Disconnected) => "couldn't open the track".to_owned(),
        };
        let entry = next.entry;
        self.next = None;
        self.emit(PlayerEvent::Error { entry, message });
    }

    /// Decodes and pushes until the ring holds [`AHEAD`], the next track following on when the
    /// current one is all decoded.
    fn fill(&mut self) {
        self.poll_next();
        let ahead =
            usize::try_from(time_to_frames(AHEAD, self.format.sample_rate)).unwrap_or(usize::MAX);
        loop {
            let (Some(output), Some(current)) = (&mut self.output, &mut self.current) else {
                return;
            };
            if current.pushed < current.pending.len() {
                current.pushed += output.feeder.push(&current.pending[current.pushed..]);
                if current.pushed < current.pending.len() {
                    return;
                }
                current.pending.clear();
                current.pushed = 0;
            }
            if output.feeder.buffered_frames() >= ahead {
                return;
            }
            if current.drained {
                // Decoded to its end before the next track was ready: it can still follow on.
                if !self.join_next() {
                    return;
                }
            } else {
                self.decode();
            }
        }
    }

    /// Decodes a block of the current track into `pending`. At its end, the next track follows
    /// on if it can; otherwise it's drained.
    fn decode(&mut self) {
        let format = self.format;
        let Some(current) = &mut self.current else {
            return;
        };
        let result = match current.track.decoder.next_block() {
            Ok(Some(block)) => {
                let (from, samples) = (block.format, block.samples);
                current.mapped.clear();
                // Field by field: the block borrows the decoder.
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
                    let channels = usize::from(current.mapper.to_channels());
                    current.track.gain.apply(&mut current.mapped, channels);
                    current
                        .resampler
                        .process(&current.mapped, &mut current.pending)
                })
                .map_err(|error| error.to_string())
            }
            Ok(None) => {
                if !self.join_next() {
                    self.drain();
                }
                return;
            }
            Err(error) => Err(describe(&error)),
        };
        if let Err(message) = result {
            // It ends here, as if it had played to its end.
            let entry = current.track.entry;
            self.emit(PlayerEvent::Error { entry, message });
            self.drain();
        }
    }

    /// Ends the current track's audio.
    fn drain(&mut self) {
        let Some(current) = &mut self.current else {
            return;
        };
        if let Err(error) = current.drain() {
            let entry = current.track.entry;
            self.emit(PlayerEvent::Error {
                entry,
                message: error.to_string(),
            });
        }
    }

    /// Makes the next track follow the current one in the ring, if it's open and the device
    /// plays its rate as it is, and marks where it starts. With the same format, the resampler
    /// carries on through the join, so there's no seam.
    fn join_next(&mut self) -> bool {
        let format = self.format;
        let ready = match &self.next {
            Some(Next {
                opening: Opening::Ready(track),
                ..
            }) => !self.needs_reopen(track.decoder.format().sample_rate),
            _ => false,
        };
        let (Some(output), Some(current)) = (&self.output, &mut self.current) else {
            return false;
        };
        if !ready {
            return false;
        }
        let Some(Next {
            opening: Opening::Ready(track),
            ..
        }) = self.next.take()
        else {
            return false;
        };
        let from = track.decoder.format();
        let owed = if !current.drained && current.fits(from) {
            Ok(current.resampler.owed())
        } else {
            let drained = if current.drained {
                Ok(())
            } else {
                current.drain()
            };
            drained
                .and_then(|()| current.prepare(from, format))
                .map(|()| 0)
        };
        let owed = match owed {
            Ok(owed) => owed,
            Err(error) => {
                current.drained = true;
                let entry = track.entry;
                self.emit(PlayerEvent::Error {
                    entry,
                    message: error.to_string(),
                });
                return false;
            }
        };
        let start = output.feeder.frames_pushed() + current.waiting(format.channels) + owed;
        let entry = track.entry;
        current.drained = false;
        self.previous = Some(std::mem::replace(&mut current.track, *track));
        self.clock.mark(start, entry);
        true
    }

    /// Reports each track change the device has reached.
    fn advance(&mut self) {
        for (from, to) in self.clock.advance(self.taken()) {
            if self
                .previous
                .as_ref()
                .is_some_and(|previous| previous.entry == from)
            {
                self.previous = None;
            }
            let duration = self
                .current
                .as_ref()
                .filter(|current| current.track.entry == to)
                .and_then(|current| current.track.duration);
            self.emit(PlayerEvent::Advanced { from, to, duration });
        }
    }

    /// Once the current track has played out: starts the next one, waits for it to open, or
    /// reports the end. Clears a stopped ring once it's silent.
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
        match &self.next {
            Some(Next {
                opening: Opening::Waiting(_),
                ..
            }) => {}
            Some(_) => self.start_next(),
            None => {
                let entry = current.track.entry;
                self.unload();
                self.state = PlayState::Stopped;
                self.emit(PlayerEvent::Finished(entry));
            }
        }
    }

    /// Starts the next track after the current one has played out, on the device reopened at
    /// its rate if need be.
    fn start_next(&mut self) {
        let Some(Next {
            opening: Opening::Ready(track),
            ..
        }) = self.next.take()
        else {
            return;
        };
        let from = self.current.take().map(|current| current.track.entry);
        self.previous = None;
        let (entry, duration) = (track.entry, track.duration);
        self.match_rate(track.decoder.format().sample_rate);
        if !self.make_current(*track) {
            self.unload();
            self.state = PlayState::Stopped;
            return;
        }
        self.clock.restart(
            self.next_frame(),
            self.format.sample_rate,
            entry,
            Duration::ZERO,
        );
        if let Some(from) = from {
            self.emit(PlayerEvent::Advanced {
                from,
                to: entry,
                duration,
            });
        }
    }

    fn publish(&self) {
        let heard = self.clock.heard(self.taken());
        let duration = heard.and_then(|heard| {
            self.previous
                .iter()
                .chain(self.current.as_ref().map(|current| &current.track))
                .find(|track| track.entry == heard.entry)
                .and_then(|track| track.duration)
        });
        let status = PlayerStatus {
            state: self.state,
            entry: heard.map(|heard| heard.entry),
            position: heard.map_or(Duration::ZERO, |heard| heard.position),
            duration,
            volume: self.volume,
            muted: self.muted,
        };
        *self.status.lock().unwrap_or_else(PoisonError::into_inner) = status;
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
