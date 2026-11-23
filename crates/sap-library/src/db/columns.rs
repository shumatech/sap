// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! How model values are stored in columns. The text forms are part of the schema: changing one
//! needs a migration.

use std::borrow::Cow;
use std::path::Path;
use std::time::{Duration, SystemTime};

use sap_core::model::{AacProfile, BitrateMode, Channels, Codec, SourceStatus};

use super::DbError;

fn corrupt(column: &'static str, value: &str) -> DbError {
    DbError::Corrupt {
        column,
        value: value.to_owned(),
    }
}

/// `tracks.codec`
#[must_use]
pub fn codec_text(codec: &Codec) -> Cow<'static, str> {
    Cow::Borrowed(match codec {
        Codec::Mp3 => "mp3",
        Codec::Aac(AacProfile::Lc) => "aac-lc",
        Codec::Aac(AacProfile::He) => "aac-he",
        Codec::Aac(AacProfile::HeV2) => "aac-he-v2",
        Codec::Aac(AacProfile::Unknown) => "aac",
        Codec::Alac => "alac",
        Codec::Flac => "flac",
        Codec::Opus => "opus",
        Codec::Vorbis => "vorbis",
        Codec::Wav => "wav",
        Codec::Aiff => "aiff",
        Codec::Other(name) => return Cow::Owned(format!("other:{name}")),
    })
}

/// Reads `tracks.codec`.
///
/// # Errors
///
/// [`DbError::Corrupt`] for a value sap never writes.
pub fn codec_from(text: &str) -> Result<Codec, DbError> {
    Ok(match text {
        "mp3" => Codec::Mp3,
        "aac-lc" => Codec::Aac(AacProfile::Lc),
        "aac-he" => Codec::Aac(AacProfile::He),
        "aac-he-v2" => Codec::Aac(AacProfile::HeV2),
        "aac" => Codec::Aac(AacProfile::Unknown),
        "alac" => Codec::Alac,
        "flac" => Codec::Flac,
        "opus" => Codec::Opus,
        "vorbis" => Codec::Vorbis,
        "wav" => Codec::Wav,
        "aiff" => Codec::Aiff,
        other => match other.strip_prefix("other:") {
            Some(name) => Codec::Other(name.to_owned()),
            None => return Err(corrupt("tracks.codec", other)),
        },
    })
}

/// `tracks.bitrate_mode`
#[must_use]
pub fn bitrate_mode_text(mode: BitrateMode) -> &'static str {
    match mode {
        BitrateMode::Constant => "cbr",
        BitrateMode::Variable => "vbr",
        BitrateMode::Unknown => "unknown",
    }
}

/// Reads `tracks.bitrate_mode`.
///
/// # Errors
///
/// [`DbError::Corrupt`] for a value sap never writes.
pub fn bitrate_mode_from(text: &str) -> Result<BitrateMode, DbError> {
    match text {
        "cbr" => Ok(BitrateMode::Constant),
        "vbr" => Ok(BitrateMode::Variable),
        "unknown" => Ok(BitrateMode::Unknown),
        other => Err(corrupt("tracks.bitrate_mode", other)),
    }
}

/// `tracks.channels`: a name for the named layouts, otherwise the count.
#[must_use]
pub fn channels_text(channels: Channels) -> Cow<'static, str> {
    Cow::Borrowed(match channels {
        Channels::Mono => "mono",
        Channels::Stereo => "stereo",
        Channels::JointStereo => "joint-stereo",
        Channels::DualChannel => "dual-channel",
        Channels::Count(count) => return Cow::Owned(count.to_string()),
    })
}

/// Reads `tracks.channels`.
///
/// # Errors
///
/// [`DbError::Corrupt`] for a value sap never writes.
pub fn channels_from(text: &str) -> Result<Channels, DbError> {
    Ok(match text {
        "mono" => Channels::Mono,
        "stereo" => Channels::Stereo,
        "joint-stereo" => Channels::JointStereo,
        "dual-channel" => Channels::DualChannel,
        other => Channels::Count(
            other
                .parse()
                .map_err(|_| corrupt("tracks.channels", other))?,
        ),
    })
}

/// `sources.status`
#[must_use]
pub fn status_text(status: SourceStatus) -> &'static str {
    match status {
        SourceStatus::Ok => "ok",
        SourceStatus::Scanning => "scanning",
        SourceStatus::Missing => "missing",
        SourceStatus::Error => "error",
    }
}

/// Reads `sources.status`.
///
/// # Errors
///
/// [`DbError::Corrupt`] for a value sap never writes.
pub fn status_from(text: &str) -> Result<SourceStatus, DbError> {
    match text {
        "ok" => Ok(SourceStatus::Ok),
        "scanning" => Ok(SourceStatus::Scanning),
        "missing" => Ok(SourceStatus::Missing),
        "error" => Ok(SourceStatus::Error),
        other => Err(corrupt("sources.status", other)),
    }
}

/// A time as nanoseconds since the Unix epoch, negative before it, saturating far outside
/// ±292 years.
#[must_use]
pub fn time_ns(time: SystemTime) -> i64 {
    let saturate = |nanos: u128| i64::try_from(nanos).unwrap_or(i64::MAX);
    match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(after) => saturate(after.as_nanos()),
        Err(before) => -saturate(before.duration().as_nanos()),
    }
}

/// Reads a time stored by [`time_ns`].
#[must_use]
pub fn time_from(nanos: i64) -> SystemTime {
    let offset = Duration::from_nanos(nanos.unsigned_abs());
    if nanos >= 0 {
        SystemTime::UNIX_EPOCH + offset
    } else {
        SystemTime::UNIX_EPOCH - offset
    }
}

/// `tracks.duration_ms`, saturating.
#[must_use]
pub fn duration_ms(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

/// Reads `tracks.duration_ms`.
///
/// # Errors
///
/// [`DbError::Corrupt`] for a value sap never writes.
pub fn duration_from(ms: i64) -> Result<Duration, DbError> {
    u64::try_from(ms)
        .map(Duration::from_millis)
        .map_err(|_| corrupt("tracks.duration_ms", &ms.to_string()))
}

/// What joins a track's genres in `tracks.genre`. No genre holds a `;` (the reader splits on
/// it), so the text splits back into the same genres.
const GENRES_JOINED: &str = "; ";

/// `tracks.genre`: the genres joined, `NULL` for none.
#[must_use]
pub fn genres_text(genres: &[String]) -> Option<String> {
    (!genres.is_empty()).then(|| genres.join(GENRES_JOINED))
}

/// Reads `tracks.genre`.
#[must_use]
pub fn genres_from(text: Option<&str>) -> Vec<String> {
    text.map(|text| text.split(GENRES_JOINED).map(str::to_owned).collect())
        .unwrap_or_default()
}

/// A path as column text.
///
/// # Errors
///
/// [`DbError::NotUtf8`] for a path that isn't UTF-8, which can't be stored.
pub fn path_text(path: &Path) -> Result<&str, DbError> {
    path.to_str()
        .ok_or_else(|| DbError::NotUtf8(path.to_owned()))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn codecs_round_trip() {
        let codecs = [
            Codec::Mp3,
            Codec::Aac(AacProfile::Lc),
            Codec::Aac(AacProfile::He),
            Codec::Aac(AacProfile::HeV2),
            Codec::Aac(AacProfile::Unknown),
            Codec::Alac,
            Codec::Flac,
            Codec::Opus,
            Codec::Vorbis,
            Codec::Wav,
            Codec::Aiff,
            Codec::Other("WavPack".to_owned()),
            Codec::Other(String::new()),
        ];
        for codec in codecs {
            assert_eq!(codec_from(&codec_text(&codec)).unwrap(), codec);
        }
        assert!(matches!(
            codec_from("wavpack"),
            Err(DbError::Corrupt {
                column: "tracks.codec",
                ..
            })
        ));
    }

    #[test]
    fn genres_round_trip() {
        let genres =
            |names: &[&str]| -> Vec<String> { names.iter().map(|&name| name.to_owned()).collect() };
        for names in [
            genres(&[]),
            genres(&["Rock"]),
            genres(&["Rock", "Hip-Hop/Rap", "Drum & Bass"]),
        ] {
            assert_eq!(genres_from(genres_text(&names).as_deref()), names);
        }
        assert_eq!(genres_text(&[]), None);
        assert_eq!(
            genres_text(&genres(&["Rock", "Blues"])).as_deref(),
            Some("Rock; Blues")
        );
    }

    #[test]
    fn bitrate_modes_round_trip() {
        for mode in [
            BitrateMode::Constant,
            BitrateMode::Variable,
            BitrateMode::Unknown,
        ] {
            assert_eq!(bitrate_mode_from(bitrate_mode_text(mode)).unwrap(), mode);
        }
        assert!(bitrate_mode_from("abr").is_err());
    }

    #[test]
    fn channels_round_trip() {
        for channels in [
            Channels::Mono,
            Channels::Stereo,
            Channels::JointStereo,
            Channels::DualChannel,
            Channels::Count(6),
            Channels::Count(0),
            Channels::Count(255),
        ] {
            assert_eq!(channels_from(&channels_text(channels)).unwrap(), channels);
        }
        for bad in ["", "quad", "256", "-1"] {
            assert!(channels_from(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn statuses_round_trip() {
        for status in [
            SourceStatus::Ok,
            SourceStatus::Scanning,
            SourceStatus::Missing,
            SourceStatus::Error,
        ] {
            assert_eq!(status_from(status_text(status)).unwrap(), status);
        }
        assert!(status_from("gone").is_err());
    }

    #[test]
    fn times_round_trip() {
        let epoch = SystemTime::UNIX_EPOCH;
        for time in [
            epoch,
            epoch + Duration::new(1_780_000_000, 123_456_789),
            epoch - Duration::from_hours(24),
        ] {
            assert_eq!(time_from(time_ns(time)), time);
        }
        assert_eq!(time_ns(epoch - Duration::from_nanos(1)), -1);
    }

    #[test]
    fn durations_round_trip() {
        let duration = Duration::from_millis(334_500);
        assert_eq!(duration_ms(duration), 334_500);
        assert_eq!(duration_from(334_500).unwrap(), duration);
        assert_eq!(duration_ms(Duration::from_micros(1_999)), 1, "rounds down");
        assert!(duration_from(-1).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn paths_must_be_utf8() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt as _;

        assert_eq!(
            path_text(Path::new("/music/Björk")).unwrap(),
            "/music/Björk"
        );
        let latin1 = PathBuf::from(OsStr::from_bytes(b"/music/Bj\xf6rk"));
        assert!(matches!(path_text(&latin1), Err(DbError::NotUtf8(path)) if path == latin1));
    }
}
