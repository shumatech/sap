// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Saving and restoring the app's state (DESIGN.md §3.17, C6).

use std::fs;

use tempfile::TempDir;

use super::library::library_harness;
use super::*;
use crate::config::Resume;
use crate::session::SessionStore;

/// Rush's album queued, *Red Barchetta* playing 1:23 in, at volume 35, repeat all, the player
/// expanded and the Queue shown.
fn left_playing() -> AppHarness {
    let mut harness = library_harness(&Config::default());
    harness.keys("down right a 2 down enter ctrl-r ctrl-p");
    let entry = harness.app().state().queue.entries()[1].id;
    harness.engine(PlayerEvent::Started {
        entry,
        duration: Some(secs(240)),
    });
    harness.player().set_status(|status| {
        status.position = secs(83) + Duration::from_nanos(4_321);
        status.volume = 35;
    });
    harness.event(AppEvent::Tick);
    harness
        .app_mut()
        .screen_mut()
        .set_playlist_dir(Some("/home/u/Music/Playlists".into()));
    harness.take_commands();
    harness
}

/// A new app over the same library, given what `store` holds.
fn restored(store: &SessionStore, config: &Config, with_session: bool) -> AppHarness {
    let mut harness = library_harness(config);
    let session = with_session.then(|| store.load_session());
    harness
        .app_mut()
        .restore(store, store.load_preferences(), session, config);
    harness
}

fn store() -> (TempDir, SessionStore) {
    let dir = TempDir::new().unwrap();
    let store = SessionStore::new(dir.path().to_owned());
    (dir, store)
}

#[test]
fn what_is_saved_comes_back_paused_where_it_was() {
    let (_dir, store) = store();
    let config = Config::default();
    left_playing().app().save(&store, true);
    let saved = fs::read_to_string(store.session_file()).unwrap();
    assert!(
        saved.contains("position = \"1m 23s\""),
        "to the millisecond: {saved}"
    );

    let mut harness = restored(&store, &config, true);
    assert_eq!(titles(&harness), ["Tom Sawyer", "Red Barchetta", "YYZ"]);
    let state = harness.app().state();
    assert_eq!(state.queue.current_index(), Some(1));
    assert_eq!(state.ui.repeat, RepeatMode::All);
    assert_eq!(state.ui.layout, PlayerLayout::Expanded);
    assert_eq!(state.ui.mode, ManagerMode::Queue);
    let commands = harness.take_commands();
    assert!(
        commands.contains(&PlayerCommand::SetVolume(35)),
        "{commands:?}"
    );
    assert!(
        commands.iter().any(|command| matches!(
            command,
            PlayerCommand::Load { start_at, paused: true, locator, .. }
                if *start_at == secs(83) && locator.to_string().contains("Red Barchetta")
        )),
        "{commands:?}"
    );
    let dir = harness
        .app_mut()
        .screen_mut()
        .playlist_dir()
        .map(ToOwned::to_owned);
    assert_eq!(dir, Some("/home/u/Music/Playlists".into()));
}

#[test]
fn playback_resume_says_whether_it_plays_or_loads_at_all() {
    let (_dir, store) = store();
    left_playing().app().save(&store, true);
    let loads = |resume| {
        let mut config = Config::default();
        config.playback.resume = resume;
        let harness = restored(&store, &config, true);
        let loads: Vec<(Duration, bool)> = harness
            .take_commands()
            .into_iter()
            .filter_map(|command| match command {
                PlayerCommand::Load {
                    start_at, paused, ..
                } => Some((start_at, paused)),
                _ => None,
            })
            .collect();
        (loads, harness.app().state().queue.current_index())
    };
    assert_eq!(loads(Resume::Playing), (vec![(secs(83), false)], Some(1)));
    assert_eq!(loads(Resume::None), (vec![], Some(1)), "queued, not loaded");
}

#[test]
fn a_launch_with_paths_saves_the_preferences_and_leaves_the_session() {
    let (_dir, store) = store();
    let config = Config::default();
    left_playing().app().save(&store, true);
    let session = fs::read_to_string(store.session_file()).unwrap();
    let queue = fs::read_to_string(store.queue_file()).unwrap();

    // `sap song.flac`: its own queue, the layout toggled back, and saved without the session.
    let mut harness = restored(&store, &config, false);
    assert_eq!(
        titles(&harness),
        Vec::<String>::new(),
        "no session restored"
    );
    harness.queue(vec![track("Limelight", 259)]);
    harness.keys("ctrl-p");
    harness.app().save(&store, false);

    assert_eq!(fs::read_to_string(store.session_file()).unwrap(), session);
    assert_eq!(fs::read_to_string(store.queue_file()).unwrap(), queue);
    let preferences = store.load_preferences().value;
    assert_eq!(
        preferences.layout,
        Some(crate::config::PlayerLayout::Compact)
    );
}

#[test]
fn a_file_that_cannot_be_read_is_an_error_toast() {
    let (_dir, store) = store();
    fs::write(store.session_file(), "mode = 7\n").unwrap();
    let harness = restored(&store, &Config::default(), true);
    let (text, error) = harness.toast().expect("a toast");
    assert!(error, "{text}");
    assert!(text.starts_with("Couldn't read session.toml"), "{text}");
    assert_eq!(
        harness.app().state().ui.mode,
        ManagerMode::Library,
        "the defaults"
    );
}

#[test]
fn an_entry_that_cannot_be_played_is_left_out_and_the_current_one_found() {
    let (_dir, store) = store();
    fs::write(
        store.queue_file(),
        "#EXTM3U\nhttp://radio.example/stream\n/music/Rush/Moving Pictures/03 YYZ.flac\n",
    )
    .unwrap();
    fs::write(store.session_file(), "current = 1\n").unwrap();
    let harness = restored(&store, &Config::default(), true);
    assert_eq!(titles(&harness), ["YYZ"]);
    assert_eq!(harness.app().state().queue.current_index(), Some(0));
    assert_eq!(harness.toast(), None, "nothing went wrong");
}

#[test]
fn nothing_saved_starts_as_the_config_says() {
    let (_dir, store) = store();
    let mut config = Config::default();
    config.player.layout = crate::config::StartLayout::Expanded;
    let harness = restored(&store, &config, true);
    assert_eq!(harness.app().state().ui.layout, PlayerLayout::Expanded);
    assert_eq!(titles(&harness), Vec::<String>::new());
    assert_eq!(harness.toast(), None);
}

#[test]
fn sigterm_quits() {
    let mut harness = AppHarness::new();
    harness.event(AppEvent::Terminate);
    assert_eq!(harness.take_effects(), [Effect::Quit]);
    assert!(harness.app().state().quit);
}

#[test]
fn the_views_come_back_as_they_were_left() {
    let (_dir, store) = store();
    let config = Config::default();
    let mut harness = library_harness(&config);
    // Rush, its album, the second track; the Albums pane in text; the queue in two lines.
    harness.keys("1 down right v right down 2 a v 1");
    harness.app().save(&store, true);
    let (saved_session, _) = harness.app().session();
    let saved_preferences = harness.app().preferences();
    assert_eq!(
        saved_session.library.focus,
        Some(crate::session::Pane::Tracks)
    );
    assert_eq!(
        saved_preferences.styles.albums,
        Some(crate::session::Style::Text)
    );

    let mut back = restored(&store, &config, true);
    let screen = back.snapshot(100, 24);
    assert!(
        screen.contains("▌") && screen.contains("Red Barchetta"),
        "{screen}"
    );
    let (session, _) = back.app().session();
    assert_eq!(session.library, saved_session.library);
    assert_eq!(back.app().preferences(), saved_preferences);
}

#[test]
fn ctrl_p_and_t_stick_under_last_and_not_under_a_fixed_value() {
    use crate::config::{StartArtists, StartLayout};
    let (_dir, store) = store();
    let last = Config::default();
    let mut harness = library_harness(&last);
    harness.keys("1 t ctrl-p");
    harness.app().save(&store, true);

    // `"last"`: both as they were left.
    let back = restored(&store, &last, false);
    assert_eq!(back.app().state().ui.layout, PlayerLayout::Expanded);
    assert_eq!(
        back.app().preferences().artists,
        Some(crate::config::ArtistsView::Track)
    );

    // Fixed values: those, whatever was saved.
    let mut fixed = Config::default();
    fixed.player.layout = StartLayout::Compact;
    fixed.library.artists = StartArtists::Album;
    let mut back = restored(&store, &fixed, false);
    assert_eq!(back.app().state().ui.layout, PlayerLayout::Compact);
    assert_eq!(
        back.app().preferences().artists,
        Some(crate::config::ArtistsView::Album)
    );
    // Toggled again under fixed values: this run only, though it's saved for `"last"`.
    back.keys("1 t ctrl-p");
    back.app().save(&store, true);
    let again = restored(&store, &fixed, false);
    assert_eq!(again.app().state().ui.layout, PlayerLayout::Compact);
    let under_last = restored(&store, &last, false);
    assert_eq!(under_last.app().state().ui.layout, PlayerLayout::Expanded);
    assert_eq!(
        under_last.app().preferences().artists,
        Some(crate::config::ArtistsView::Track)
    );
}

#[test]
fn a_track_is_loaded_with_its_replaygain_and_restored_with_it() {
    use sap_core::model::ReplayGain;
    let (_dir, store) = store();
    let mut config = Config::default();
    config.playback.replaygain = crate::config::ReplayGain::Album;
    let tagged = |config: &Config| {
        let mut harness = AppHarness::with_config(config);
        let music = harness.library().source("Music", "/music");
        let mut track = library_track("Rush", "Moving Pictures", 1, "Tom Sawyer");
        track.replay_gain = ReplayGain {
            album: Some(-8.0),
            album_peak: Some(0.95),
            ..ReplayGain::default()
        };
        harness.library().add(music, track);
        harness
    };
    let loaded = |harness: &AppHarness| -> Vec<f32> {
        harness
            .take_commands()
            .into_iter()
            .filter_map(|command| match command {
                PlayerCommand::Load { gain, .. } => Some(gain),
                _ => None,
            })
            .collect()
    };
    let want = 10_f32.powf(-8.0 / 20.0);
    let mut harness = tagged(&config);
    harness.keys("enter");
    let sent = loaded(&harness);
    assert!(
        sent.len() == 1 && (sent[0] - want).abs() < 1e-5,
        "from the library: {sent:?}"
    );
    let entry = harness.app().state().queue.entries()[0].id;
    harness.engine(PlayerEvent::Started {
        entry,
        duration: Some(secs(240)),
    });
    harness.app().save(&store, true);

    let mut harness = tagged(&config);
    harness.app_mut().restore(
        &store,
        store.load_preferences(),
        Some(store.load_session()),
        &config,
    );
    let sent = loaded(&harness);
    assert!(
        sent.len() == 1 && (sent[0] - want).abs() < 1e-5,
        "restored: {sent:?}"
    );
}
