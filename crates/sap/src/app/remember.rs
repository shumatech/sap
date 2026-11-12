// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! What the app remembers between runs (DESIGN.md §3.17): its state as [`Preferences`] and a
//! [`Session`] to save, and the same put back at startup. The views' part goes through the
//! screen ([`Screen::remember`](sap_ui::screen::Screen::remember)).

mod views;

use std::sync::Arc;
use std::time::Duration;

use sap_audio::engine::PlayerCommand;
use sap_core::model::Track;
use sap_core::queue::{QueueOp, RepeatMode};
use sap_ui::intent::ManagerMode;

use super::App;
use crate::config::{self, Config, Resume};
use crate::session::{
    ConfigSeen, Display, Loaded, Mode, Preferences, Repeat, Session, SessionStore,
};

impl App {
    /// The preferences to save: the app's now, and the config's values they overlap.
    #[must_use]
    pub fn preferences(&self, config: &Config) -> Preferences {
        let state = &self.state;
        let mut preferences = Preferences {
            volume: Some(state.status.volume),
            repeat: match state.ui.repeat {
                RepeatMode::Off => Repeat::Off,
                RepeatMode::All => Repeat::All,
                RepeatMode::One => Repeat::One,
            },
            layout: Some(config::PlayerLayout::from(state.ui.layout)),
            config: ConfigSeen {
                layout: Some(config.player.layout),
                artists: Some(config.library.artists),
            },
            ..Preferences::default()
        };
        views::save_preferences(&self.screen.remember(), &mut preferences);
        preferences
    }

    /// The session to save, and the queue's tracks.
    #[must_use]
    pub fn session(&self) -> (Session, Vec<Track>) {
        let state = &self.state;
        let current = state.queue.current_index();
        let playing = state.queue.current() == state.status.entry;
        let mut session = Session {
            display: if state.ui.inline {
                Display::Inline
            } else {
                Display::Fullscreen
            },
            mode: match state.ui.mode {
                ManagerMode::Library => Mode::Library,
                ManagerMode::Queue => Mode::Queue,
                ManagerMode::Playlists => Mode::Playlists,
                ManagerMode::Sources => Mode::Sources,
            },
            current,
            // To the millisecond, which is plenty and reads better.
            position: (current.is_some() && playing).then(|| {
                let millis = state.status.position.as_millis();
                Duration::from_millis(u64::try_from(millis).unwrap_or(u64::MAX))
            }),
            playlist_dir: self.screen.playlist_dir().map(ToOwned::to_owned),
            queue_cursor: state.queue.selection().map(|selection| selection.cursor),
            ..Session::default()
        };
        views::save_session(&self.screen.remember(), &mut session);
        let tracks = state
            .queue
            .entries()
            .iter()
            .map(|entry| entry.track.as_ref().clone())
            .collect();
        (session, tracks)
    }

    /// Puts back `preferences`; a preference that's also a config key follows the config's
    /// rule ([`Preferences::layout_for`]).
    pub fn restore_preferences(&mut self, preferences: &Preferences, config: &Config) {
        let ui = &mut self.state.ui;
        ui.repeat = match preferences.repeat {
            Repeat::Off => RepeatMode::Off,
            Repeat::All => RepeatMode::All,
            Repeat::One => RepeatMode::One,
        };
        ui.layout = preferences.layout_for(config.player.layout).into();
        if let Some(volume) = preferences.volume {
            self.player.send(PlayerCommand::SetVolume(volume.min(100)));
        }
        self.follow_player();
        self.dirty = true;
    }

    /// Puts back `session` and its queue, `tracks` as read from the queue file (`None` for an
    /// entry that can't be played). `resume` says whether the current entry is loaded at its
    /// position, playing or paused. The display mode is the run loop's to choose.
    pub fn restore_session(
        &mut self,
        session: &Session,
        tracks: Vec<Option<Track>>,
        resume: Resume,
    ) {
        self.state.ui.mode = match session.mode {
            Mode::Library => ManagerMode::Library,
            Mode::Queue => ManagerMode::Queue,
            Mode::Playlists => ManagerMode::Playlists,
            Mode::Sources => ManagerMode::Sources,
        };
        self.screen.set_playlist_dir(session.playlist_dir.clone());
        // An entry's place among those that could be read.
        let place = |index: usize| {
            tracks.get(index)?.as_ref()?;
            Some(tracks[..index].iter().flatten().count())
        };
        let current = session.current.and_then(place);
        let cursor = session.queue_cursor.and_then(place);
        let tracks: Vec<Arc<Track>> = tracks.into_iter().flatten().map(Arc::new).collect();
        let entries = self.state.queue.apply(QueueOp::Append(tracks));
        if let Some(cursor) = cursor {
            self.state.queue.set_cursor(cursor);
        }
        if let Some(&entry) = current.and_then(|current| entries.get(current)) {
            let at = session.position.unwrap_or_default();
            match resume {
                Resume::Paused => self.executor.resume(entry, at, true, &mut self.state),
                Resume::Playing => self.executor.resume(entry, at, false, &mut self.state),
                Resume::None => {
                    self.state.queue.set_current(Some(entry));
                }
            }
        }
        self.follow_player();
        self.dirty = true;
    }

    /// Puts back the `preferences` loaded from `store`, and the `session` if there is one, with
    /// its queue. What couldn't be read is a toast.
    pub fn restore(
        &mut self,
        store: &SessionStore,
        preferences: Loaded<Preferences>,
        session: Option<Loaded<Session>>,
        config: &Config,
    ) {
        self.restore_preferences(&preferences.value, config);
        let memory = views::recall(
            &preferences.value,
            session.as_ref().map(|session| &session.value),
            config,
        );
        self.screen.recall(&memory);
        let mut warnings: Vec<String> = preferences.warning.into_iter().collect();
        if let Some(session) = session {
            warnings.extend(session.warning);
            let queue = store.queue_file();
            let tracks = match self.playlists.read_queue(&queue) {
                Ok(tracks) => tracks,
                Err(_) if !queue.exists() => Vec::new(),
                Err(error) => {
                    warnings.push(format!("Couldn't read the saved queue: {error}"));
                    Vec::new()
                }
            };
            self.restore_session(&session.value, tracks, config.playback.resume);
        }
        for warning in warnings {
            tracing::warn!("{warning}");
            self.state.toasts.error(warning);
        }
    }

    /// Saves the preferences, and the session and its queue too when `with_session`. What can't
    /// be saved is logged: there's no one to tell when sap is exiting.
    pub fn save(&self, store: &SessionStore, config: &Config, with_session: bool) {
        if let Err(error) = store.save_preferences(&self.preferences(config)) {
            tracing::warn!(%error, "can't save the preferences");
        }
        if !with_session {
            return;
        }
        let (session, tracks) = self.session();
        if let Err(error) = self.playlists.write_queue(&store.queue_file(), &tracks) {
            tracing::warn!(%error, "can't save the queue");
        }
        if let Err(error) = store.save_session(&session) {
            tracing::warn!(%error, "can't save the session");
        }
    }
}
