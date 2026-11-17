// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Track decoding: symphonia over a [`MediaStream`] from the [`StreamOpener`] port, producing
//! f32 interleaved frames at the track's native rate (DESIGN.md §4.4).
//!
//! The decoder never opens files itself, so it works unchanged for sources that aren't folders.
//! Encoder delay and padding are trimmed where symphonia applies them (MP3 with a LAME header,
//! Vorbis, Opus), so consecutive tracks join without a gap. symphonia doesn't for MP4, so AAC's
//! are trimmed here: the delay its edit list or `iTunSMPB` tag records ([`mp4`]) is dropped from
//! the start, and decoding stops at the length they record, or else at the sample table's, which
//! drops the padding. A file that records no delay (one remuxed from another container) plays it,
//! as it does in every player.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use sap_core::model::Locator;
use sap_core::ports::{MediaStream, SourceError, StreamOpener};
use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::well_known::{CODEC_ID_AAC, CODEC_ID_OPUS};
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::errors::Error as MediaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::well_known::FORMAT_ID_ISOMP4;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::{MetadataOptions, RawValue};
use symphonia::core::units::{TimeBase, Timestamp};

use self::mp4::{Edit, Recorded};

pub mod mp4;

#[cfg(test)]
mod tests;

/// How many packets in a row may fail to decode before the track is given up on. A damaged
/// packet is skipped (a brief dropout), but a stream that is all damage is an error.
const MAX_BAD_PACKETS: u32 = 16;

/// How far before a seek target decoding starts, in milliseconds. Lossy decoders need a few
/// packets to warm up (MP3's bit reservoir, overlapping transforms, Opus's recommended 80 ms), so
/// the frames before the target are decoded and dropped instead of heard as a click.
const PREROLL_MS: u64 = 100;

/// The sample rate and channel count of decoded audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioFormat {
    /// Frames per second.
    pub sample_rate: u32,
    /// Samples per frame.
    pub channels: u16,
}

/// Decoded frames, interleaved.
#[derive(Debug, Clone, Copy)]
pub struct Block<'a> {
    /// The frame of the track this block starts at.
    pub start: u64,
    /// The format of these frames. It only changes within a track for a chained stream.
    pub format: AudioFormat,
    /// `frames × channels` samples.
    pub samples: &'a [f32],
}

impl Block<'_> {
    /// The number of frames.
    #[must_use]
    pub fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.format.channels.max(1))
    }
}

/// Why a track can't be decoded.
#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    /// The track couldn't be opened.
    #[error(transparent)]
    Open(#[from] SourceError),
    /// It isn't in a format sap can play.
    #[error("not a format sap can play")]
    Unsupported(#[source] MediaError),
    /// It has no audio, or no audio sap has a decoder for.
    #[error("no playable audio")]
    NoAudio,
    /// The track can't seek: its stream can't, or its format doesn't record where frames are.
    #[error("the track can't seek")]
    NotSeekable,
    /// Reading or decoding failed partway.
    #[error("couldn't decode the audio")]
    Media(#[source] MediaError),
    /// An earlier error left the track unreadable.
    #[error("the track was closed after an error")]
    Closed,
}

/// The codecs symphonia decodes, plus Opus through libopus.
#[must_use]
pub fn codecs() -> &'static CodecRegistry {
    static CODECS: OnceLock<CodecRegistry> = OnceLock::new();
    CODECS.get_or_init(|| {
        let mut registry = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut registry);
        #[cfg(feature = "opus")]
        registry.register_audio_decoder::<symphonia_adapter_libopus::OpusDecoder>();
        registry
    })
}

/// A [`MediaStream`] shared between the reader and the decoder, which reopens it.
type Shared = Arc<Mutex<Box<dyn MediaStream>>>;

/// A shared [`MediaStream`] as symphonia's `MediaSource`. Only the reader's thread uses it, so
/// the lock is never contended.
struct Stream(Shared);

impl Stream {
    fn lock(&self) -> std::sync::MutexGuard<'_, Box<dyn MediaStream>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.lock().read(buf)
    }
}

impl Seek for Stream {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.lock().seek(pos)
    }
}

impl MediaSource for Stream {
    fn is_seekable(&self) -> bool {
        self.lock().is_seekable()
    }

    fn byte_len(&self) -> Option<u64> {
        self.lock().byte_len()
    }
}

/// Converts between frames of the track and the reader's timestamps.
#[derive(Debug, Clone, Copy)]
struct Timeline {
    time_base: Option<TimeBase>,
    sample_rate: u32,
    /// Frames the timestamps count that aren't part of the track: Ogg Opus timestamps include
    /// the pre-skip, which the libopus adapter trims itself (once, at the start), and an MP4's
    /// include AAC's encoder delay, which is dropped as it's decoded.
    skew: u64,
}

impl Timeline {
    /// The timestamp `before` frames ahead of `frame`, or `None` if it can't be represented.
    /// It may be among the frames before the track starts (a seek's preroll reaches into an
    /// encoder delay, which a decoder needs to warm up), but not before the stream does.
    fn timestamp(self, frame: u64, before: u64) -> Option<Timestamp> {
        let frame = u128::from(frame.checked_add(self.skew)?.saturating_sub(before));
        let ticks = match self.time_base {
            // Seconds = frame / rate; ticks = seconds × denom / numer.
            Some(base) => {
                frame * u128::from(base.denom.get())
                    / (u128::from(base.numer.get()) * u128::from(self.sample_rate.max(1)))
            }
            None => frame,
        };
        Some(Timestamp::new(i64::try_from(ticks).ok()?))
    }

    /// The frame at timestamp `ts`, rounded to the nearest. It's negative for the encoder delay
    /// before the track starts.
    fn frame(self, ts: Timestamp) -> i64 {
        let ticks = i128::from(ts.get());
        let frame = match self.time_base {
            Some(base) => {
                let numerator =
                    ticks * i128::from(base.numer.get()) * i128::from(self.sample_rate.max(1));
                let denom = i128::from(base.denom.get());
                (numerator + denom / 2).div_euclid(denom)
            }
            None => ticks,
        };
        i64::try_from(frame - i128::from(self.skew)).unwrap_or(i64::MAX)
    }
}

/// Decodes one track to f32 interleaved frames at its native rate.
pub struct TrackDecoder {
    /// Only `None` after reopening it failed.
    reader: Option<Box<dyn FormatReader>>,
    stream: Shared,
    /// The reader has reached the end of the stream.
    exhausted: bool,
    /// The file extension, a hint for probing.
    extension: Option<String>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    timeline: Timeline,
    frames: Option<u64>,
    /// Where decoding stops, for a reader that doesn't trim the padding itself.
    end: Option<u64>,
    seekable: bool,
    /// The format of the frames in `samples`, and of the last block.
    format: AudioFormat,
    /// The frame of the track the next block starts at.
    position: u64,
    /// Decoded samples, of which those from `offset` are yet to be returned.
    samples: Vec<f32>,
    offset: usize,
    /// The frame of the track `samples` starts at, from its packet's timestamp.
    samples_start: i64,
    /// Frames a new decoder trims from the first packet it decodes without the packet saying
    /// so: the libopus adapter's pre-skip.
    first_trim: u64,
    /// The encoder delay and length an MP4 records for its AAC track, for a new reader.
    recorded: Option<Recorded>,
    ended: bool,
}

impl std::fmt::Debug for TrackDecoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TrackDecoder")
            .field("track_id", &self.track_id)
            .field("format", &self.format)
            .field("frames", &self.frames)
            .field("position", &self.position)
            .finish_non_exhaustive()
    }
}

impl TrackDecoder {
    /// Opens `locator` through `opener` and decodes its first block, so a track that won't play
    /// fails here rather than once playback has started.
    ///
    /// # Errors
    ///
    /// The track can't be opened, isn't a format sap plays, or its first packets won't decode.
    pub fn open(opener: &dyn StreamOpener, locator: &Locator) -> Result<Self, DecodeError> {
        let stream = opener.open(locator)?;
        let extension = locator
            .as_path()
            .and_then(|path| path.extension())
            .and_then(|extension| extension.to_str());
        Self::from_stream(stream, extension)
    }

    /// Decodes `stream`. `extension` is a hint for formats that are hard to recognize.
    ///
    /// # Errors
    ///
    /// As [`TrackDecoder::open`].
    pub fn from_stream(
        stream: Box<dyn MediaStream>,
        extension: Option<&str>,
    ) -> Result<Self, DecodeError> {
        let seekable = stream.is_seekable();
        let stream: Shared = Arc::new(Mutex::new(stream));
        let edits = if seekable {
            edits(&stream)?
        } else {
            Vec::new()
        };
        let mut reader = probe(&stream, extension)?;
        let recorded = recorded(reader.as_mut(), &edits);
        let AudioTrack {
            id: track_id,
            params,
            timeline,
            frames,
            first_trim,
        } = audio_track(reader.as_ref(), recorded)?;
        // The MP4 reader gives the length from the sample table, but decodes whole packets.
        let end = frames.filter(|_| reader.format_info().format == FORMAT_ID_ISOMP4);
        let decoder = make_decoder(&params)?;
        let format = AudioFormat {
            sample_rate: timeline.sample_rate,
            channels: params
                .channels
                .as_ref()
                .and_then(|channels| u16::try_from(channels.count()).ok())
                .unwrap_or(0),
        };
        let mut this = Self {
            reader: Some(reader),
            stream,
            exhausted: false,
            extension: extension.map(str::to_owned),
            decoder,
            track_id,
            timeline,
            frames,
            end,
            seekable,
            format,
            position: 0,
            samples: Vec::new(),
            offset: 0,
            samples_start: 0,
            first_trim,
            recorded,
            ended: false,
        };
        this.fill()?;
        if this.format.sample_rate == 0 || this.format.channels == 0 {
            return Err(DecodeError::NoAudio);
        }
        if this.timeline.sample_rate == 0 {
            this.timeline.sample_rate = this.format.sample_rate;
        }
        Ok(this)
    }

    /// The format of the next block (that of the last one at the end of the track).
    #[must_use]
    pub fn format(&self) -> AudioFormat {
        self.format
    }

    /// The track's length in frames, if the format records it.
    #[must_use]
    pub fn frames(&self) -> Option<u64> {
        self.frames
    }

    /// The frame the next block starts at.
    #[must_use]
    pub fn position(&self) -> u64 {
        self.position
    }

    /// Whether [`TrackDecoder::seek`] can work.
    #[must_use]
    pub fn is_seekable(&self) -> bool {
        self.seekable
    }

    /// The next block of frames, or `None` at the end of the track. Damaged packets are skipped.
    ///
    /// # Errors
    ///
    /// Reading fails, or too many packets in a row won't decode.
    pub fn next_block(&mut self) -> Result<Option<Block<'_>>, DecodeError> {
        if self.offset >= self.samples.len() {
            self.fill()?;
        }
        if self.offset >= self.samples.len() {
            return Ok(None);
        }
        let start = self.position;
        let channels = usize::from(self.format.channels.max(1));
        let mut samples = &self.samples[self.offset..];
        if let Some(end) = self.end {
            let left = usize::try_from(end.saturating_sub(start)).unwrap_or(usize::MAX);
            if left == 0 {
                self.ended = true;
                self.offset = self.samples.len();
                return Ok(None);
            }
            samples = &samples[..samples.len().min(left.saturating_mul(channels))];
        }
        self.offset = self.samples.len();
        let block = Block {
            start,
            format: self.format,
            samples,
        };
        self.position += block.frames() as u64;
        Ok(Some(block))
    }

    /// Moves to `frame`. The reader lands on a packet before it, and the frames up to it are
    /// decoded and dropped, so the position is exact wherever the format's timestamps are. A
    /// frame at or past the end ends the track. Returns the new position.
    ///
    /// # Errors
    ///
    /// [`DecodeError::NotSeekable`], or reading fails.
    pub fn seek(&mut self, frame: u64) -> Result<u64, DecodeError> {
        if !self.seekable {
            return Err(DecodeError::NotSeekable);
        }
        self.samples.clear();
        self.offset = 0;
        if let Some(frames) = self.frames
            && frame >= frames
        {
            self.position = frames;
            self.ended = true;
            return Ok(frames);
        }
        let preroll = PREROLL_MS * u64::from(self.format.sample_rate) / 1000;
        let ts = self
            .timeline
            .timestamp(frame, preroll)
            .ok_or(DecodeError::NotSeekable)?;
        // Some of symphonia's readers can't seek once they've read to the end (MP4 fails, FLAC
        // stops after one packet), which is where the decoder usually is when a seek comes, as
        // the engine decodes ahead. A new reader is made instead.
        if self.exhausted {
            self.reopen()?;
        }
        self.seek_reader(ts)?;
        self.decoder.reset();
        self.ended = false;
        let target = i64::try_from(frame).unwrap_or(i64::MAX);
        loop {
            self.fill()?;
            let channels = usize::from(self.format.channels.max(1));
            let frames = i64::try_from(self.samples.len() / channels).unwrap_or(i64::MAX);
            if frames == 0 {
                // The track ended before `frame`.
                self.position = frame;
                return Ok(frame);
            }
            if self.samples_start + frames > target {
                let skip = (target - self.samples_start).max(0);
                self.offset = usize::try_from(skip).unwrap_or(usize::MAX) * channels;
                self.position = u64::try_from(self.samples_start + skip).unwrap_or(0);
                return Ok(self.position);
            }
        }
    }

    fn reader(&mut self) -> Result<&mut (dyn FormatReader + 'static), DecodeError> {
        self.reader.as_deref_mut().ok_or(DecodeError::Closed)
    }

    /// Seeks the reader to the packet at or before `ts`.
    fn seek_reader(&mut self, ts: Timestamp) -> Result<(), DecodeError> {
        let track_id = self.track_id;
        match self
            .reader()?
            .seek(SeekMode::Accurate, SeekTo::Timestamp { ts, track_id })
        {
            Ok(_) => Ok(()),
            Err(MediaError::SeekError(_)) => Err(DecodeError::NotSeekable),
            Err(error) => Err(DecodeError::Media(error)),
        }
    }

    /// Reads the stream again from the start with a new reader and decoder.
    fn reopen(&mut self) -> Result<(), DecodeError> {
        self.reader = None;
        self.stream
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .seek(SeekFrom::Start(0))
            .map_err(|error| DecodeError::Media(MediaError::IoError(error)))?;
        let reader = probe(&self.stream, self.extension.as_deref())?;
        self.adopt(reader.as_ref())?;
        self.reader = Some(reader);
        self.exhausted = false;
        Ok(())
    }

    /// Decodes `reader`'s audio track from now on.
    fn adopt(&mut self, reader: &dyn FormatReader) -> Result<(), DecodeError> {
        let AudioTrack {
            id: track_id,
            params,
            mut timeline,
            first_trim,
            ..
        } = audio_track(reader, self.recorded)?;
        self.decoder = make_decoder(&params)?;
        self.first_trim = first_trim;
        self.track_id = track_id;
        if timeline.sample_rate == 0 {
            timeline.sample_rate = self.format.sample_rate;
        }
        self.timeline = timeline;
        Ok(())
    }

    /// Decodes packets until some frames are in `samples` or the track ends.
    fn fill(&mut self) -> Result<(), DecodeError> {
        self.samples.clear();
        self.offset = 0;
        let mut bad = 0;
        while !self.ended {
            let packet = match self.reader()?.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => {
                    self.ended = true;
                    self.exhausted = true;
                    break;
                }
                // A truncated file ends where its data does.
                Err(MediaError::IoError(error)) if error.kind() == io::ErrorKind::UnexpectedEof => {
                    self.ended = true;
                    self.exhausted = true;
                    break;
                }
                // A chained stream whose parameters changed: read the track list again.
                Err(MediaError::ResetRequired) => {
                    let reader = self.reader.take().ok_or(DecodeError::Closed)?;
                    let adopted = self.adopt(reader.as_ref());
                    self.reader = Some(reader);
                    adopted?;
                    continue;
                }
                Err(error) => return Err(DecodeError::Media(error)),
            };
            if packet.track_id != self.track_id {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(decoded) => {
                    bad = 0;
                    if decoded.frames() == 0 {
                        continue;
                    }
                    let trim = packet.trim_start.get() + std::mem::take(&mut self.first_trim);
                    self.samples_start =
                        self.timeline.frame(packet.pts) + i64::try_from(trim).unwrap_or(0);
                    let spec = decoded.spec();
                    self.format = AudioFormat {
                        sample_rate: spec.rate(),
                        channels: u16::try_from(spec.channels().count()).unwrap_or(u16::MAX),
                    };
                    decoded.copy_to_vec_interleaved(&mut self.samples);
                    // Frames from before the track starts: an MP4's encoder delay.
                    if self.samples_start < 0 {
                        let channels = usize::from(self.format.channels.max(1));
                        let before = usize::try_from(self.samples_start.unsigned_abs())
                            .unwrap_or(usize::MAX)
                            .min(self.samples.len() / channels);
                        self.samples.drain(..before * channels);
                        self.samples_start += i64::try_from(before).unwrap_or(i64::MAX);
                        if self.samples.is_empty() {
                            continue;
                        }
                    }
                    break;
                }
                Err(MediaError::DecodeError(reason)) => {
                    bad += 1;
                    tracing::debug!(reason, "skipped a damaged packet");
                    if bad >= MAX_BAD_PACKETS {
                        return Err(DecodeError::Media(MediaError::DecodeError(reason)));
                    }
                }
                Err(error) => return Err(DecodeError::Media(error)),
            }
        }
        Ok(())
    }
}

/// Finds the format of `stream`, from where it is, and makes its reader.
fn probe(stream: &Shared, extension: Option<&str>) -> Result<Box<dyn FormatReader>, DecodeError> {
    let source = MediaSourceStream::new(
        Box::new(Stream(Arc::clone(stream))),
        MediaSourceStreamOptions::default(),
    );
    let mut hint = Hint::new();
    if let Some(extension) = extension {
        hint.with_extension(extension);
    }
    symphonia::default::get_probe()
        .probe(
            &hint,
            source,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|error| match error {
            MediaError::IoError(ref io) if io.kind() != io::ErrorKind::UnexpectedEof => {
                DecodeError::Media(error)
            }
            error => DecodeError::Unsupported(error),
        })
}

/// Reads the edit lists of an MP4 `stream` from its start, then goes back there for the reader.
fn edits(stream: &Shared) -> Result<Vec<Edit>, DecodeError> {
    let mut stream = stream.lock().unwrap_or_else(PoisonError::into_inner);
    let edits = mp4::edits(&mut *stream);
    stream
        .seek(SeekFrom::Start(0))
        .map_err(|error| DecodeError::Media(MediaError::IoError(error)))?;
    Ok(edits)
}

/// The encoder delay and length an MP4 records for its AAC track: its edit list's, or else its
/// `iTunSMPB` tag's.
fn recorded(reader: &mut dyn FormatReader, edits: &[Edit]) -> Option<Recorded> {
    if reader.format_info().format != FORMAT_ID_ISOMP4 {
        return None;
    }
    let track = reader.default_track(TrackType::Audio)?;
    let Some(CodecParameters::Audio(params)) = &track.codec_params else {
        return None;
    };
    if params.codec != CODEC_ID_AAC {
        return None;
    }
    let sample_rate = params.sample_rate?;
    let id = track.id;
    let edit = edits
        .iter()
        .find(|edit| edit.track_id == id)
        .and_then(|edit| edit.recorded(sample_rate));
    edit.or_else(|| {
        let mut metadata = reader.metadata();
        let tags = &metadata.skip_to_latest()?.media.tags;
        tags.iter()
            .find(|tag| tag.raw.key.eq_ignore_ascii_case(mp4::ITUNSMPB))
            .and_then(|tag| match &tag.raw.value {
                RawValue::String(value) => mp4::itunsmpb(value),
                _ => None,
            })
    })
}

/// The default audio track, as the decoder uses it.
struct AudioTrack {
    id: u32,
    params: AudioCodecParameters,
    timeline: Timeline,
    /// Its length in frames.
    frames: Option<u64>,
    /// What a new decoder trims on its own (see [`TrackDecoder`]'s `first_trim`).
    first_trim: u64,
}

/// The default audio track, with what an MP4 records about its encoder delay.
fn audio_track(
    reader: &dyn FormatReader,
    recorded: Option<Recorded>,
) -> Result<AudioTrack, DecodeError> {
    let track = reader
        .default_track(TrackType::Audio)
        .ok_or(DecodeError::NoAudio)?;
    let Some(CodecParameters::Audio(params)) = &track.codec_params else {
        return Err(DecodeError::NoAudio);
    };
    let opus = params.codec == CODEC_ID_OPUS;
    let skew = match recorded {
        _ if opus => u64::from(track.delay.unwrap_or(0)),
        Some(recorded) => recorded.delay,
        None => 0,
    };
    let timeline = Timeline {
        time_base: track.time_base,
        sample_rate: params.sample_rate.unwrap_or(0),
        skew,
    };
    let mut frames = track.num_frames.map(|frames| frames.saturating_sub(skew));
    if let (Some(frames), Some(length)) = (&mut frames, recorded.and_then(|r| r.frames)) {
        *frames = (*frames).min(length);
    }
    Ok(AudioTrack {
        id: track.id,
        params: params.clone(),
        timeline,
        frames,
        first_trim: if opus { skew } else { 0 },
    })
}

fn make_decoder(params: &AudioCodecParameters) -> Result<Box<dyn AudioDecoder>, DecodeError> {
    codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|error| match error {
            MediaError::Unsupported(_) => DecodeError::NoAudio,
            error => DecodeError::Media(error),
        })
}
