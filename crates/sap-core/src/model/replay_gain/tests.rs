// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use super::*;
use GainSource::{Album, Track};

const TAGGED: ReplayGain = ReplayGain {
    track: Some(-6.0),
    album: Some(-8.0),
    track_peak: Some(0.9),
    album_peak: Some(0.95),
};

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

#[test]
fn each_mode_takes_its_own_gain_else_the_others() {
    let applied = |gains: ReplayGain, mode| {
        gains
            .applied(mode)
            .map(|applied| (applied.db, applied.source, applied.fallback))
    };
    assert_eq!(applied(TAGGED, GainMode::Track), Some((-6.0, Track, false)));
    assert_eq!(applied(TAGGED, GainMode::Album), Some((-8.0, Album, false)));
    assert_eq!(applied(TAGGED, GainMode::Off), None);
    let track_only = ReplayGain {
        album: None,
        ..TAGGED
    };
    assert_eq!(
        applied(track_only, GainMode::Album),
        Some((-6.0, Track, true))
    );
    let album_only = ReplayGain {
        track: None,
        ..TAGGED
    };
    assert_eq!(
        applied(album_only, GainMode::Track),
        Some((-8.0, Album, true))
    );
    for mode in [GainMode::Off, GainMode::Track, GainMode::Album] {
        assert_eq!(applied(ReplayGain::default(), mode), None, "{mode:?}");
        assert!(close(ReplayGain::default().factor(mode), 1.0), "{mode:?}");
    }
}

#[test]
fn gains_become_factors() {
    assert!(close(TAGGED.factor(GainMode::Track), 0.501_187)); // -6 dB
    assert!(close(TAGGED.factor(GainMode::Off), 1.0));
    let boost = ReplayGain {
        track: Some(6.0),
        track_peak: Some(0.25),
        ..ReplayGain::default()
    };
    assert!(close(boost.factor(GainMode::Track), 1.995_262)); // +6 dB
}

#[test]
fn the_peak_caps_a_gain_that_would_clip() {
    // Peak 0.5 leaves 6.02 dB of headroom: +9 dB is cut to that, +3 dB isn't.
    let loud = |db| ReplayGain {
        track: Some(db),
        track_peak: Some(0.5),
        ..ReplayGain::default()
    };
    let applied = loud(9.0).applied(GainMode::Track).unwrap();
    assert!(applied.capped);
    assert!(close(applied.db, 6.0206));
    assert!(
        close(applied.factor() * 0.5, 1.0),
        "the peak lands at full scale"
    );
    let applied = loud(3.0).applied(GainMode::Track).unwrap();
    assert!(!applied.capped);
    assert!(close(applied.db, 3.0));
    // A peak over full scale (a true peak, a lossy file) lowers even a cut.
    let hot = ReplayGain {
        album: Some(-1.0),
        album_peak: Some(1.2),
        ..ReplayGain::default()
    };
    let applied = hot.applied(GainMode::Album).unwrap();
    assert!(applied.capped);
    assert!(close(applied.factor() * 1.2, 1.0));
}

#[test]
fn the_peak_that_goes_with_the_gain_is_the_one_used() {
    // The album's gain with the album's peak, even falling back from track mode.
    let gains = ReplayGain {
        track: None,
        album: Some(4.0),
        track_peak: Some(0.1),
        album_peak: Some(0.8),
    };
    let applied = gains.applied(GainMode::Track).unwrap();
    assert!(
        applied.capped,
        "capped by the album's 0.8, not the track's 0.1"
    );
    assert!(close(applied.db, 1.9382));
}

#[test]
fn without_a_peak_a_cut_applies_and_a_boost_is_held_at_zero() {
    let opus = |db| ReplayGain {
        track: Some(db),
        ..ReplayGain::default()
    };
    let cut = opus(-5.0).applied(GainMode::Track).unwrap();
    assert!(close(cut.db, -5.0) && !cut.capped);
    let boost = opus(5.0).applied(GainMode::Track).unwrap();
    assert!(close(boost.db, 0.0) && boost.capped);
    assert!(close(boost.factor(), 1.0));
}
