// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The headless app for scenario tests (DESIGN.md §7.4): the real [`App`] with a fake player
//! and an in-memory library, driven by key scripts.
//!
//! ```text
//! harness.keys("2 ctrl-f");                   // Queue mode, then inline
//! assert_eq!(harness.take_effects(), [...]);  // what the terminal was asked to do
//! harness.snapshot(80, 24)                    // the screen
//! ```

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use sap_audio::engine::PlayerCommand;
use sap_core::model::Track;
use sap_core::queue::QueueOp;
use sap_core::status::{PlayState, PlayerStatus};
use sap_library::fixture::LibraryFixture;
use sap_ui::keymap::parse_sequence;

use crate::app::{App, AppEvent, Effect, Player, SeekSteps, Services, Settings};
use crate::config::Config;

/// A player that records commands and acts them out on its status.
#[derive(Debug, Default)]
pub(crate) struct FakePlayer {
    commands: Mutex<Vec<PlayerCommand>>,
    status: Mutex<PlayerStatus>,
}

impl FakePlayer {
    /// The commands sent since the last call.
    pub(crate) fn take_commands(&self) -> Vec<PlayerCommand> {
        std::mem::take(&mut *self.commands.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Changes the status, as the engine would.
    pub(crate) fn set_status(&self, change: impl FnOnce(&mut PlayerStatus)) {
        change(&mut self.status.lock().unwrap_or_else(PoisonError::into_inner));
    }
}

impl Player for FakePlayer {
    fn send(&self, command: PlayerCommand) {
        self.set_status(|status| match &command {
            PlayerCommand::Toggle => {
                status.state = match status.state {
                    PlayState::Playing => PlayState::Paused,
                    PlayState::Paused => PlayState::Playing,
                    PlayState::Stopped => PlayState::Stopped,
                };
            }
            PlayerCommand::Stop => {
                *status = PlayerStatus {
                    volume: status.volume,
                    muted: status.muted,
                    ..PlayerStatus::default()
                };
            }
            PlayerCommand::Seek(to) => status.position = *to,
            PlayerCommand::SetVolume(volume) => status.volume = *volume,
            PlayerCommand::SetMute(muted) => status.muted = *muted,
            _ => {}
        });
        self.commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(command);
    }

    fn status(&self) -> PlayerStatus {
        self.status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// The app with fake services.
pub(crate) struct AppHarness {
    app: App,
    player: Arc<FakePlayer>,
    effects: Vec<Effect>,
    _library: LibraryFixture,
}

impl AppHarness {
    /// With the default config.
    pub(crate) fn new() -> Self {
        Self::with_config(&Config::default())
    }

    /// With `config`. Themes come from the built-ins only.
    pub(crate) fn with_config(config: &Config) -> Self {
        let player = Arc::new(FakePlayer::default());
        player.set_status(|status| status.volume = 70);
        let library = LibraryFixture::new();
        let settings = Settings::new(config, Path::new("/nonexistent/themes"), None);
        let seek = SeekSteps {
            small: config.playback.seek_small,
            large: config.playback.seek_large,
        };
        let services = Services {
            player: Arc::clone(&player) as Arc<dyn Player>,
            library: Box::new(library.reader()),
        };
        Self {
            app: App::new(settings, seek, services),
            player,
            effects: Vec::new(),
            _library: library,
        }
    }

    /// The app.
    pub(crate) const fn app(&self) -> &App {
        &self.app
    }

    /// The app, to change.
    pub(crate) const fn app_mut(&mut self) -> &mut App {
        &mut self.app
    }

    /// The fake player.
    pub(crate) fn player(&self) -> &FakePlayer {
        &self.player
    }

    /// Presses each key in `script` (config text, space-separated: `2 ctrl-f g g`).
    pub(crate) fn keys(&mut self, script: &str) -> &mut Self {
        let chords =
            parse_sequence(script).unwrap_or_else(|error| panic!("key script {script:?}: {error}"));
        for chord in chords {
            self.event(AppEvent::Key(chord));
        }
        self
    }

    /// Delivers `event`.
    pub(crate) fn event(&mut self, event: AppEvent) -> &mut Self {
        let effects = self.app.update(event);
        self.effects.extend(effects);
        self
    }

    /// The terminal effects since the last call.
    pub(crate) fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    /// The player commands since the last call.
    pub(crate) fn take_commands(&self) -> Vec<PlayerCommand> {
        self.player.take_commands()
    }

    /// Queues `tracks` and has the player playing the first, `position` in.
    pub(crate) fn playing(&mut self, tracks: Vec<Track>, position: Duration) -> &mut Self {
        let tracks = tracks.into_iter().map(Arc::new).collect();
        let ids = self.app.state_mut().queue.apply(QueueOp::Append(tracks));
        let duration = self
            .app
            .state()
            .queue
            .get(ids[0])
            .and_then(|entry| entry.track.duration);
        self.player.set_status(|status| {
            status.state = PlayState::Playing;
            status.entry = Some(ids[0]);
            status.position = position;
            status.duration = duration;
        });
        self.event(AppEvent::Tick)
    }

    /// The screen at `width` × `height`, in the display mode the app is in, as snapshot text.
    pub(crate) fn snapshot(&mut self, width: u16, height: u16) -> String {
        let mut terminal =
            Terminal::new(TestBackend::new(width, height)).unwrap_or_else(|error| match error {});
        let _ = terminal.draw(|frame| self.app.render(frame));
        let _ = self.app.take_dirty();
        sap_ui::snapshot::describe(terminal.backend().buffer())
    }
}
