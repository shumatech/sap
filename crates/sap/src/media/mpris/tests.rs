// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::path::PathBuf;
use std::sync::Arc;

use sap_core::model::{AudioProperties, Codec, Locator, Track};
use sap_core::queue::{PlayQueue, QueueOp};

use super::*;
use crate::media::MediaTrack;

fn secs(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

/// A track of *Moving Pictures*, as shown.
fn shown() -> MediaTrack {
    let mut track = Track::untagged(
        Locator::File("/music/Rush/Moving Pictures/02 Red Barchetta.flac".into()),
        AudioProperties::new(Codec::Flac),
    );
    track.duration = Some(secs(370));
    let mut queue = PlayQueue::new();
    queue.apply(QueueOp::Append(vec![Arc::new(track)]));
    MediaTrack {
        title: "Red Barchetta".into(),
        artists: vec!["Rush".into()],
        album: Some("Moving Pictures".into()),
        album_artist: Some("Rush".into()),
        track_no: Some(2),
        disc_no: Some(1),
        genres: vec!["Rock".into(), "Progressive Rock".into()],
        ..MediaTrack::new(&queue.entries()[0], false)
    }
}

/// An entry other than [`shown`]'s: the second of a queue.
fn another_entry() -> EntryId {
    let track = Arc::new(Track::untagged(
        Locator::File("/music/other.flac".into()),
        AudioProperties::new(Codec::Flac),
    ));
    let mut queue = PlayQueue::new();
    queue.apply(QueueOp::Append(vec![Arc::clone(&track), track]))[1]
}

fn playing() -> MediaState {
    MediaState {
        status: MediaStatus::Playing,
        track: Some(shown()),
        volume: 80,
        repeat: RepeatMode::Off,
        can_play: true,
        can_seek: true,
    }
}

#[test]
fn the_metadata_is_the_tracks() {
    let state = playing();
    let entry = state.track.as_ref().unwrap().entry;
    let shown = metadata(&state, Some("file:///cache/art/0123.jpg"));
    assert_eq!(
        shown.trackid().map(|id| id.as_str().to_owned()),
        Some(format!("/org/sap/track/{}", entry.get()))
    );
    assert_eq!(shown.title(), Some("Red Barchetta"));
    assert_eq!(shown.artist(), Some(vec!["Rush".to_owned()]));
    assert_eq!(shown.album(), Some("Moving Pictures"));
    assert_eq!(shown.album_artist(), Some(vec!["Rush".to_owned()]));
    assert_eq!(shown.track_number(), Some(2));
    assert_eq!(shown.disc_number(), Some(1));
    assert_eq!(
        shown.genre(),
        Some(vec!["Rock".to_owned(), "Progressive Rock".to_owned()]),
        "every genre"
    );
    assert_eq!(shown.length(), Some(Time::from_secs(370)));
    assert_eq!(
        shown.url().as_deref(),
        Some("file:///music/Rush/Moving%20Pictures/02%20Red%20Barchetta.flac")
    );
    // Nothing shown: the no-track id alone.
    assert_eq!(
        shown.art_url().as_deref(),
        Some("file:///cache/art/0123.jpg")
    );
    assert_eq!(metadata(&state, None).art_url(), None, "no cover");
    let none = metadata(&MediaState::default(), None);
    assert_eq!(
        none.trackid().map(|id| id.as_str().to_owned()).as_deref(),
        Some(NO_TRACK)
    );
    assert_eq!(none.title(), None);
}

#[test]
fn what_a_url_cant_hold_is_percent_encoded() {
    assert_eq!(
        file_url(&PathBuf::from(
            "/m/AC/DC/Back In Black/01 Hells Bells#1?.mp3"
        )),
        "file:///m/AC/DC/Back%20In%20Black/01%20Hells%20Bells%231%3F.mp3"
    );
    assert_eq!(
        file_url(&PathBuf::from("/m/Björk/Jóga.flac")),
        "file:///m/Bj%C3%B6rk/J%C3%B3ga.flac",
        "UTF-8, byte by byte"
    );
    assert_eq!(file_url(&PathBuf::from("/a-b_c.d~e")), "file:///a-b_c.d~e");
}

#[test]
fn only_what_changed_is_signalled() {
    let before = playing();
    assert_eq!(
        changes(&before, &before, &metadata(&before, None)),
        Vec::new()
    );
    let paused = MediaState {
        status: MediaStatus::Paused,
        ..playing()
    };
    assert_eq!(
        changes(&before, &paused, &metadata(&paused, None)),
        [
            Property::PlaybackStatus(PlaybackStatus::Paused),
            Property::CanPause(true)
        ]
    );
    let stopped = MediaState {
        status: MediaStatus::Stopped,
        can_seek: false,
        ..playing()
    };
    assert_eq!(
        changes(&before, &stopped, &metadata(&stopped, None)),
        [
            Property::PlaybackStatus(PlaybackStatus::Stopped),
            Property::CanPause(false),
            Property::CanSeek(false),
        ]
    );
    let louder = MediaState {
        volume: 100,
        repeat: RepeatMode::One,
        ..playing()
    };
    assert_eq!(
        changes(&before, &louder, &metadata(&louder, None)),
        [
            Property::Volume(1.0),
            Property::LoopStatus(LoopStatus::Track)
        ]
    );
    let empty = MediaState::default();
    let changed = changes(&before, &empty, &metadata(&empty, None));
    assert!(changed.contains(&Property::Metadata(metadata(&empty, None))));
    assert!(changed.contains(&Property::CanPlay(false)));
    assert!(changed.contains(&Property::CanGoNext(false)));
}

#[test]
fn the_volume_and_loop_status_map_both_ways() {
    assert_eq!(percent(0.8), 80);
    assert_eq!(percent(0.004), 0);
    assert_eq!(percent(1.7), 100, "more than full is full");
    assert_eq!(percent(-1.0), 0);
    assert!((volume(80) - 0.8).abs() < f64::EPSILON);
    for repeat in [RepeatMode::Off, RepeatMode::All, RepeatMode::One] {
        assert_eq!(repeat_mode(loop_status(repeat)), repeat);
    }
    assert_eq!(loop_status(RepeatMode::All), LoopStatus::Playlist);
}

/// The cover of *Red Barchetta*'s file, and no other.
struct Cover;

impl ArtProvider for Cover {
    fn load(&self, _key: &ArtKey) -> Result<Option<Vec<u8>>, sap_core::ports::ArtError> {
        Ok(None)
    }

    fn file(&self, key: &ArtKey) -> Result<Option<PathBuf>, sap_core::ports::ArtError> {
        let barchetta = ArtKey::File(Locator::File(
            "/music/Rush/Moving Pictures/02 Red Barchetta.flac".into(),
        ));
        Ok((*key == barchetta).then(|| "/cache/sap/art/barchetta.jpg".into()))
    }
}

#[test]
fn the_cover_is_the_tracks_file_as_a_url() {
    let track = shown();
    assert_eq!(
        cover_url(&Cover, &track).as_deref(),
        Some("file:///cache/sap/art/barchetta.jpg")
    );
    let elsewhere = MediaTrack {
        file: Some("/music/elsewhere.flac".into()),
        ..shown()
    };
    assert_eq!(cover_url(&Cover, &elsewhere), None);
    let no_file = MediaTrack {
        file: None,
        ..shown()
    };
    assert_eq!(cover_url(&Cover, &no_file), None);
}

#[test]
fn a_cover_shows_only_with_its_track() {
    let shared = Shared::default();
    let state = playing();
    let entry = state.track.as_ref().unwrap().entry;
    *shared.state.lock().unwrap() = state;
    *shared.art.lock().unwrap() = Some((entry, "file:///a.jpg".into()));
    assert_eq!(
        shared.metadata().art_url().as_deref(),
        Some("file:///a.jpg")
    );
    // The UI has moved on before the thread looked the next one up.
    let mut next = playing();
    next.track.as_mut().unwrap().entry = another_entry();
    *shared.state.lock().unwrap() = next;
    assert_eq!(shared.metadata().art_url(), None);
}

/// The next media event sent to the app.
fn next_event(received: &Receiver<AppEvent>) -> MediaEvent {
    match received.recv_timeout(secs(5)) {
        Ok(AppEvent::Media(event)) => event,
        Ok(other) => panic!("not a media event: {other:?}"),
        Err(error) => panic!("no event: {error}"),
    }
}

/// The names on the bus that start with `prefix`, once one does.
async fn names(connection: &zbus::Connection, prefix: &str) -> Vec<String> {
    let bus = zbus::fdo::DBusProxy::new(connection).await.unwrap();
    for _ in 0..100 {
        let names: Vec<String> = bus
            .list_names()
            .await
            .unwrap()
            .into_iter()
            .map(|name| name.to_string())
            .filter(|name| name.starts_with(prefix))
            .collect();
        if !names.is_empty() {
            return names;
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("nothing on the bus called {prefix}…");
}

/// A controller's view of the player at `name`, read fresh each time.
async fn player<'a>(connection: &zbus::Connection, name: &'a str) -> zbus::Proxy<'a> {
    zbus::proxy::Builder::new(connection)
        .destination(name)
        .path("/org/mpris/MediaPlayer2")
        .interface("org.mpris.MediaPlayer2.Player")
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
        .unwrap()
}

#[test]
#[ignore = "needs a session bus of its own: `cargo xtask test --bus`"]
fn bus_controllers_see_the_track_and_drive_sap() {
    let (events, received) = mpsc::channel();
    let mut controls = MprisControls::start(events, Arc::new(Cover));
    let state = playing();
    controls.publish(&state);
    controls.position(secs(42));
    zbus::block_on(async {
        let connection = zbus::Connection::session().await.unwrap();
        let names = names(&connection, "org.mpris.MediaPlayer2.sap").await;
        assert_eq!(names, ["org.mpris.MediaPlayer2.sap"]);
        let player = player(&connection, &names[0]).await;
        let status: String = player.get_property("PlaybackStatus").await.unwrap();
        assert_eq!(status, "Playing");
        let position: i64 = player.get_property("Position").await.unwrap();
        assert_eq!(position, 42_000_000);
        let volume: f64 = player.get_property("Volume").await.unwrap();
        assert!((volume - 0.8).abs() < 1e-9);
        let metadata: std::collections::HashMap<String, zbus::OwnedVariant> =
            player.get_property("Metadata").await.unwrap();
        let title = String::try_from(metadata["xesam:title"].clone()).unwrap();
        assert_eq!(title, "Red Barchetta");
        let art = String::try_from(metadata["mpris:artUrl"].clone()).unwrap();
        assert_eq!(art, "file:///cache/sap/art/barchetta.jpg");
        let _: () = player.call("PlayPause", &()).await.unwrap();
        assert_eq!(next_event(&received), MediaEvent::PlayPause);
        let _: () = player.call("Seek", &(-5_000_000_i64)).await.unwrap();
        assert_eq!(
            next_event(&received),
            MediaEvent::SeekBy {
                forward: false,
                by: secs(5)
            }
        );
        let entry = state.track.as_ref().unwrap().entry;
        let id = zbus::ObjectPath::try_from(track_id(entry)).unwrap();
        let _: () = player
            .call("SetPosition", &(id, 90_000_000_i64))
            .await
            .unwrap();
        assert_eq!(
            next_event(&received),
            MediaEvent::SetPosition {
                entry,
                to: secs(90)
            }
        );
        player.set_property("Volume", 0.5_f64).await.unwrap();
        assert_eq!(next_event(&received), MediaEvent::SetVolume(50));
        player.set_property("LoopStatus", "Track").await.unwrap();
        assert_eq!(
            next_event(&received),
            MediaEvent::SetRepeat(RepeatMode::One)
        );
        // What it's told shows.
        controls.publish(&MediaState {
            status: MediaStatus::Paused,
            ..playing()
        });
        thread::sleep(Duration::from_millis(200));
        let status: String = player.get_property("PlaybackStatus").await.unwrap();
        assert_eq!(status, "Paused");
        // A second sap gets a name of its own.
        let (events, _received) = mpsc::channel();
        let _second = MprisControls::start(events, Arc::new(Cover));
        let mut both = Vec::new();
        for _ in 0..100 {
            both = self::names_now(&connection).await;
            if both.len() == 2 {
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(
            both,
            [
                "org.mpris.MediaPlayer2.sap".to_owned(),
                format!("org.mpris.MediaPlayer2.sap.instance{}", std::process::id()),
            ]
        );
    });
}

/// sap's names on the bus now, sorted.
async fn names_now(connection: &zbus::Connection) -> Vec<String> {
    let bus = zbus::fdo::DBusProxy::new(connection).await.unwrap();
    let mut names: Vec<String> = bus
        .list_names()
        .await
        .unwrap()
        .into_iter()
        .map(|name| name.to_string())
        .filter(|name| name.starts_with("org.mpris.MediaPlayer2.sap"))
        .collect();
    names.sort();
    names
}
