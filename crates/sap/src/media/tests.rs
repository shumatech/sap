// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::sync::Arc;

use sap_core::model::{AudioProperties, Codec, Locator, Track};
use sap_core::queue::{PlayQueue, QueueOp};

use super::*;

fn secs(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

/// A queue of one tagged track, and its entry.
fn queued() -> (PlayQueue, EntryId) {
    let mut track = Track::untagged(
        Locator::File("/music/Rush/Moving Pictures/02 Red Barchetta.flac".into()),
        AudioProperties::new(Codec::Flac),
    );
    track.title = Some("Red Barchetta".into());
    track.artist = Some("Rush".into());
    track.artists = vec!["Rush".into()];
    track.album = Some("Moving Pictures".into());
    track.album_artist = Some("Rush".into());
    track.track_no = Some(2);
    track.disc_no = Some(1);
    track.genres = vec!["Rock".into()];
    track.duration = Some(secs(370));
    let mut queue = PlayQueue::new();
    let ids = queue.apply(QueueOp::Append(vec![Arc::new(track)]));
    (queue, ids[0])
}

/// An entry other than [`queued`]'s.
fn another_entry() -> EntryId {
    let (mut queue, _) = queued();
    let track = Arc::clone(&queue.entries()[0].track);
    queue.apply(QueueOp::Append(vec![track]))[0]
}

fn status(state: PlayState, entry: Option<EntryId>, position: u64) -> PlayerStatus {
    PlayerStatus {
        state,
        entry,
        position: secs(position),
        duration: Some(secs(370)),
        volume: 80,
        muted: false,
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "compared with what `MediaEvent::intent` returns"
)]
fn transport(transport: Transport) -> Option<Intent> {
    Some(Intent::Transport(transport))
}

#[test]
fn events_are_the_intents_their_keys_would_be() {
    let (_, entry) = queued();
    let playing = status(PlayState::Playing, Some(entry), 100);
    let paused = status(PlayState::Paused, Some(entry), 100);
    let stopped = status(PlayState::Stopped, None, 0);
    let play_pause = transport(Transport::PlayPause);
    assert_eq!(MediaEvent::Play.intent(&playing, false), None);
    assert_eq!(MediaEvent::Play.intent(&paused, false), play_pause);
    assert_eq!(MediaEvent::Play.intent(&stopped, false), play_pause);
    assert_eq!(MediaEvent::Pause.intent(&playing, false), play_pause);
    assert_eq!(MediaEvent::Pause.intent(&paused, false), None);
    assert_eq!(MediaEvent::Pause.intent(&stopped, false), None);
    assert_eq!(MediaEvent::PlayPause.intent(&paused, false), play_pause);
    assert_eq!(
        MediaEvent::Stop.intent(&playing, false),
        transport(Transport::Stop)
    );
    assert_eq!(
        MediaEvent::Next.intent(&stopped, false),
        transport(Transport::Next)
    );
    assert_eq!(
        MediaEvent::Previous.intent(&playing, false),
        transport(Transport::Previous)
    );
    assert_eq!(
        MediaEvent::SetVolume(130).intent(&playing, false),
        transport(Transport::SetVolume(100))
    );
    assert_eq!(
        MediaEvent::SetRepeat(RepeatMode::One).intent(&playing, false),
        transport(Transport::SetRepeat(RepeatMode::One))
    );
    assert_eq!(MediaEvent::Quit.intent(&playing, false), Some(Intent::Quit));
    // Raise shows the full screen, from inline only.
    assert_eq!(
        MediaEvent::Raise.intent(&playing, true),
        Some(Intent::ToggleDisplay)
    );
    assert_eq!(MediaEvent::Raise.intent(&playing, false), None);
}

#[test]
fn seeks_stay_inside_the_track_playing() {
    let (_, entry) = queued();
    let playing = status(PlayState::Playing, Some(entry), 100);
    let by = |forward, seconds| MediaEvent::SeekBy {
        forward,
        by: secs(seconds),
    };
    assert_eq!(
        by(true, 30).intent(&playing, false),
        transport(Transport::SeekTo(secs(130)))
    );
    assert_eq!(
        by(false, 30).intent(&playing, false),
        transport(Transport::SeekTo(secs(70)))
    );
    assert_eq!(
        by(false, 300).intent(&playing, false),
        transport(Transport::SeekTo(Duration::ZERO))
    );
    assert_eq!(
        by(true, 270).intent(&playing, false),
        transport(Transport::Next),
        "past the end is the next track"
    );
    let set = |entry, seconds| MediaEvent::SetPosition {
        entry,
        to: secs(seconds),
    };
    assert_eq!(
        set(entry, 200).intent(&playing, false),
        transport(Transport::SeekTo(secs(200)))
    );
    assert_eq!(
        set(entry, 371).intent(&playing, false),
        None,
        "past the end"
    );
    let other = another_entry();
    assert_eq!(
        set(other, 200).intent(&playing, false),
        None,
        "not the entry playing"
    );
    // Nothing loaded, nothing to seek.
    let stopped = status(PlayState::Stopped, None, 0);
    assert_eq!(by(true, 30).intent(&stopped, false), None);
    assert_eq!(set(entry, 10).intent(&stopped, false), None);
}

/// The UI state with `repeat`.
fn repeat(repeat: RepeatMode) -> UiState {
    UiState {
        repeat,
        ..UiState::default()
    }
}

#[test]
fn the_state_shows_the_track_and_what_can_be_done() {
    let (queue, entry) = queued();
    let heard = &queue.entries()[0];
    let state = MediaState::new(
        &status(PlayState::Playing, Some(entry), 100),
        Some(heard),
        None,
        &repeat(RepeatMode::All),
        true,
    );
    assert_eq!(
        state,
        MediaState {
            status: MediaStatus::Playing,
            track: Some(MediaTrack {
                entry,
                title: "Red Barchetta".into(),
                artists: vec!["Rush".into()],
                album: Some("Moving Pictures".into()),
                album_artist: Some("Rush".into()),
                track_no: Some(2),
                disc_no: Some(1),
                genres: vec!["Rock".into()],
                length: Some(secs(370)),
                file: Some("/music/Rush/Moving Pictures/02 Red Barchetta.flac".into()),
            }),
            volume: 80,
            repeat: RepeatMode::All,
            can_play: true,
            can_seek: true,
        }
    );
    // Muted, the volume is 0.
    let mut muted = status(PlayState::Paused, Some(entry), 100);
    muted.muted = true;
    let state = MediaState::new(&muted, Some(heard), None, &UiState::default(), true);
    assert_eq!((state.status, state.volume), (MediaStatus::Paused, 0));
    // Stopped: the entry that plays next, and nothing to seek.
    let state = MediaState::new(
        &status(PlayState::Stopped, None, 0),
        None,
        Some(heard),
        &UiState::default(),
        true,
    );
    assert_eq!(state.status, MediaStatus::Stopped);
    assert_eq!(state.track.map(|track| track.entry), Some(entry));
    assert!(state.can_play && !state.can_seek);
    // An empty queue: nothing at all.
    let state = MediaState::new(
        &status(PlayState::Stopped, None, 0),
        None,
        None,
        &UiState::default(),
        false,
    );
    assert_eq!((state.track, state.can_play), (None, false));
}

#[test]
fn an_untagged_track_is_known_by_its_file() {
    let mut queue = PlayQueue::new();
    let track = Track::untagged(
        Locator::File("/music/odd/take 3.flac".into()),
        AudioProperties::new(Codec::Flac),
    );
    queue.apply(QueueOp::Append(vec![Arc::new(track)]));
    let track = MediaTrack::new(&queue.entries()[0], false);
    assert_eq!(track.title, "take 3");
    assert_eq!(track.artists, Vec::<String>::new());
    assert_eq!(track.album.as_deref(), Some("odd"));
}

#[test]
fn a_jump_in_the_position_is_a_seek_and_playing_on_is_not() {
    let (_, entry) = queued();
    let start = Instant::now();
    let at = |seconds| start + secs(seconds);
    let mut watch = SeekWatch::default();
    assert!(
        !watch.jumped(Some(entry), secs(10), true, at(0)),
        "the first isn't"
    );
    assert!(
        !watch.jumped(Some(entry), secs(15), true, at(5)),
        "five seconds on"
    );
    assert!(watch.jumped(Some(entry), secs(60), true, at(6)), "forward");
    assert!(watch.jumped(Some(entry), secs(20), true, at(7)), "back");
    // Paused, the position stays put unless it's moved.
    assert!(!watch.jumped(Some(entry), secs(20), false, at(30)));
    assert!(watch.jumped(Some(entry), secs(40), false, at(31)));
    // A new entry starts where it starts.
    let other = another_entry();
    assert!(!watch.jumped(Some(other), secs(0), true, at(32)));
    assert!(
        !watch.jumped(None, Duration::ZERO, false, at(33)),
        "stopped"
    );
    assert!(
        !watch.jumped(Some(other), secs(90), true, at(34)),
        "the first after stopping"
    );
}

#[test]
fn the_album_has_its_edition_as_sap_shows_it() {
    let mut queue = PlayQueue::new();
    let mut track = Track::untagged(
        Locator::File("/music/Iron Maiden/fotd/1.flac".into()),
        AudioProperties::new(Codec::Flac),
    );
    track.album = Some("Fear of the Dark".to_owned());
    track.edition = Some("2015 Remaster".to_owned());
    let mut shared = track.clone();
    shared.title_shared = true;
    queue.apply(QueueOp::Append(vec![Arc::new(track), Arc::new(shared)]));
    let album = |index: usize, show: bool| MediaTrack::new(&queue.entries()[index], show).album;
    assert_eq!(album(0, false).as_deref(), Some("Fear of the Dark"));
    assert_eq!(
        album(0, true).as_deref(),
        Some("Fear of the Dark (2015 Remaster)")
    );
    assert_eq!(
        album(1, false).as_deref(),
        Some("Fear of the Dark (2015 Remaster)"),
        "another album has its title"
    );
    let shown = |show_editions| {
        let ui = UiState {
            show_editions,
            ..UiState::default()
        };
        MediaState::new(
            &PlayerStatus::default(),
            None,
            Some(&queue.entries()[0]),
            &ui,
            true,
        )
        .track
        .and_then(|track| track.album)
    };
    assert_eq!(
        shown(true).as_deref(),
        Some("Fear of the Dark (2015 Remaster)"),
        "the setting reaches the controllers"
    );
}
