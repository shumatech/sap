// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! A track's encoding, and its short and long format strings (DESIGN.md §3.4).

use std::fmt;

use crate::text::fmt_count;

/// The audio codec, and for AAC its profile.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Codec {
    /// MPEG-1/2 Layer III.
    Mp3,
    /// AAC, usually in an MP4 container.
    Aac(AacProfile),
    /// Apple Lossless.
    Alac,
    /// FLAC.
    Flac,
    /// Opus, in Ogg.
    Opus,
    /// Vorbis, in Ogg.
    Vorbis,
    /// PCM in a WAV container.
    Wav,
    /// PCM in an AIFF container.
    Aiff,
    /// Anything else the decoder handles, by name.
    Other(String),
}

/// The AAC profile, when the file says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AacProfile {
    /// Low Complexity, the common one.
    Lc,
    /// High Efficiency (SBR).
    He,
    /// High Efficiency v2 (SBR and parametric stereo).
    HeV2,
    /// Not known.
    Unknown,
}

impl Codec {
    /// Whether the codec is lossless: FLAC, ALAC, WAV and AIFF.
    #[must_use]
    pub fn is_lossless(&self) -> bool {
        matches!(self, Self::Flac | Self::Alac | Self::Wav | Self::Aiff)
    }

    /// The name in the short format string.
    #[must_use]
    pub fn short_name(&self) -> &str {
        match self {
            Self::Mp3 => "MP3",
            Self::Aac(_) => "AAC",
            Self::Alac => "ALAC",
            Self::Flac => "FLAC",
            Self::Opus => "Opus",
            Self::Vorbis => "Vorbis",
            Self::Wav => "WAV",
            Self::Aiff => "AIFF",
            Self::Other(name) => name,
        }
    }

    /// The name in the long format string, with the AAC profile.
    #[must_use]
    pub fn long_name(&self) -> &str {
        match self {
            Self::Aac(AacProfile::Lc) => "AAC-LC",
            Self::Aac(AacProfile::He) => "HE-AAC",
            Self::Aac(AacProfile::HeV2) => "HE-AACv2",
            other => other.short_name(),
        }
    }

    /// Whether the samples are stored as plain PCM, shown as `PCM 24-bit`.
    fn is_pcm(&self) -> bool {
        matches!(self, Self::Wav | Self::Aiff)
    }
}

/// How the bitrate was chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BitrateMode {
    /// Constant bitrate.
    Constant,
    /// Variable bitrate: the figure is an average, shown with `~`.
    Variable,
    /// Not known, or not meaningful for the codec.
    Unknown,
}

/// The channel layout, including the MP3 stereo modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Channels {
    /// One channel.
    Mono,
    /// Two channels.
    Stereo,
    /// MP3 joint stereo.
    JointStereo,
    /// MP3 dual channel: two independent mono channels.
    DualChannel,
    /// Any other number of channels.
    Count(u8),
}

impl Channels {
    /// The layout for a plain channel count.
    #[must_use]
    pub fn from_count(count: u8) -> Self {
        match count {
            1 => Self::Mono,
            2 => Self::Stereo,
            n => Self::Count(n),
        }
    }

    /// The number of channels.
    #[must_use]
    pub fn count(self) -> u8 {
        match self {
            Self::Mono => 1,
            Self::Stereo | Self::JointStereo | Self::DualChannel => 2,
            Self::Count(n) => n,
        }
    }
}

impl fmt::Display for Channels {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Mono | Self::Count(1) => f.write_str("Mono"),
            Self::Stereo | Self::Count(2) => f.write_str("Stereo"),
            Self::JointStereo => f.write_str("Joint Stereo"),
            Self::DualChannel => f.write_str("Dual Channel"),
            Self::Count(6) => f.write_str("5.1"),
            Self::Count(8) => f.write_str("7.1"),
            Self::Count(n) => write!(f, "{n} channels"),
        }
    }
}

/// What a track is encoded as. Every field but the codec may be unknown, and unknown fields are
/// left out of the format strings, with their separators.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AudioProperties {
    /// The codec.
    pub codec: Codec,
    /// Average bitrate in kbit/s.
    pub bitrate_kbps: Option<u32>,
    /// Constant or variable bitrate.
    pub bitrate_mode: BitrateMode,
    /// Sample rate in Hz.
    pub sample_rate: Option<u32>,
    /// Bits per sample, for lossless and PCM codecs.
    pub bit_depth: Option<u8>,
    /// The channel layout.
    pub channels: Option<Channels>,
}

impl AudioProperties {
    /// Properties with only the codec known.
    #[must_use]
    pub fn new(codec: Codec) -> Self {
        Self {
            codec,
            bitrate_kbps: None,
            bitrate_mode: BitrateMode::Unknown,
            sample_rate: None,
            bit_depth: None,
            channels: None,
        }
    }

    /// The compact player's form: `FLAC/16·44.1k`, `MP3-VBR/~245`, `AAC/256`.
    #[must_use]
    pub fn short(&self) -> String {
        let codec = &self.codec;
        if codec.is_lossless() {
            let details: Vec<String> = [
                self.bit_depth.map(|bits| bits.to_string()),
                self.sample_rate.map(|rate| format!("{}k", khz(rate))),
            ]
            .into_iter()
            .flatten()
            .collect();
            return with_details(codec.short_name(), "/", &details.join("·"));
        }
        let name = match (codec, self.bitrate_mode) {
            (Codec::Mp3, BitrateMode::Constant) => "MP3-CBR",
            (Codec::Mp3, BitrateMode::Variable) => "MP3-VBR",
            (other, _) => other.short_name(),
        };
        let bitrate = self
            .bitrate_kbps
            .map(|kbps| format!("{}{kbps}", self.approximately()))
            .unwrap_or_default();
        with_details(name, "/", &bitrate)
    }

    /// The expanded player's form: `FLAC · 16-bit · 44.1 kHz · Stereo · 1,011 kbps`,
    /// `MP3 · VBR · ~245 kbps · 44.1 kHz · Joint Stereo`.
    #[must_use]
    pub fn long(&self) -> String {
        let codec = &self.codec;
        let mut parts = vec![codec.long_name().to_owned()];
        if *codec == Codec::Mp3 {
            match self.bitrate_mode {
                BitrateMode::Constant => parts.push("CBR".to_owned()),
                BitrateMode::Variable => parts.push("VBR".to_owned()),
                BitrateMode::Unknown => {}
            }
        }
        let kbps = |prefix: &str| {
            self.bitrate_kbps
                .map(|kbps| format!("{prefix}{} kbps", fmt_count(u64::from(kbps))))
        };
        if codec.is_lossless() {
            let pcm = if codec.is_pcm() { "PCM " } else { "" };
            parts.extend(self.bit_depth.map(|bits| format!("{pcm}{bits}-bit")));
        } else {
            parts.extend(kbps(self.approximately()));
        }
        parts.extend(self.sample_rate.map(|rate| format!("{} kHz", khz(rate))));
        parts.extend(self.channels.map(|channels| channels.to_string()));
        // PCM's bitrate follows from the rest, so only compressed lossless shows it.
        if codec.is_lossless() && !codec.is_pcm() {
            parts.extend(kbps(""));
        }
        parts.join(" · ")
    }

    fn approximately(&self) -> &'static str {
        if self.bitrate_mode == BitrateMode::Variable {
            "~"
        } else {
            ""
        }
    }
}

fn with_details(name: &str, separator: &str, details: &str) -> String {
    if details.is_empty() {
        name.to_owned()
    } else {
        format!("{name}{separator}{details}")
    }
}

/// A sample rate in kHz without trailing zeros: `44.1`, `48`, `22.05`.
fn khz(rate: u32) -> String {
    let whole = rate / 1000;
    let fraction = rate % 1000;
    if fraction == 0 {
        whole.to_string()
    } else {
        let fraction = format!("{fraction:03}");
        format!("{whole}.{}", fraction.trim_end_matches('0'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(
        codec: Codec,
        kbps: Option<u32>,
        mode: BitrateMode,
        rate: u32,
        bits: Option<u8>,
        channels: Channels,
    ) -> AudioProperties {
        AudioProperties {
            codec,
            bitrate_kbps: kbps,
            bitrate_mode: mode,
            sample_rate: Some(rate),
            bit_depth: bits,
            channels: Some(channels),
        }
    }

    /// One case per row of the format table in DESIGN.md §3.4.
    #[test]
    #[expect(clippy::too_many_lines, reason = "one case per table row")]
    fn the_design_table() {
        use BitrateMode::{Constant, Unknown, Variable};
        let rows = [
            (
                props(
                    Codec::Mp3,
                    Some(320),
                    Constant,
                    44_100,
                    None,
                    Channels::JointStereo,
                ),
                "MP3-CBR/320",
                "MP3 · CBR · 320 kbps · 44.1 kHz · Joint Stereo",
            ),
            (
                props(
                    Codec::Mp3,
                    Some(245),
                    Variable,
                    44_100,
                    None,
                    Channels::JointStereo,
                ),
                "MP3-VBR/~245",
                "MP3 · VBR · ~245 kbps · 44.1 kHz · Joint Stereo",
            ),
            (
                props(
                    Codec::Aac(AacProfile::Lc),
                    Some(256),
                    Unknown,
                    44_100,
                    None,
                    Channels::Stereo,
                ),
                "AAC/256",
                "AAC-LC · 256 kbps · 44.1 kHz · Stereo",
            ),
            (
                props(
                    Codec::Opus,
                    Some(128),
                    Unknown,
                    48_000,
                    None,
                    Channels::Stereo,
                ),
                "Opus/128",
                "Opus · 128 kbps · 48 kHz · Stereo",
            ),
            (
                props(
                    Codec::Vorbis,
                    Some(192),
                    Variable,
                    44_100,
                    None,
                    Channels::Stereo,
                ),
                "Vorbis/~192",
                "Vorbis · ~192 kbps · 44.1 kHz · Stereo",
            ),
            (
                props(
                    Codec::Flac,
                    Some(1011),
                    Unknown,
                    44_100,
                    Some(16),
                    Channels::Stereo,
                ),
                "FLAC/16·44.1k",
                "FLAC · 16-bit · 44.1 kHz · Stereo · 1,011 kbps",
            ),
            (
                props(
                    Codec::Alac,
                    Some(1011),
                    Unknown,
                    44_100,
                    Some(16),
                    Channels::Stereo,
                ),
                "ALAC/16·44.1k",
                "ALAC · 16-bit · 44.1 kHz · Stereo · 1,011 kbps",
            ),
            (
                props(
                    Codec::Wav,
                    Some(4608),
                    Constant,
                    96_000,
                    Some(24),
                    Channels::Stereo,
                ),
                "WAV/24·96k",
                "WAV · PCM 24-bit · 96 kHz · Stereo",
            ),
            (
                props(
                    Codec::Aiff,
                    None,
                    Unknown,
                    96_000,
                    Some(24),
                    Channels::Stereo,
                ),
                "AIFF/24·96k",
                "AIFF · PCM 24-bit · 96 kHz · Stereo",
            ),
        ];
        for (properties, short, long) in rows {
            assert_eq!(properties.short(), short);
            assert_eq!(properties.long(), long);
        }
    }

    #[test]
    fn missing_fields_drop_out_with_their_separators() {
        assert_eq!(AudioProperties::new(Codec::Flac).short(), "FLAC");
        assert_eq!(AudioProperties::new(Codec::Flac).long(), "FLAC");
        assert_eq!(AudioProperties::new(Codec::Mp3).short(), "MP3");
        let rate_only = AudioProperties {
            sample_rate: Some(48_000),
            ..AudioProperties::new(Codec::Flac)
        };
        assert_eq!(rate_only.short(), "FLAC/48k");
        assert_eq!(rate_only.long(), "FLAC · 48 kHz");
        let mode_only = AudioProperties {
            bitrate_mode: BitrateMode::Variable,
            ..AudioProperties::new(Codec::Mp3)
        };
        assert_eq!(mode_only.short(), "MP3-VBR");
        assert_eq!(mode_only.long(), "MP3 · VBR");
        let other = AudioProperties {
            bitrate_kbps: Some(900),
            channels: Some(Channels::from_count(6)),
            ..AudioProperties::new(Codec::Other("WavPack".to_owned()))
        };
        assert_eq!(other.short(), "WavPack/900");
        assert_eq!(other.long(), "WavPack · 900 kbps · 5.1");
    }

    #[test]
    fn aac_profiles() {
        let he = AudioProperties::new(Codec::Aac(AacProfile::He));
        assert_eq!(
            (he.short(), he.long()),
            ("AAC".to_owned(), "HE-AAC".to_owned())
        );
        assert_eq!(Codec::Aac(AacProfile::HeV2).long_name(), "HE-AACv2");
        assert_eq!(Codec::Aac(AacProfile::Unknown).long_name(), "AAC");
    }

    #[test]
    fn sample_rates() {
        assert_eq!(khz(44_100), "44.1");
        assert_eq!(khz(48_000), "48");
        assert_eq!(khz(22_050), "22.05");
        assert_eq!(khz(11_025), "11.025");
        assert_eq!(khz(352_800), "352.8");
    }

    #[test]
    fn channels() {
        assert_eq!(Channels::from_count(1), Channels::Mono);
        assert_eq!(Channels::from_count(2), Channels::Stereo);
        assert_eq!(Channels::JointStereo.count(), 2);
        assert_eq!(Channels::from_count(8).to_string(), "7.1");
        assert_eq!(Channels::from_count(3).to_string(), "3 channels");
        assert!(Codec::Alac.is_lossless() && !Codec::Opus.is_lossless());
    }
}
