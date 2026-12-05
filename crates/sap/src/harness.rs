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
use sap_audio::engine::{PlayerCommand, PlayerEvent};
use sap_core::model::{Locator, Track};
use sap_core::playlist::PathStyle;
use sap_core::ports::{Clock, ManualClock};
use sap_core::queue::{EntryId, QueueOp};
use sap_core::status::{PlayState, PlayerStatus};
use sap_library::LibraryCommand;
use sap_library::fixture::LibraryFixture;
use sap_library::playlists::{PlaylistSettings, PlaylistStore};
use sap_ui::keymap::parse_sequence;
use tempfile::TempDir;

use crate::app::{
    App, AppEvent, Effect, ExecutorOptions, Inspections, LibraryControl, Player, Seeds, Services,
    Settings,
};
use crate::config::Config;

/// The seed every shuffle in tests uses.
pub(crate) const SHUFFLE_SEED: u64 = 7;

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
            PlayerCommand::Load {
                entry,
                start_at,
                paused,
                ..
            } => {
                status.entry = Some(*entry);
                status.position = *start_at;
                status.state = if *paused {
                    PlayState::Paused
                } else {
                    PlayState::Playing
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

/// A library service that records the commands it's sent.
#[derive(Debug, Default)]
pub(crate) struct FakeLibraryControl {
    commands: Mutex<Vec<LibraryCommand>>,
}

impl FakeLibraryControl {
    /// The commands sent since the last call.
    pub(crate) fn take_commands(&self) -> Vec<LibraryCommand> {
        std::mem::take(&mut *self.commands.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl LibraryControl for FakeLibraryControl {
    fn send(&self, command: LibraryCommand) {
        self.commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(command);
    }
}

/// The app with fake services.
/// Notes the files File info asks to read; the test answers with [`AppEvent::Inspected`].
#[derive(Default)]
pub(crate) struct FakeInspections {
    asked: Mutex<Vec<Locator>>,
}

impl Inspections for FakeInspections {
    fn inspect(&self, locator: Locator) {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(locator);
    }
}

pub(crate) struct AppHarness {
    app: App,
    player: Arc<FakePlayer>,
    effects: Vec<Effect>,
    library: LibraryFixture,
    library_control: Arc<FakeLibraryControl>,
    inspections: Arc<FakeInspections>,
    clock: Arc<ManualClock>,
    /// The playlist directory, empty at first.
    playlists: TempDir,
}

impl AppHarness {
    /// With the default config.
    pub(crate) fn new() -> Self {
        Self::with_config(&Config::default())
    }

    /// With `config`. Themes come from the built-ins only.
    pub(crate) fn with_config(config: &Config) -> Self {
        Self::with_settings(config, |_| {})
    }

    /// With `config`, read from `file`, which Settings writes.
    pub(crate) fn with_config_file(config: &Config, file: &Path) -> Self {
        Self::with_settings(config, |settings| {
            file.clone_into(&mut settings.config_file);
        })
    }

    /// With `config`, the settings made from it changed by `change` (the themes directory,
    /// `NO_COLOR`, the command line's overrides).
    pub(crate) fn with_settings(config: &Config, change: impl FnOnce(&mut Settings)) -> Self {
        Self::over(LibraryFixture::new(), config, change)
    }

    /// With `config`, reading `library`, which [`AppHarness::into_library`] gives back.
    pub(crate) fn with_library(library: LibraryFixture, config: &Config) -> Self {
        Self::over(library, config, |_| {})
    }

    fn over(library: LibraryFixture, config: &Config, change: impl FnOnce(&mut Settings)) -> Self {
        let player = Arc::new(FakePlayer::default());
        player.set_status(|status| status.volume = 70);
        let clock = Arc::new(ManualClock::new());
        let library_control = Arc::new(FakeLibraryControl::default());
        let inspections = Arc::new(FakeInspections::default());
        let mut settings = Settings::new(config, Path::new("/nonexistent/themes"), None);
        change(&mut settings);
        // Shuffles come out the same every run.
        let options = ExecutorOptions {
            seeds: Seeds::Fixed(SHUFFLE_SEED),
            ..ExecutorOptions::new(config)
        };
        let playlists = TempDir::new().expect("a temporary playlist directory");
        let store = PlaylistStore::new(
            library.reader(),
            PlaylistSettings {
                dir: playlists.path().to_owned(),
                paths: PathStyle::Absolute,
                upgrade: config.playlists.upgrade,
                all_copies: config.library.duplicates == crate::config::Duplicates::All,
            },
        );
        let services = Services {
            player: Arc::clone(&player) as Arc<dyn Player>,
            library: Box::new(library.reader()),
            library_control: Arc::clone(&library_control) as Arc<dyn LibraryControl>,
            playlists: Box::new(store),
            clock: Arc::clone(&clock) as Arc<dyn Clock>,
            inspections: Arc::clone(&inspections) as Arc<dyn Inspections>,
        };
        Self {
            app: App::new(settings, options, services),
            player,
            effects: Vec::new(),
            library,
            library_control,
            inspections,
            clock,
            playlists,
        }
    }

    /// The playlist directory the app lists, to put playlists in. The app reads it when the
    /// Playlists view is first drawn, and again after `LibraryEvent::Changed`.
    pub(crate) fn playlist_dir(&self) -> &Path {
        self.playlists.path()
    }

    /// The library, for another harness.
    pub(crate) fn into_library(self) -> LibraryFixture {
        self.library
    }

    /// The app.
    pub(crate) const fn app(&self) -> &App {
        &self.app
    }

    /// The app, to change.
    pub(crate) const fn app_mut(&mut self) -> &mut App {
        &mut self.app
    }

    /// The library the app reads, to fill. The app sees changes once it's sent
    /// `LibraryEvent::Changed`.
    pub(crate) const fn library(&mut self) -> &mut LibraryFixture {
        &mut self.library
    }

    /// Moves the clock on by `by`, then delivers a tick, as the run loop would on waking.
    pub(crate) fn advance(&mut self, by: Duration) -> &mut Self {
        self.clock.advance(by);
        self.event(AppEvent::Tick)
    }

    /// The toast showing now: its text, and whether it's an error.
    pub(crate) fn toast(&self) -> Option<(String, bool)> {
        let toast = self.app.state().toasts.current(self.clock.now())?;
        Some((toast.text.clone(), toast.error))
    }

    /// The files File info asked to read since the last call.
    pub(crate) fn inspections(&self) -> Vec<Locator> {
        std::mem::take(
            &mut *self
                .inspections
                .asked
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }

    /// The commands sent to the library service since the last call.
    pub(crate) fn library_commands(&self) -> Vec<LibraryCommand> {
        self.library_control.take_commands()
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

    /// Queues `tracks`, returning their entries.
    pub(crate) fn queue(&mut self, tracks: Vec<Track>) -> Vec<EntryId> {
        let tracks = tracks.into_iter().map(Arc::new).collect();
        self.app.state_mut().queue.apply(QueueOp::Append(tracks))
    }

    /// Delivers what the engine reports, with its status changed to match first.
    pub(crate) fn engine(&mut self, event: PlayerEvent) -> &mut Self {
        self.player.set_status(|status| match &event {
            PlayerEvent::Started { entry, duration } => {
                status.entry = Some(*entry);
                status.duration = *duration;
                status.position = Duration::ZERO;
            }
            PlayerEvent::Advanced { to, duration, .. } => {
                status.entry = Some(*to);
                status.duration = *duration;
                status.position = Duration::ZERO;
            }
            PlayerEvent::Finished(_) | PlayerEvent::Stopped => {
                status.entry = None;
                status.state = PlayState::Stopped;
            }
            PlayerEvent::Error { entry, .. } if status.entry == Some(*entry) => {
                // A load that failed: nothing is playing.
                status.entry = None;
                status.state = PlayState::Stopped;
            }
            _ => {}
        });
        self.event(AppEvent::Player(event))
    }

    /// Queues `tracks` and has the player playing the first, `position` in.
    pub(crate) fn playing(&mut self, tracks: Vec<Track>, position: Duration) -> &mut Self {
        let tracks = tracks.into_iter().map(Arc::new).collect();
        let ids = self.app.state_mut().queue.apply(QueueOp::Append(tracks));
        self.app.state_mut().queue.set_current(Some(ids[0]));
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
        let _ = terminal.draw(|frame| self.app.render(frame, None));
        let _ = self.app.take_dirty();
        sap_ui::snapshot::describe(terminal.backend().buffer())
    }
}
