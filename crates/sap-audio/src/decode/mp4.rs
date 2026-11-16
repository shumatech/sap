// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! What an MP4 file records about its encoder delay: the frames an AAC encoder put before the
//! track (1,024 for ffmpeg's, 2,112 for Apple's) and the track's length without them.
//!
//! An edit list (`moov/trak/edts/elst`) says where in the track's media its presentation starts
//! and how long it lasts. symphonia reads it but doesn't apply it or say what's in it, so it's
//! read here: only box headers on the way to `moov`, and the few boxes that hold the timing.
//! Everything else (the audio in `mdat`, cover art) is seeked past. iTunes records the same in
//! its `iTunSMPB` tag, which symphonia does read; [`itunsmpb`] reads its value.

use std::io::{self, BufReader, Read, Seek};

#[cfg(test)]
mod tests;

/// The tag iTunes records the delay, padding and length in, as symphonia names it.
pub const ITUNSMPB: &str = "com.apple.iTunes:iTunSMPB";

/// How much is read from the file at a time. Small, since only box headers and a few short boxes
/// are needed; more is wasted read-ahead on a network share.
const BUFFER: usize = 4096;

/// What a file records about a track's encoder delay, in frames at the track's sample rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Recorded {
    /// Frames before the track starts.
    pub delay: u64,
    /// The track's length, from after the delay, when that's recorded.
    pub frames: Option<u64>,
}

/// A track's edit list, when it holds one edit that plays the media at its normal rate (after
/// any empty edits, which would only delay the start). Others aren't a delay to trim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edit {
    /// The track (`tkhd`'s id, which is symphonia's track id).
    pub track_id: u32,
    /// Where in the media the edit starts, in `media_scale` units.
    media_time: u64,
    /// The media's timescale (`mdhd`).
    media_scale: u32,
    /// How long the edit lasts, in `movie_scale` units. 0 is to the end of the media.
    duration: u64,
    /// The movie's timescale (`mvhd`), or 0 without an `mvhd`.
    movie_scale: u32,
}

impl Edit {
    /// What the edit says about the delay, in frames at `sample_rate`. `None` when it starts at
    /// the start of the media: no delay is recorded (a remuxed file, or a codec without one).
    #[must_use]
    pub fn recorded(&self, sample_rate: u32) -> Option<Recorded> {
        let delay = to_frames(self.media_time, self.media_scale, sample_rate)?;
        if delay == 0 {
            return None;
        }
        let frames = if self.duration == 0 {
            None
        } else {
            to_frames(self.duration, self.movie_scale, sample_rate)
        };
        Some(Recorded { delay, frames })
    }
}

/// The edit lists of the tracks in `stream`, an MP4 file read from its start. Nothing for a file
/// that isn't MP4 (it doesn't start with `ftyp`), and nothing for one that's malformed or cut
/// short: such a file still plays, with nothing trimmed.
pub fn edits<R: Read + Seek>(stream: R) -> Vec<Edit> {
    let mut reader = Reader {
        inner: BufReader::with_capacity(BUFFER, stream),
        pos: 0,
    };
    reader.file().unwrap_or_default()
}

/// What an `iTunSMPB` value records: ` 00000000 <delay> <padding> <frames> …`, in hex. `None`
/// when it isn't one, or records no delay.
#[must_use]
pub fn itunsmpb(value: &str) -> Option<Recorded> {
    let mut fields = value.split_whitespace().skip(1);
    let mut next = || u64::from_str_radix(fields.next()?, 16).ok();
    let delay = next()?;
    let _padding = next()?;
    let frames = next()?;
    (delay > 0).then_some(Recorded {
        delay,
        frames: (frames > 0).then_some(frames),
    })
}

/// `value` in `scale` units as frames at `rate`, rounded to the nearest.
fn to_frames(value: u64, scale: u32, rate: u32) -> Option<u64> {
    let scale = u128::from(scale);
    if scale == 0 {
        return None;
    }
    u64::try_from((u128::from(value) * u128::from(rate) + scale / 2) / scale).ok()
}

/// A box's type and where it ends (`None`: at the end of what holds it, or of the file).
struct Header {
    kind: [u8; 4],
    end: Option<u64>,
}

/// What a `trak` holds that matters here.
#[derive(Default)]
struct Trak {
    id: Option<u32>,
    media_scale: Option<u32>,
    /// `(duration, media time)` of its one edit, if it has one.
    edit: Option<(u64, u64)>,
}

/// Reads boxes, keeping count of where it is so boxes can be skipped without asking the stream.
struct Reader<R> {
    inner: BufReader<R>,
    pos: u64,
}

impl<R: Read + Seek> Reader<R> {
    fn file(&mut self) -> io::Result<Vec<Edit>> {
        let Some(first) = self.header(None)? else {
            return Ok(Vec::new());
        };
        let Some(end) = first.end.filter(|_| &first.kind == b"ftyp") else {
            return Ok(Vec::new());
        };
        self.skip_to(end)?;
        let mut edits = Vec::new();
        self.each(None, |reader, kind, end| {
            if &kind == b"moov" {
                edits = reader.moov(end)?;
                return Ok(false);
            }
            Ok(true)
        })?;
        Ok(edits)
    }

    fn moov(&mut self, end: Option<u64>) -> io::Result<Vec<Edit>> {
        let mut movie_scale = 0;
        let mut traks = Vec::new();
        self.each(end, |reader, kind, end| {
            match &kind {
                b"mvhd" => movie_scale = reader.after_dates()?,
                b"trak" => traks.push(reader.trak(end)?),
                _ => {}
            }
            Ok(true)
        })?;
        Ok(traks
            .into_iter()
            .filter_map(|trak| {
                let (duration, media_time) = trak.edit?;
                Some(Edit {
                    track_id: trak.id?,
                    media_time,
                    media_scale: trak.media_scale?,
                    duration,
                    movie_scale,
                })
            })
            .collect())
    }

    fn trak(&mut self, end: Option<u64>) -> io::Result<Trak> {
        let mut trak = Trak::default();
        self.each(end, |reader, kind, end| {
            match &kind {
                b"tkhd" => trak.id = Some(reader.after_dates()?),
                b"edts" => reader.each(end, |reader, kind, _| {
                    if &kind == b"elst" {
                        trak.edit = reader.elst()?;
                    }
                    Ok(true)
                })?,
                b"mdia" => reader.each(end, |reader, kind, _| {
                    if &kind == b"mdhd" {
                        trak.media_scale = Some(reader.after_dates()?);
                    }
                    Ok(true)
                })?,
                _ => {}
            }
            Ok(true)
        })?;
        Ok(trak)
    }

    /// The 4 bytes after a full box's version, flags and two dates (4 bytes each in version 0,
    /// 8 in version 1): an `mvhd`'s or `mdhd`'s timescale, a `tkhd`'s track id.
    fn after_dates(&mut self) -> io::Result<u32> {
        let dates = match self.version()? {
            0 => 4,
            1 => 8,
            _ => return Err(invalid()),
        };
        self.skip(2 * dates)?;
        self.u32()
    }

    /// An `elst`'s one edit at the normal rate, after any empty ones.
    fn elst(&mut self) -> io::Result<Option<(u64, u64)>> {
        let long = match self.version()? {
            0 => false,
            1 => true,
            _ => return Err(invalid()),
        };
        let count = self.u32()?;
        let mut edit = None;
        for _ in 0..count {
            let (duration, media_time) = if long {
                (self.u64()?, i64::from_be_bytes(self.bytes()?))
            } else {
                (
                    u64::from(self.u32()?),
                    i64::from(i32::from_be_bytes(self.bytes()?)),
                )
            };
            let rate: [u8; 4] = self.bytes()?;
            if media_time == -1 {
                continue;
            }
            let Ok(media_time) = u64::try_from(media_time) else {
                return Ok(None);
            };
            if edit.is_some() || rate != [0, 1, 0, 0] {
                return Ok(None);
            }
            edit = Some((duration, media_time));
        }
        Ok(edit)
    }

    /// Calls `f` with each box until the end of what holds them (or of the file, for `None`),
    /// then moves past the box, whatever `f` read of it. `f` returns whether to go on.
    fn each(
        &mut self,
        end: Option<u64>,
        mut f: impl FnMut(&mut Self, [u8; 4], Option<u64>) -> io::Result<bool>,
    ) -> io::Result<()> {
        while let Some(header) = self.header(end)? {
            let go_on = f(self, header.kind, header.end)?;
            let Some(end) = header.end else {
                // It lasts to the end: nothing follows it.
                return Ok(());
            };
            self.skip_to(end)?;
            if !go_on {
                return Ok(());
            }
        }
        Ok(())
    }

    /// The next box's header, or `None` at `end` (or at the end of the file, for `None`).
    fn header(&mut self, end: Option<u64>) -> io::Result<Option<Header>> {
        let start = self.pos;
        if end.is_some_and(|end| start >= end) {
            return Ok(None);
        }
        let first: [u8; 8] = match self.bytes() {
            Ok(bytes) => bytes,
            Err(error) if end.is_none() && error.kind() == io::ErrorKind::UnexpectedEof => {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let [s0, s1, s2, s3, k0, k1, k2, k3] = first;
        // A size that ends a box before its header, or past what holds it, is caught when the
        // reader would have to move back to get past it.
        let box_end = match u32::from_be_bytes([s0, s1, s2, s3]) {
            0 => end,
            1 => Some(start.checked_add(self.u64()?).ok_or_else(invalid)?),
            size => Some(start + u64::from(size)),
        };
        Ok(Some(Header {
            kind: [k0, k1, k2, k3],
            end: box_end,
        }))
    }

    /// The version of a full box, past its flags.
    fn version(&mut self) -> io::Result<u8> {
        let [version, ..]: [u8; 4] = self.bytes()?;
        Ok(version)
    }

    fn u32(&mut self) -> io::Result<u32> {
        self.bytes().map(u32::from_be_bytes)
    }

    fn u64(&mut self) -> io::Result<u64> {
        self.bytes().map(u64::from_be_bytes)
    }

    fn bytes<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let mut bytes = [0; N];
        self.inner.read_exact(&mut bytes)?;
        self.pos += N as u64;
        Ok(bytes)
    }

    fn skip(&mut self, n: u64) -> io::Result<()> {
        self.skip_to(self.pos + n)
    }

    /// Moves forward to `pos`. Moving back is an error: a box read past its end, or a size that
    /// doesn't fit.
    fn skip_to(&mut self, pos: u64) -> io::Result<()> {
        let ahead = pos.checked_sub(self.pos).ok_or_else(invalid)?;
        if ahead > 0 {
            self.inner
                .seek_relative(i64::try_from(ahead).map_err(|_| invalid())?)?;
            self.pos = pos;
        }
        Ok(())
    }
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "malformed MP4 box")
}
