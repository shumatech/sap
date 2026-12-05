// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! A generated library for the performance workloads (DESIGN.md §7.7): any number of tracks,
//! the same rows for the same seed, and shaped like a real collection. Albums of 8–20 tracks
//! (some EPs and double albums), a few prolific artists and many with one album, compilations,
//! tracks with several artists, long and CJK names and the odd emoji, sort names, a range of
//! formats, and some albums also in a second source at a lower quality.
//!
//! [`SyntheticArt`] gives some of its albums and artists a cover.

use std::io::Cursor;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use image::codecs::jpeg::JpegEncoder;
use image::{ImageBuffer, Rgb};
use sap_core::model::{
    AacProfile, ArtKey, AudioProperties, BitrateMode, Channels, Codec, Locator, Track,
};
use sap_core::ports::{ArtError, ArtProvider, ChangeToken};

use super::{LibraryFixture, ok};
use crate::album::{self, VARIOUS_ARTISTS};

/// The generated library's sources.
pub const SYNTHETIC_SOURCES: [(&str, &str); 2] = [
    ("Music", "/synthetic/music"),
    ("Old MP3s", "/synthetic/mp3"),
];

/// The share of albums also in the second source, as 128 kbit/s MP3s, in percent.
const DUPLICATE_PERCENT: u64 = 6;

impl LibraryFixture {
    /// A generated library of `tracks` tracks, counting the duplicate copies, in the two
    /// [`SYNTHETIC_SOURCES`]. The same `tracks` and `seed` give the same rows.
    #[must_use]
    // A frame of its own, so a profile can leave the generation out (`cargo xtask profile`).
    #[inline(never)]
    pub fn synthetic(tracks: usize, seed: u64) -> Self {
        let mut library = Self::new();
        let sources = SYNTHETIC_SOURCES.map(|(name, location)| library.source(name, location));
        let mut generator = Generator::new(tracks, seed);
        let token = ChangeToken {
            size: 0,
            modified: SystemTime::UNIX_EPOCH,
        };
        let write = ok(library.db.write());
        let mut left = tracks;
        while left > 0 {
            let album = generator.album(left);
            let copy = (left - album.len() > album.len()
                && generator.rng.below(100) < DUPLICATE_PERCENT)
                .then(|| album.iter().map(lower_quality_copy).collect::<Vec<_>>());
            for (tracks, source) in [(Some(album), sources[0]), (copy, sources[1])] {
                let Some(tracks) = tracks else { continue };
                for (track, resolved) in tracks.iter().zip(album::resolve(&tracks)) {
                    ok(write.put_track(source, track, token, &resolved));
                }
                left -= tracks.len();
            }
        }
        ok(write.commit());
        library
    }
}

/// The copy of `track` in the second source: a 128 kbit/s MP3, so the first source's copy is
/// preferred.
fn lower_quality_copy(track: &Track) -> Track {
    let mut copy = track.clone();
    let path = track.locator.as_path().map(|path| {
        let relative = path.strip_prefix(SYNTHETIC_SOURCES[0].1).unwrap_or(path);
        PathBuf::from(SYNTHETIC_SOURCES[1].1)
            .join(relative)
            .with_extension("mp3")
    });
    if let Some(path) = path {
        copy.locator = Locator::File(path);
    }
    copy.audio = AudioProperties {
        bitrate_kbps: Some(128),
        bitrate_mode: BitrateMode::Constant,
        sample_rate: Some(44_100),
        bit_depth: None,
        channels: Some(Channels::JointStereo),
        ..AudioProperties::new(Codec::Mp3)
    };
    copy
}

/// `SplitMix64`: small, fast and the same everywhere, which is all a fixture needs.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number in `0..n`.
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    /// A number in `range`.
    fn within(&mut self, range: std::ops::RangeInclusive<u64>) -> u64 {
        range.start() + self.below(range.end() - range.start() + 1)
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[usize::try_from(self.below(items.len() as u64)).unwrap_or(0)]
    }

    /// Whether a `percent` chance came up.
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
}

const ONSETS: [&str; 24] = [
    "b", "c", "d", "f", "g", "h", "j", "k", "l", "m", "n", "p", "r", "s", "t", "v", "w", "z", "br",
    "ch", "st", "tr", "sh", "gl",
];
const VOWELS: [&str; 9] = ["a", "e", "i", "o", "u", "ai", "ou", "ea", "y"];
const CODAS: [&str; 10] = ["", "", "", "n", "r", "s", "l", "nd", "st", "x"];
const CJK: [char; 24] = [
    '東', '京', '夜', '空', '花', '火', '雨', '風', '海', '星', '光', '影', '音', '楽', '月', '夢',
    '青', '春', '森', '道', '心', '声', '時', '雪',
];
const EMOJI: [&str; 6] = ["🌙", "🔥", "✨", "🎸", "🌊", "💿"];
const GENRES: [&str; 30] = [
    "Rock",
    "Pop",
    "Jazz",
    "Blues",
    "Classical",
    "Electronic",
    "Ambient",
    "Hip-Hop",
    "R&B",
    "Soul",
    "Funk",
    "Folk",
    "Country",
    "Metal",
    "Punk",
    "Reggae",
    "Latin",
    "World",
    "Soundtrack",
    "Indie",
    "Alternative",
    "Progressive Rock",
    "Psychedelic",
    "Synthpop",
    "House",
    "Techno",
    "Drum & Bass",
    "Singer-Songwriter",
    "Gospel",
    "Live",
];

/// Makes the albums one at a time.
struct Generator {
    rng: Rng,
    /// The artists albums are credited to. A few have many albums; most have one or two.
    artists: Vec<Artist>,
}

struct Artist {
    name: String,
    /// `Beatles, The` for `The Beatles`, as some taggers write.
    sort: Option<String>,
}

impl Generator {
    fn new(tracks: usize, seed: u64) -> Self {
        let mut rng = Rng(seed);
        // About one album artist for every 40 tracks, as in a real collection.
        let count = (tracks / 40).max(4);
        let artists = (0..count)
            .map(|_| {
                let name = name(&mut rng, NameKind::Artist);
                let sort = name
                    .strip_prefix("The ")
                    .filter(|_| rng.chance(50))
                    .map(|rest| format!("{rest}, The"));
                Artist { name, sort }
            })
            .collect();
        Self { rng, artists }
    }

    /// The next album: at most `left` tracks, all of them when that's few.
    fn album(&mut self, left: usize) -> Vec<Track> {
        let rng = &mut self.rng;
        let wanted = if rng.chance(10) {
            rng.within(3..=6)
        } else {
            rng.within(8..=20)
        };
        let double = rng.chance(3);
        let wanted = usize::try_from(if double { wanted * 2 } else { wanted }).unwrap_or(10);
        let size = if left <= wanted + 2 {
            left
        } else {
            wanted.min(left)
        };
        // Skewed toward the first artists, so a few have many albums.
        let artist_count = self.artists.len() as u64;
        let scaled = rng.below(1 << 16);
        let index = usize::try_from((artist_count * scaled * scaled) >> 32).unwrap_or(0);
        let artist = &self.artists[index];
        let compilation = rng.chance(5);
        let album_title = name(rng, NameKind::Album);
        let year = i32::try_from(rng.within(1955..=2026)).unwrap_or(2000);
        let mut genres = vec![(*rng.pick(&GENRES)).to_owned()];
        if rng.chance(40) {
            genres.push((*rng.pick(&GENRES)).to_owned());
        }
        if rng.chance(10) {
            genres.push((*rng.pick(&GENRES)).to_owned());
        }
        genres.dedup();
        let audio = audio(rng);
        let extension = extension(&audio.codec);
        let folder_artist = if compilation {
            VARIOUS_ARTISTS
        } else {
            &artist.name
        };
        let folder = PathBuf::from(SYNTHETIC_SOURCES[0].1)
            .join(folder_artist.replace('/', "-"))
            .join(format!("{} ({year})", album_title.replace('/', "-")));
        let per_disc = if double { size.div_ceil(2) } else { size };
        (0..size)
            .map(|at| {
                let disc = u32::try_from(at / per_disc + 1).unwrap_or(1);
                let number = u32::try_from(at % per_disc + 1).unwrap_or(1);
                let title = name(rng, NameKind::Title);
                let mut artists = if compilation {
                    vec![
                        self.artists[usize::try_from(rng.below(artist_count)).unwrap_or(0)]
                            .name
                            .clone(),
                    ]
                } else {
                    vec![artist.name.clone()]
                };
                if rng.chance(8) {
                    let featured =
                        &self.artists[usize::try_from(rng.below(artist_count)).unwrap_or(0)];
                    if !artists.contains(&featured.name) {
                        artists.push(featured.name.clone());
                    }
                }
                let seconds = if rng.chance(2) {
                    rng.within(900..=1500)
                } else {
                    rng.within(90..=720)
                };
                let file = format!("{disc}-{number:02} {}.{extension}", title.replace('/', "-"));
                let mut track = Track::untagged(Locator::File(folder.join(file)), audio.clone());
                track.title = Some(title);
                track.artist = Some(artists.join("; "));
                track.artists = artists;
                track.album = Some(album_title.clone());
                track.year = Some(year);
                track.track_no = Some(number);
                track.track_total = u32::try_from(per_disc).ok();
                if double {
                    track.disc_no = Some(disc);
                    track.disc_total = Some(2);
                }
                track.genres.clone_from(&genres);
                track.duration = Some(Duration::from_secs(seconds));
                if compilation {
                    track.compilation = true;
                    track.album_artist = Some(VARIOUS_ARTISTS.to_owned());
                } else {
                    track.album_artist = Some(artist.name.clone());
                    track.sort_album_artist.clone_from(&artist.sort);
                }
                track
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
enum NameKind {
    Artist,
    Album,
    Title,
}

/// A made-up name: words of a few syllables, now and then long, in CJK, or with an emoji.
fn name(rng: &mut Rng, kind: NameKind) -> String {
    if rng.chance(4) {
        let length = rng.within(2..=6);
        return (0..length).map(|_| *rng.pick(&CJK)).collect();
    }
    let words = match kind {
        NameKind::Artist => rng.within(1..=3),
        NameKind::Album => rng.within(1..=4),
        NameKind::Title => rng.within(1..=5),
    };
    // Some names are long enough to be cut off in any pane.
    let words = if rng.chance(6) { words + 6 } else { words };
    let mut text: Vec<String> = (0..words).map(|_| word(rng)).collect();
    if matches!(kind, NameKind::Artist) && rng.chance(10) {
        text.insert(0, "The".to_owned());
    }
    if rng.chance(1) {
        text.push((*rng.pick(&EMOJI)).to_owned());
    }
    text.join(" ")
}

fn word(rng: &mut Rng) -> String {
    let syllables = rng.within(1..=3);
    let mut word = String::new();
    for _ in 0..syllables {
        word.push_str(rng.pick(&ONSETS));
        word.push_str(rng.pick(&VOWELS));
        word.push_str(rng.pick(&CODAS));
    }
    let mut chars = word.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// An album's encoding: mostly FLAC, then MP3, AAC and Opus.
fn audio(rng: &mut Rng) -> AudioProperties {
    let roll = rng.below(100);
    let stereo = Some(Channels::Stereo);
    if roll < 50 {
        let hi_res = rng.chance(30);
        AudioProperties {
            bitrate_kbps: Some(if hi_res { 2_900 } else { 900 }),
            bitrate_mode: BitrateMode::Variable,
            sample_rate: Some(if hi_res { 96_000 } else { 44_100 }),
            bit_depth: Some(if hi_res { 24 } else { 16 }),
            channels: stereo,
            ..AudioProperties::new(Codec::Flac)
        }
    } else if roll < 75 {
        let vbr = rng.chance(50);
        AudioProperties {
            bitrate_kbps: Some(if vbr { 245 } else { 320 }),
            bitrate_mode: if vbr {
                BitrateMode::Variable
            } else {
                BitrateMode::Constant
            },
            sample_rate: Some(44_100),
            channels: Some(Channels::JointStereo),
            ..AudioProperties::new(Codec::Mp3)
        }
    } else if roll < 90 {
        AudioProperties {
            bitrate_kbps: Some(256),
            bitrate_mode: BitrateMode::Variable,
            sample_rate: Some(44_100),
            channels: stereo,
            ..AudioProperties::new(Codec::Aac(AacProfile::Lc))
        }
    } else {
        AudioProperties {
            bitrate_kbps: Some(160),
            bitrate_mode: BitrateMode::Variable,
            sample_rate: Some(48_000),
            channels: stereo,
            ..AudioProperties::new(Codec::Opus)
        }
    }
}

fn extension(codec: &Codec) -> &'static str {
    match codec {
        Codec::Mp3 => "mp3",
        Codec::Aac(_) => "m4a",
        Codec::Opus => "opus",
        _ => "flac",
    }
}

/// Covers for a [`LibraryFixture::synthetic`] library: three albums in four have one, one artist
/// in three an image, and three files in four a folder image (the player's artwork). They're 600×600 JPEGs, as a typical `cover.jpg` is, made once, so
/// loading one costs no more than reading a file would.
pub struct SyntheticArt {
    covers: Vec<Vec<u8>>,
}

impl std::fmt::Debug for SyntheticArt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyntheticArt")
            .field("covers", &self.covers.len())
            .finish()
    }
}

impl Default for SyntheticArt {
    fn default() -> Self {
        Self::new()
    }
}

impl SyntheticArt {
    /// Eight covers, each its own colors.
    ///
    /// # Panics
    ///
    /// Encoding a cover fails, which would be a bug in the image crate.
    #[must_use]
    // A frame of its own, as `LibraryFixture::synthetic` is.
    #[inline(never)]
    pub fn new() -> Self {
        const SIDE: u32 = 600;
        let covers = (0..8u8)
            .map(|index| {
                let image = ImageBuffer::from_fn(SIDE, SIDE, |x, y| {
                    let shade = |value: u32| u8::try_from(value * 255 / SIDE).unwrap_or(u8::MAX);
                    Rgb([
                        shade(x).wrapping_add(index.wrapping_mul(31)),
                        shade(y),
                        shade(u32::midpoint(x, y)).wrapping_add(index.wrapping_mul(67)),
                    ])
                });
                let mut bytes = Cursor::new(Vec::new());
                if let Err(error) =
                    JpegEncoder::new_with_quality(&mut bytes, 85).encode_image(&image)
                {
                    panic!("synthetic cover: {error}");
                }
                bytes.into_inner()
            })
            .collect();
        Self { covers }
    }

    fn cover(&self, id: i64) -> Option<Vec<u8>> {
        let index = usize::try_from(id.unsigned_abs() % self.covers.len() as u64).ok()?;
        self.covers.get(index).cloned()
    }
}

impl ArtProvider for SyntheticArt {
    fn load(&self, key: &ArtKey) -> Result<Option<Vec<u8>>, ArtError> {
        Ok(match key {
            ArtKey::Album(album) if album.0 % 4 != 0 => self.cover(album.0),
            ArtKey::Artist(artist) if artist.0 % 3 == 0 => self.cover(artist.0 + 3),
            // The player's artwork: the file's folder image, three files in four.
            ArtKey::File(locator) => {
                let hash = locator.to_string().bytes().fold(0i64, |hash, byte| {
                    hash.wrapping_mul(31).wrapping_add(i64::from(byte))
                });
                (hash % 4 != 0).then(|| self.cover(hash)).flatten()
            }
            _ => None,
        })
    }
}
