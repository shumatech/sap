// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! ReplayGain (DESIGN.md §3.15): the gains and peaks a track's tags give, and the gain sap
//! applies from them in each mode.
//!
//! - `track` takes the track's gain, else the album's; `album` the album's, else the track's.
//! - The gain is capped so the peak that goes with it stays at or under full scale. Without a
//!   peak, a cut applies in full and a boost is capped at 0 dB.

#[cfg(test)]
mod tests;

/// ReplayGain, as the tags give it: gains in dB, and the peaks that go with them.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ReplayGain {
    /// Gain to normalize this track.
    pub track: Option<f32>,
    /// Gain to normalize the album as a whole.
    pub album: Option<f32>,
    /// The track's loudest sample, linear (1.0 is full scale).
    pub track_peak: Option<f32>,
    /// The album's loudest sample, linear.
    pub album_peak: Option<f32>,
}

/// Which ReplayGain values are applied (`playback.replaygain`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum GainMode {
    /// None.
    #[default]
    Off,
    /// Each track's own gain.
    Track,
    /// The album's gain, keeping the levels between its tracks.
    Album,
}

/// Which of a track's gains was used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GainSource {
    /// The track's.
    Track,
    /// The album's.
    Album,
}

/// The gain applied to a track: what [`ReplayGain::applied`] chose.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppliedGain {
    /// The gain in dB, after the cap.
    pub db: f32,
    /// The tag it came from.
    pub source: GainSource,
    /// Whether that's the other mode's gain, the mode's own being missing.
    pub fallback: bool,
    /// Whether the cap lowered it.
    pub capped: bool,
}

impl AppliedGain {
    /// The gain as a factor for the samples.
    #[must_use]
    pub fn factor(self) -> f32 {
        10_f32.powf(self.db / 20.0)
    }
}

impl ReplayGain {
    /// The gain `mode` applies, or `None` when it's off or there's no gain to apply.
    #[must_use]
    pub fn applied(&self, mode: GainMode) -> Option<AppliedGain> {
        let track = self
            .track
            .map(|db| (db, self.track_peak, GainSource::Track));
        let album = self
            .album
            .map(|db| (db, self.album_peak, GainSource::Album));
        let (own, other) = match mode {
            GainMode::Off => return None,
            GainMode::Track => (track, album),
            GainMode::Album => (album, track),
        };
        let fallback = own.is_none();
        let (db, peak, source) = own.or(other)?;
        // The most that keeps the peak at full scale; with no peak, no boost.
        let most = peak.map_or(0.0, |peak| -20.0 * peak.log10());
        Some(AppliedGain {
            db: db.min(most),
            source,
            fallback,
            capped: db > most,
        })
    }

    /// The factor for the samples in `mode`: 1.0 when it's off or there's no gain.
    #[must_use]
    pub fn factor(&self, mode: GainMode) -> f32 {
        self.applied(mode).map_or(1.0, AppliedGain::factor)
    }
}
