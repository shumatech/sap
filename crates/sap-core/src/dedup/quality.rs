// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Which copy of a track to show (DESIGN.md §3.10's quality ranking).
//!
//! Copies are compared step by step, and the first step that tells them apart picks the winner:
//!
//! | Step | Rule |
//! |---|---|
//! | 1 | Lossless beats lossy. |
//! | 2a | Lossless: higher bit depth, then higher sample rate. |
//! | 2b | Lossy: higher effective bitrate (bitrate × codec factor), within 10 % counting as a tie. |
//! | 3 | Codec preference: FLAC > ALAC > AIFF > WAV, and Opus > AAC > Vorbis > MP3. |
//! | 4 | Source priority: higher in the Sources list. |
//! | 5 | More complete tags, plus available artwork. |
//! | 6 | Path, alphabetically. |
//!
//! The 10 % tie isn't transitive (245 ties 260, 260 ties 280, but 245 doesn't tie 280), so
//! copies aren't compared in pairs. Each step keeps every copy that ties with the best one, which
//! makes the choice independent of the order the copies come in.

use crate::model::{AudioProperties, Codec, Locator, Track};

/// How much more efficient a codec is than MP3 at the same bitrate, in tenths: AAC-LC 256 kbps
/// counts as about 333 kbps of MP3. Conservative, from public listening tests.
pub const CODEC_FACTORS: [(&str, u32); 4] =
    [("MP3", 10), ("AAC", 13), ("Vorbis", 13), ("Opus", 16)];

/// Lossy bitrates closer than this to the best count as a tie (step 2b), in percent.
pub const TIE_PERCENT: u64 = 10;

/// A codec's factor in tenths; codecs without one count as MP3.
fn factor(codec: &Codec) -> u32 {
    CODEC_FACTORS
        .iter()
        .find(|(name, _)| *name == codec.short_name())
        .map_or(10, |(_, factor)| *factor)
}

/// The codec preference of step 3; higher is better. Lossless and lossy are never compared here.
fn codec_rank(codec: &Codec) -> u8 {
    match codec {
        Codec::Flac | Codec::Opus => 4,
        Codec::Alac | Codec::Aac(_) => 3,
        Codec::Aiff | Codec::Vorbis => 2,
        Codec::Wav | Codec::Mp3 => 1,
        Codec::Other(_) => 0,
    }
}

/// A copy's audio quality: steps 1–3 of the ranking. Its order is total, with no tie band, so it
/// suits sorting and the database's `quality` column; [`pick_preferred`] applies the tie band.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct QualityScore {
    /// Lossless beats lossy.
    pub lossless: bool,
    /// Bit depth, for lossless copies.
    pub bit_depth: u8,
    /// Sample rate in Hz, for lossless copies.
    pub sample_rate: u32,
    /// Bitrate × codec factor in kbit/s, for lossy copies.
    pub effective_kbps: u32,
    /// The codec preference.
    pub codec_rank: u8,
}

impl QualityScore {
    /// The score of a copy with these properties. Unknown values count as zero.
    #[must_use]
    pub fn of(audio: &AudioProperties) -> Self {
        let lossless = audio.codec.is_lossless();
        let effective =
            u64::from(audio.bitrate_kbps.unwrap_or(0)) * u64::from(factor(&audio.codec)) / 10;
        Self {
            lossless,
            bit_depth: if lossless {
                audio.bit_depth.unwrap_or(0)
            } else {
                0
            },
            sample_rate: if lossless {
                audio.sample_rate.unwrap_or(0)
            } else {
                0
            },
            effective_kbps: if lossless {
                0
            } else {
                u32::try_from(effective).unwrap_or(u32::MAX)
            },
            codec_rank: codec_rank(&audio.codec),
        }
    }

    /// The score as one sortable number for the database: higher is better.
    #[must_use]
    pub fn as_i64(self) -> i64 {
        let value = (u64::from(self.lossless) << 62)
            | (u64::from(self.bit_depth) << 54)
            | (u64::from(self.sample_rate.min(0x3F_FFFF)) << 32)
            | (u64::from(self.effective_kbps.min(0xFF_FFFF)) << 8)
            | u64::from(self.codec_rank);
        i64::try_from(value).unwrap_or(i64::MAX)
    }
}

/// One copy of a track, as the ranking sees it.
#[derive(Debug, Clone, Copy)]
pub struct Candidate<'a> {
    /// Its encoding.
    pub audio: &'a AudioProperties,
    /// Its source's position in the Sources list: lower is higher in the list.
    pub source_priority: u32,
    /// How complete its tags are (see [`tag_completeness`]).
    pub completeness: u32,
    /// Where it lives.
    pub locator: &'a Locator,
}

/// How many core fields are filled in, plus one for available artwork (step 5).
#[must_use]
pub fn tag_completeness(track: &Track, has_artwork: bool) -> u32 {
    let filled = [
        track.title.is_some(),
        track.artist.is_some(),
        track.album_artist.is_some(),
        track.album.is_some(),
        !track.genres.is_empty(),
        track.year.is_some(),
        track.track_no.is_some(),
        track.disc_no.is_some(),
        has_artwork,
    ];
    u32::try_from(filled.iter().filter(|&&filled| filled).count()).unwrap_or(0)
}

/// The preferred copy, by the full ranking: an index into `copies`, or `None` if there are none.
/// The choice doesn't depend on the order of `copies`.
#[must_use]
pub fn pick_preferred(copies: &[Candidate<'_>]) -> Option<usize> {
    let scores: Vec<QualityScore> = copies
        .iter()
        .map(|copy| QualityScore::of(copy.audio))
        .collect();
    let mut left: Vec<usize> = (0..copies.len()).collect();
    // Keeps the copies whose `key` is the best.
    let keep_best = |left: &mut Vec<usize>, key: &dyn Fn(usize) -> u64| {
        let best = left.iter().map(|&index| key(index)).max().unwrap_or(0);
        left.retain(|&index| key(index) == best);
    };
    // Step 1: lossless beats lossy.
    keep_best(&mut left, &|index| u64::from(scores[index].lossless));
    if left.first().is_some_and(|&index| scores[index].lossless) {
        // Step 2a: bit depth, then sample rate.
        keep_best(&mut left, &|index| u64::from(scores[index].bit_depth));
        keep_best(&mut left, &|index| u64::from(scores[index].sample_rate));
    } else {
        // Step 2b: effective bitrate, with copies within 10 % of the best tying.
        let best = left
            .iter()
            .map(|&index| u64::from(scores[index].effective_kbps))
            .max()
            .unwrap_or(0);
        left.retain(|&index| {
            let effective = u64::from(scores[index].effective_kbps);
            (best - effective) * 100 < best * TIE_PERCENT || effective == best
        });
    }
    // Step 3: codec preference.
    keep_best(&mut left, &|index| u64::from(scores[index].codec_rank));
    // Step 4: higher in the Sources list.
    keep_best(&mut left, &|index| {
        u64::from(u32::MAX - copies[index].source_priority)
    });
    // Step 5: more complete tags.
    keep_best(&mut left, &|index| u64::from(copies[index].completeness));
    // Step 6: the path, alphabetically.
    left.into_iter().min_by(|&a, &b| {
        copies[a]
            .locator
            .cmp(copies[b].locator)
            .then_with(|| a.cmp(&b))
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use proptest::prelude::*;

    use super::*;
    use crate::model::{AacProfile, BitrateMode, Channels};

    fn lossless(codec: Codec, bits: u8, rate: u32) -> AudioProperties {
        AudioProperties {
            bit_depth: Some(bits),
            sample_rate: Some(rate),
            channels: Some(Channels::Stereo),
            ..AudioProperties::new(codec)
        }
    }

    fn lossy(codec: Codec, kbps: u32, mode: BitrateMode) -> AudioProperties {
        AudioProperties {
            bitrate_kbps: Some(kbps),
            bitrate_mode: mode,
            sample_rate: Some(44_100),
            ..AudioProperties::new(codec)
        }
    }

    fn aac(kbps: u32) -> AudioProperties {
        lossy(Codec::Aac(AacProfile::Lc), kbps, BitrateMode::Unknown)
    }

    fn mp3(kbps: u32) -> AudioProperties {
        lossy(Codec::Mp3, kbps, BitrateMode::Constant)
    }

    struct Copy {
        audio: AudioProperties,
        priority: u32,
        completeness: u32,
        locator: Locator,
    }

    fn copy(audio: AudioProperties, path: &str) -> Copy {
        Copy {
            audio,
            priority: 0,
            completeness: 5,
            locator: Locator::File(PathBuf::from(path)),
        }
    }

    fn winner(copies: &[Copy]) -> String {
        let candidates: Vec<Candidate<'_>> = copies
            .iter()
            .map(|copy| Candidate {
                audio: &copy.audio,
                source_priority: copy.priority,
                completeness: copy.completeness,
                locator: &copy.locator,
            })
            .collect();
        let index = pick_preferred(&candidates).unwrap();
        copies[index].locator.to_string()
    }

    /// The worked examples in DESIGN.md §3.10.
    #[test]
    fn the_worked_examples() {
        assert_eq!(
            winner(&[
                copy(lossless(Codec::Flac, 16, 44_100), "/flac"),
                copy(mp3(320), "/mp3")
            ]),
            "/flac",
            "1: lossless"
        );
        assert_eq!(
            winner(&[
                copy(lossless(Codec::Flac, 16, 44_100), "/16"),
                copy(lossless(Codec::Flac, 24, 96_000), "/24")
            ]),
            "/24",
            "2a: bit depth"
        );
        assert_eq!(
            winner(&[copy(mp3(320), "/mp3"), copy(aac(256), "/aac")]),
            "/aac",
            "2b ties, 3: AAC"
        );
        assert_eq!(
            winner(&[
                copy(lossy(Codec::Opus, 96, BitrateMode::Unknown), "/opus"),
                copy(lossy(Codec::Mp3, 245, BitrateMode::Variable), "/mp3"),
            ]),
            "/mp3",
            "2b: 245 > 154"
        );
        let mut home = copy(mp3(320), "/zzz/home");
        let nas = Copy {
            priority: 1,
            ..copy(mp3(320), "/aaa/nas")
        };
        home.priority = 0;
        assert_eq!(
            winner(&[nas, home]),
            "/zzz/home",
            "4: ~/Music is higher in Sources"
        );
    }

    /// One case per row of the ranking table.
    #[test]
    fn each_rule() {
        // 2a: the sample rate decides when the bit depth ties.
        assert_eq!(
            winner(&[
                copy(lossless(Codec::Flac, 24, 48_000), "/48"),
                copy(lossless(Codec::Flac, 24, 96_000), "/96")
            ]),
            "/96"
        );
        // 2b: VBR noise within 10 % doesn't decide; the codec then does.
        assert_eq!(
            winner(&[
                copy(lossy(Codec::Mp3, 251, BitrateMode::Variable), "/mp3"),
                copy(lossy(Codec::Vorbis, 190, BitrateMode::Variable), "/vorbis"),
            ]),
            "/vorbis"
        );
        // 3: codec preference among lossless.
        let flac = copy(lossless(Codec::Flac, 16, 44_100), "/z-flac");
        let alac = copy(lossless(Codec::Alac, 16, 44_100), "/y-alac");
        let aiff = copy(lossless(Codec::Aiff, 16, 44_100), "/x-aiff");
        let wav = copy(lossless(Codec::Wav, 16, 44_100), "/w-wav");
        assert_eq!(winner(&[wav, aiff, alac, flac]), "/z-flac");
        let alac = copy(lossless(Codec::Alac, 16, 44_100), "/y-alac");
        let aiff = copy(lossless(Codec::Aiff, 16, 44_100), "/x-aiff");
        assert_eq!(winner(&[aiff, alac]), "/y-alac");
        // 3: and among lossy, at tied effective bitrates.
        assert_eq!(
            winner(&[
                copy(aac(160), "/aac"),
                copy(lossy(Codec::Opus, 130, BitrateMode::Unknown), "/opus")
            ]),
            "/opus"
        );
        // 5: more complete tags.
        let sparse = Copy {
            completeness: 3,
            ..copy(mp3(320), "/a")
        };
        assert_eq!(winner(&[sparse, copy(mp3(320), "/b")]), "/b");
        // 6: the path.
        assert_eq!(winner(&[copy(mp3(320), "/b"), copy(mp3(320), "/a")]), "/a");
        assert_eq!(pick_preferred(&[]), None);
    }

    #[test]
    fn quality_always_beats_source_priority() {
        let nas = Copy {
            priority: 5,
            ..copy(lossless(Codec::Flac, 16, 44_100), "/nas")
        };
        assert_eq!(winner(&[copy(mp3(320), "/local"), nas]), "/nas");
    }

    #[test]
    fn the_tie_band_is_measured_from_the_best() {
        // 245 is within 10 % of 260, and 260 of 280, but 245 isn't within 10 % of 280.
        let copies = [
            copy(lossy(Codec::Mp3, 245, BitrateMode::Variable), "/245"),
            copy(lossy(Codec::Mp3, 280, BitrateMode::Variable), "/280"),
            copy(lossy(Codec::Mp3, 260, BitrateMode::Variable), "/260"),
        ];
        // 260 ties with the best (280), and wins on the path.
        assert_eq!(winner(&copies), "/260");
    }

    #[test]
    fn scores_sort_like_steps_one_to_three() {
        let flac16 = QualityScore::of(&lossless(Codec::Flac, 16, 44_100));
        let flac24 = QualityScore::of(&lossless(Codec::Flac, 24, 96_000));
        let wav24 = QualityScore::of(&lossless(Codec::Wav, 24, 96_000));
        let aac256 = QualityScore::of(&aac(256));
        let mp3_320 = QualityScore::of(&mp3(320));
        assert_eq!(aac256.effective_kbps, 332);
        let mut scores = vec![mp3_320, flac24, aac256, wav24, flac16];
        scores.sort();
        assert_eq!(scores, vec![mp3_320, aac256, flac16, wav24, flac24]);
        let mut numbers: Vec<i64> = vec![mp3_320, flac24, aac256, wav24, flac16]
            .into_iter()
            .map(QualityScore::as_i64)
            .collect();
        numbers.sort_unstable();
        assert_eq!(
            numbers,
            scores
                .iter()
                .map(|score| score.as_i64())
                .collect::<Vec<_>>()
        );
        // Unknown values count as zero.
        assert_eq!(
            QualityScore::of(&AudioProperties::new(Codec::Mp3)).effective_kbps,
            0
        );
    }

    #[test]
    fn completeness_counts_fields_and_artwork() {
        let mut track = Track::untagged(Locator::File(PathBuf::from("/a")), mp3(320));
        assert_eq!(tag_completeness(&track, false), 0);
        track.title = Some("T".to_owned());
        track.year = Some(1999);
        assert_eq!(tag_completeness(&track, true), 3);
    }

    fn audio() -> impl Strategy<Value = AudioProperties> {
        let lossless = (
            prop::sample::select(vec![Codec::Flac, Codec::Alac, Codec::Wav, Codec::Aiff]),
            prop::sample::select(vec![16_u8, 24]),
            prop::sample::select(vec![44_100_u32, 48_000, 96_000]),
        )
            .prop_map(|(codec, bits, rate)| super::tests::lossless(codec, bits, rate));
        let lossy = (
            prop::sample::select(vec![
                Codec::Mp3,
                Codec::Aac(AacProfile::Lc),
                Codec::Vorbis,
                Codec::Opus,
            ]),
            96..330_u32,
        )
            .prop_map(|(codec, kbps)| lossy(codec, kbps, BitrateMode::Variable));
        prop_oneof![lossless, lossy]
    }

    proptest! {
        #[test]
        fn one_copy_wins_whatever_the_order(
            copies in prop::collection::vec((audio(), 0..3_u32, 0..9_u32), 1..8),
            rotation in 0..8_usize,
        ) {
            let copies: Vec<Copy> = copies
                .into_iter()
                .enumerate()
                .map(|(index, (audio, priority, completeness))| Copy {
                    audio,
                    priority,
                    completeness,
                    locator: Locator::File(PathBuf::from(format!("/{index}"))),
                })
                .collect();
            let first = winner(&copies);
            let mut reordered = copies;
            reordered.reverse();
            let len = reordered.len();
            reordered.rotate_left(rotation % len);
            prop_assert_eq!(winner(&reordered), first);
        }
    }
}
