// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The application (DESIGN.md §4.1, §4.3): one owner of the state, and an event loop of
//! `recv → update → maybe render`.
//!
//! Every service reports on one [`EventBus`]. [`App::update`] applies an event: a key goes
//! through the screen to an intent, which the [`IntentExecutor`] carries out. What the terminal
//! has to do comes back as [`Effect`]s for the run loop, so the app runs headless in tests.

pub(crate) mod command_plan;
mod executor;
mod inspect;
mod library;
mod playback;
mod player;
mod playlists;
mod remember;
mod settings;
mod settings_editor;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, SendError, Sender};
use std::time::{Duration, Instant};

use ratatui::Frame;
use ratatui::layout::Size;
use sap_audio::engine::{EventSink, PlayerEvent};
use sap_core::model::{FileInfo, Locator, ReplayGain, Track, TrackId};
use sap_core::ports::{Browse, ChangeToken, Clock, InspectError, LibraryRead, TrackSet};
use sap_core::queue::{EntryId, PlayQueue, QueueEntry, QueueOp};
use sap_core::status::{PlayState, PlayerStatus};
use sap_core::text::count_noun;
use sap_library::scanner::ScanError;
use sap_library::service::{AddRefusal, EventSink as LibrarySink, LibraryEvent};
use sap_library::{RereadReport, TagsReport};
use sap_ui::component::{Scan, TagWrite, UiState, ViewCommand, ViewCtx};
use sap_ui::graphics::ArtPainter;
use sap_ui::intent::{CommandTarget, Commands, Intent, ManagerMode, QueueSort};
use sap_ui::keymap::{Action, KeyChord, KeyContext, Keymap};
use sap_ui::mouse::Mouse;

use self::command_plan::CommandPlan;
pub use self::settings_editor::DeviceList;
use self::settings_editor::{Look, SettingsEditor};
use crate::commands::Outcome;
use crate::config;
use crate::media::{MediaControls, MediaEvent, MediaState, NoopControls, SeekWatch};
use crate::timing;
use sap_ui::screen::Screen;
use sap_ui::terminal::{DisplayMode, InlineExit};
use sap_ui::theme::{Icons, Theme};
use sap_ui::toast::Toasts;
use sap_ui::views::{
    LibraryOptions, LibraryView, Places, PlaylistsView, QueueView, SettingRow, SettingsView,
    SourcesView, tilde,
};

pub use executor::{ExecutorOptions, IntentExecutor, PlaybackOptions, Seeds, display_mode};
pub use inspect::{BackgroundInspections, Inspections};
pub use library::LibraryControl;
pub use playback::PlaybackController;
pub use player::Player;
pub use playlists::Playlists;
pub use settings::{Overrides, Settings};

/// Something for the app to act on.
#[derive(Debug)]
pub enum AppEvent {
    /// A key press.
    Key(KeyChord),
    /// A click, a drag or the wheel, in full screen.
    Mouse(Mouse),
    /// A media controller asked for something: MPRIS, the media keys.
    Media(MediaEvent),
    /// The terminal changed size, to this.
    Resize(Size),
    /// Time passed: the position bar may have moved.
    Tick,
    /// The audio engine reported something.
    Player(PlayerEvent),
    /// The library service reported something.
    Library(LibraryEvent),
    /// Artwork the screen asked for is ready.
    ArtReady,
    /// `SIGTERM` or `SIGHUP`: quit, saving what's to be saved.
    Terminate,
    /// A track or album command's runs are done, and the key after them pressed (DESIGN.md
    /// §3.6b).
    CommandsRan(Outcome),
    /// What a file holds, read for File info (DESIGN.md §3.6c).
    Inspected {
        /// The file.
        locator: Locator,
        /// What it holds, or why it couldn't be read.
        read: Result<Box<FileInfo>, InspectError>,
    },
}

impl AppEvent {
    /// What kind of event it is, in a word, for frame timings (DESIGN.md §7.7).
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Key(_) => "key",
            Self::Mouse(_) => "mouse",
            Self::Media(_) => "media",
            Self::Resize(_) => "resize",
            Self::Tick => "tick",
            Self::Player(_) => "player",
            Self::Library(_) => "library",
            Self::ArtReady => "artwork",
            Self::Terminate => "terminate",
            Self::CommandsRan(_) => "commands",
            Self::Inspected { .. } => "file info",
        }
    }
}

/// The screen with each mode's view: `places.home` shown as `~` in their files and folders,
/// `config_label` naming the file Settings writes.
fn views(library: LibraryOptions, places: Places, config_label: String) -> Screen {
    let mut screen = Screen::new();
    screen.set_view(
        ManagerMode::Library,
        Box::new(LibraryView::new(library).with_home(places.home.clone())),
    );
    screen.set_view(
        ManagerMode::Queue,
        Box::new(QueueView::new().with_home(places.home.clone())),
    );
    screen.set_view(
        ManagerMode::Playlists,
        Box::new(PlaylistsView::new(places.home.clone())),
    );
    screen.set_view(
        ManagerMode::Sources,
        Box::new(SourcesView::new(places.clone())),
    );
    screen.set_view(
        ManagerMode::Settings,
        Box::new(SettingsView::new(config_label)),
    );
    screen.set_places(places);
    screen
}

/// The terminal size the app assumes until it's told: the classic 80 × 24.
pub const ASSUMED_TERMINAL: Size = Size::new(80, 24);

/// An event on the bus, with when it was sent if frame timings are on.
#[derive(Debug)]
struct Stamped {
    event: AppEvent,
    sent: Option<Instant>,
}

/// The channel every service reports on.
pub struct EventBus {
    sender: BusSender,
    receiver: Receiver<Stamped>,
}

/// A service's end of the bus: sends as an `mpsc::Sender` does, stamping each event with the
/// time it was sent when frame timings are on (DESIGN.md §7.7).
#[derive(Debug, Clone)]
pub struct BusSender(Sender<Stamped>);

impl BusSender {
    /// Sends `event`.
    ///
    /// # Errors
    ///
    /// The bus is gone; the event comes back.
    pub fn send(&self, event: AppEvent) -> Result<(), SendError<AppEvent>> {
        let sent = timing::stamp();
        self.0
            .send(Stamped { event, sent })
            .map_err(|error| SendError(error.0.event))
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl EventBus {
    /// A new bus.
    #[must_use]
    pub fn new() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            sender: BusSender(sender),
            receiver,
        }
    }

    /// A sender, for a service's thread.
    #[must_use]
    pub fn sender(&self) -> BusSender {
        self.sender.clone()
    }

    /// The audio engine's event sink.
    #[must_use]
    pub fn player_sink(&self) -> EventSink {
        let sender = self.sender();
        Arc::new(move |event| {
            let _ = sender.send(AppEvent::Player(event));
        })
    }

    /// The library service's event sink.
    #[must_use]
    pub fn library_sink(&self) -> LibrarySink {
        let sender = self.sender();
        Arc::new(move |event| {
            let _ = sender.send(AppEvent::Library(event));
        })
    }

    /// The next event, waiting up to `timeout`. `None` when it passes, or when every sender is
    /// gone (which can't happen while the bus is alive, since it keeps one).
    #[must_use]
    pub fn recv(&self, timeout: Duration) -> Option<AppEvent> {
        self.recv_stamped(timeout).map(|(event, _)| event)
    }

    /// An event that's already waiting.
    #[must_use]
    pub fn try_recv(&self) -> Option<AppEvent> {
        self.try_recv_stamped().map(|(event, _)| event)
    }

    /// As [`EventBus::recv`], with when the event was sent if frame timings are on.
    #[must_use]
    pub fn recv_stamped(&self, timeout: Duration) -> Option<(AppEvent, Option<Instant>)> {
        let stamped = self.receiver.recv_timeout(timeout).ok()?;
        Some((stamped.event, stamped.sent))
    }

    /// As [`EventBus::try_recv`], with when the event was sent if frame timings are on.
    #[must_use]
    pub fn try_recv_stamped(&self) -> Option<(AppEvent, Option<Instant>)> {
        let stamped = self.receiver.try_recv().ok()?;
        Some((stamped.event, stamped.sent))
    }
}

/// What the run loop has to do to the terminal after an update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Switch to this display mode (or resize the inline viewport).
    Display(DisplayMode),
    /// Redraw everything.
    Redraw,
    /// Suspend to the shell.
    Suspend,
    /// The library's albums and artists may show other artwork: a scan finished or a source
    /// went. Look it up again ([`ArtworkCache::refresh_library`]).
    ///
    /// [`ArtworkCache::refresh_library`]: sap_ui::graphics::ArtworkCache::refresh_library
    RefreshArt,
    /// From now on, what's left on the screen when sap quits inline (`ui.inline_exit`).
    InlineExit(InlineExit),
    /// Artwork drawn as `ui.artwork` now says, the screen drawn again.
    Artwork(config::Artwork),
    /// Mouse events in full screen, or not (`ui.mouse`).
    Mouse(bool),
    /// The desktop's media controls started, or stopped (`ui.media_controls`).
    MediaControls(bool),
    /// Hand the terminal over to the track or album command the app holds
    /// ([`App::take_commands`]), playing on meanwhile (DESIGN.md §3.6b).
    RunCommands,
    /// The commands are done: take the terminal back and draw everything.
    CommandsDone,
    /// Quit.
    Quit,
}

/// The state the app owns.
#[derive(Debug, Default)]
pub struct AppState {
    /// The play queue.
    pub queue: PlayQueue,
    /// What the player is doing, as of the last event.
    pub status: PlayerStatus,
    /// The entry being heard, kept after it's removed from the queue until something else
    /// plays.
    pub playing: Option<QueueEntry>,
    /// The UI state.
    pub ui: UiState,
    /// The terminal's size, which decides the inline viewport's height.
    pub terminal: Size,
    /// Whether quitting was asked for.
    pub quit: bool,
    /// Goes up each time the library changes (`ViewCtx::library_version`).
    pub library_version: u64,
    /// Goes up each time a playlist is written or renamed (`ViewCtx::playlists_version`).
    pub playlists_version: u64,
    /// The scans under way, from the library service's events.
    pub scans: Vec<Scan>,
    /// Tag edits being written, from the library service's events.
    pub tag_write: Option<TagWrite>,
    /// The toast showing.
    pub toasts: Toasts,
    /// What the executor has for the views, such as a line saved: given to the screen once
    /// the intent is carried out.
    pub view_commands: Vec<(ManagerMode, ViewCommand)>,
}

/// The services the app talks to.
pub struct Services {
    /// The audio engine.
    pub player: Arc<dyn Player>,
    /// The library, read on the UI thread.
    pub library: Box<dyn LibraryRead>,
    /// The library service, for changes.
    pub library_control: Arc<dyn LibraryControl>,
    /// The playlists, read and written on the UI thread.
    pub playlists: Box<dyn Playlists>,
    /// The time, for the views' waits.
    pub clock: Arc<dyn Clock>,
    /// Reads files for File info, in the background.
    pub inspections: Arc<dyn Inspections>,
}

/// The theme on screen: `inline_theme`, if there is one, when `inline`; else `theme`.
fn shown_theme<'a>(theme: &'a Theme, inline_theme: Option<&'a Theme>, inline: bool) -> &'a Theme {
    inline_theme.filter(|_| inline).unwrap_or(theme)
}

/// What the views read, from the app's fields, so the screen can still be borrowed mutably.
macro_rules! view_ctx {
    ($app:ident, $art:expr) => {
        ViewCtx {
            queue: &$app.state.queue,
            status: &$app.state.status,
            playing: $app.state.playing.as_ref(),
            library: $app.library.as_ref(),
            library_version: $app.state.library_version,
            playlists: $app.playlists.as_ref(),
            playlists_version: $app.state.playlists_version,
            theme: shown_theme(
                &$app.theme,
                $app.inline_theme.as_ref(),
                $app.state.ui.inline,
            ),
            icons: &$app.icons,
            keymap: &$app.keymap,
            ui: &$app.state.ui,
            art: $art,
            now: $app.clock.now(),
            wall: $app.clock.wall(),
            scans: &$app.state.scans,
            tag_write: $app.state.tag_write,
            toasts: &$app.state.toasts,
            settings: &$app.settings,
            commands: Commands {
                track: &$app.editor.config().library.track_command,
                album: &$app.editor.config().library.album_command,
            },
            version: env!("SAP_VERSION"),
        }
    };
}

/// The application.
pub struct App {
    state: AppState,
    screen: Screen,
    executor: IntentExecutor,
    player: Arc<dyn Player>,
    library: Box<dyn LibraryRead>,
    playlists: Box<dyn Playlists>,
    clock: Arc<dyn Clock>,
    keymap: Keymap,
    theme: Theme,
    /// The inline player's theme, or `None` for `theme` (`ui.inline_theme`).
    inline_theme: Option<Theme>,
    icons: Icons,
    dirty: bool,
    /// The desktop's media controls.
    media: Box<dyn MediaControls>,
    /// What they were last told.
    media_shown: Option<MediaState>,
    seeks: SeekWatch,
    /// The settings, and the changes made in Settings.
    editor: SettingsEditor,
    /// What Settings shows, from the editor.
    settings: Vec<SettingRow>,
    /// The config file Settings writes; empty for none.
    config_file: PathBuf,
    /// The config file as toasts name it, with `~`.
    config_label: String,
    /// How artwork is drawn here, as `run` set it up: what `ui.artwork = "auto"` chose.
    artwork_shown: Option<sap_ui::graphics::Artwork>,
    /// Where Settings reads the output devices from; none in tests that don't give one.
    devices: Option<Box<dyn DeviceList>>,
    /// The home directory, which messages show as `~`.
    home: PathBuf,
    /// The track or album command to run, until the run loop takes it.
    commands: Option<CommandPlan>,
    /// A command that runs more than once, while the Library asks whether to run it.
    pending_commands: Option<CommandPlan>,
    /// The files the commands run on, to read again once they're done.
    reread: Vec<Locator>,
    /// Reads files for File info.
    inspections: Arc<dyn Inspections>,
    /// The file File info is reading, the mode that asked, and what the library recorded of
    /// it, until the answer comes.
    inspecting: Option<Inspecting>,
}

/// A file File info asked about.
#[derive(Debug)]
struct Inspecting {
    locator: Locator,
    mode: ManagerMode,
    recorded: Option<ChangeToken>,
}

impl App {
    /// The app with `settings`, driving `services`.
    #[must_use]
    pub fn new(settings: Settings, options: ExecutorOptions, services: Services) -> Self {
        let Settings {
            keymap,
            theme,
            inline_theme,
            icons,
            ui,
            library,
            places,
            warnings,
            config,
            config_file,
            themes_dir,
            no_color,
            overrides,
        } = settings;
        let mut toasts = Toasts::default();
        for warning in &warnings {
            tracing::warn!("{warning}");
        }
        if let Some(first) = warnings.first() {
            toasts.error(match warnings.len() - 1 {
                0 => first.clone(),
                more => format!("{first} (and {more} more in the log)"),
            });
        }
        let status = services.player.status();
        let config_label = if config_file.as_os_str().is_empty() {
            String::new()
        } else {
            tilde(&config_file, &places.home)
        };
        let themes_label = tilde(&themes_dir, &places.home);
        let home = places.home.clone();
        let mut app = Self {
            state: AppState {
                status,
                ui,
                terminal: ASSUMED_TERMINAL,
                toasts,
                ..AppState::default()
            },
            screen: views(library, places, config_label.clone()),
            executor: IntentExecutor::new(
                Arc::clone(&services.player),
                Arc::clone(&services.library_control),
                options,
            ),
            player: services.player,
            library: services.library,
            playlists: services.playlists,
            clock: services.clock,
            inspections: services.inspections,
            inspecting: None,
            keymap,
            theme,
            inline_theme,
            icons,
            dirty: true,
            media: Box::new(NoopControls),
            media_shown: None,
            seeks: SeekWatch::default(),
            settings: Vec::new(),
            editor: SettingsEditor::new(
                config,
                Look {
                    themes_dir,
                    themes_label,
                    no_color,
                    overrides,
                },
            ),
            config_file,
            home,
            config_label,
            artwork_shown: None,
            devices: None,
            commands: None,
            pending_commands: None,
            reread: Vec::new(),
        };
        app.read_settings();
        app
    }

    /// Where Settings reads the output devices from.
    pub fn set_device_list(&mut self, devices: Box<dyn DeviceList>) {
        self.devices = Some(devices);
    }

    /// How artwork is drawn now, for Settings to say.
    pub fn set_artwork_shown(&mut self, artwork: Option<sap_ui::graphics::Artwork>) {
        self.artwork_shown = artwork;
        self.read_settings();
    }

    /// Whether the theme on screen uses color: without it, text art is the ASCII placeholder.
    #[must_use]
    pub fn theme_has_color(&self) -> bool {
        shown_theme(
            &self.theme,
            self.inline_theme.as_ref(),
            self.state.ui.inline,
        )
        .uses_color()
    }

    /// Tells `media` what's playing from now on, and takes its events as [`AppEvent::Media`].
    pub fn set_media_controls(&mut self, media: Box<dyn MediaControls>) {
        self.media = media;
        self.media_shown = None;
        self.follow_media();
    }

    /// The state.
    #[must_use]
    pub const fn state(&self) -> &AppState {
        &self.state
    }

    /// The state, to change (for setting up and for tests).
    pub const fn state_mut(&mut self) -> &mut AppState {
        &mut self.state
    }

    /// The screen, to set up views and overlays in tests.
    #[cfg(test)]
    pub(crate) const fn screen_mut(&mut self) -> &mut Screen {
        &mut self.screen
    }

    /// The display mode the state asks for.
    #[must_use]
    pub fn display_mode(&self) -> DisplayMode {
        display_mode(&self.state)
    }

    /// How long until a view has something to do on its own, if it has: the run loop waits no
    /// longer for an event.
    #[must_use]
    pub fn wake_in(&self) -> Option<Duration> {
        let at = [self.screen.wake_at(), self.state.toasts.expires_at()]
            .into_iter()
            .flatten()
            .min()?;
        Some(at.saturating_duration_since(self.clock.now()))
    }

    /// Whether the screen needs drawing; clears the flag.
    pub const fn take_dirty(&mut self) -> bool {
        std::mem::replace(&mut self.dirty, false)
    }

    /// Carries out `intent`: a setting's change here, the rest through the executor.
    fn run(&mut self, intent: Intent) -> Vec<Effect> {
        match intent {
            Intent::Setting(edit) => return self.edit_setting(edit),
            Intent::RunCommand(target) => return self.plan_commands(target),
            Intent::ConfirmCommand(run) => {
                let pending = self.pending_commands.take();
                return match pending.filter(|_| run) {
                    Some(plan) => self.run_commands(plan),
                    None => Vec::new(),
                };
            }
            Intent::Inspect(locator) => {
                self.inspect(locator);
                return Vec::new();
            }
            _ => {}
        }
        self.executor.execute(
            intent,
            self.library.as_ref(),
            self.playlists.as_ref(),
            &mut self.state,
        )
    }

    /// Applies `event`, returning what the terminal has to do.
    pub fn update(&mut self, event: AppEvent) -> Vec<Effect> {
        let settings_shown = self.settings_shown();
        let effects = match event {
            AppEvent::Key(chord) => {
                let ctx = view_ctx!(self, None);
                let intent = self.screen.key(chord, &ctx);
                intent.map_or_else(Vec::new, |intent| self.run(intent))
            }
            AppEvent::Mouse(mouse) => {
                let ctx = view_ctx!(self, None);
                let intent = self.screen.mouse(mouse, &ctx);
                intent.map_or_else(Vec::new, |intent| self.run(intent))
            }
            AppEvent::Media(event) => {
                let state = &self.state;
                event
                    .intent(&state.status, state.ui.inline)
                    .map_or_else(Vec::new, |intent| self.run(intent))
            }
            AppEvent::Player(event) => {
                if let PlayerEvent::DeviceRefused {
                    device,
                    kept,
                    reason,
                } = &event
                {
                    self.device_refused(device.as_deref(), kept.as_deref(), reason);
                }
                if let Some(message) = self.executor.on_player_event(event, &mut self.state) {
                    tracing::warn!("{message}");
                    self.state.toasts.error(message);
                }
                Vec::new()
            }
            AppEvent::Resize(size) => self.resize(size),
            AppEvent::Library(LibraryEvent::Changed) => {
                self.state.library_version += 1;
                self.refresh_queue();
                Vec::new()
            }
            AppEvent::Library(event) => self.follow_library(event),
            AppEvent::Tick => {
                let ctx = view_ctx!(self, None);
                self.screen.wake(&ctx);
                Vec::new()
            }
            AppEvent::ArtReady => Vec::new(),
            AppEvent::Terminate => {
                self.state.quit = true;
                vec![Effect::Quit]
            }
            AppEvent::CommandsRan(outcome) => {
                self.commands_ran(&outcome);
                vec![Effect::CommandsDone]
            }
            AppEvent::Inspected { locator, read } => {
                self.inspected(locator, read);
                Vec::new()
            }
        };
        for (mode, command) in std::mem::take(&mut self.state.view_commands) {
            self.screen.command(mode, command);
        }
        self.write_held(&effects);
        self.write_settings(settings_shown, &effects);
        self.follow_player();
        self.follow_media();
        // A toast this update made starts its time now, and one whose time is up goes.
        self.state.toasts.tick(self.clock.now(), self.clock.wall());
        self.dirty = true;
        effects
    }

    /// Keeps [`AppState::scans`] up to date (a scan's name is the source's, read when it
    /// starts), tells Sources what was added or refused and Playlists what was listed, and has artwork looked up again when
    /// the library's may have changed: after a scan, and when sources are removed or merged,
    /// which also frees their album ids for others.
    fn follow_library(&mut self, event: LibraryEvent) -> Vec<Effect> {
        let scans = &mut self.state.scans;
        match event {
            LibraryEvent::ScanStarted { source, .. } => {
                let name = self
                    .library
                    .sources()
                    .ok()
                    .and_then(|sources| sources.into_iter().find(|row| row.id == source))
                    .map(|row| row.name)
                    .unwrap_or_default();
                scans.retain(|scan| scan.source != source);
                scans.push(Scan {
                    source,
                    name,
                    read: 0,
                    total: 0,
                });
            }
            LibraryEvent::ScanProgress { source, progress } => {
                if let Some(scan) = scans.iter_mut().find(|scan| scan.source == source) {
                    scan.read = progress.read;
                    scan.total = progress.total;
                }
            }
            LibraryEvent::ScanFinished { source, result } => {
                let name = scans
                    .iter()
                    .position(|scan| scan.source == source)
                    .map(|at| scans.remove(at).name);
                let name = name.as_deref().unwrap_or("the source");
                match result {
                    Err(ScanError::Cancelled) => {
                        self.state.toasts.info(format!("Stopped scanning {name}"));
                    }
                    Err(error) => {
                        tracing::warn!(%error, "a scan stopped");
                        self.state
                            .toasts
                            .error(format!("The scan of {name} stopped: {error}"));
                    }
                    Ok(_) => {}
                }
                // A stopped scan keeps what it wrote.
                return vec![Effect::RefreshArt];
            }
            LibraryEvent::SourceRemoved(_) => return vec![Effect::RefreshArt],
            LibraryEvent::SourceAdded { source, merged } => {
                self.screen
                    .command(ManagerMode::Sources, ViewCommand::SourceAdded(source));
                if !merged.is_empty() {
                    return vec![Effect::RefreshArt];
                }
            }
            LibraryEvent::Failed { error } => {
                tracing::warn!("{error}");
                self.state.toasts.error(capitalized(&error));
            }
            LibraryEvent::AddRefused { path, reason } => {
                let merge = match &reason {
                    AddRefusal::WouldMerge(sources) => Some(sources.len()),
                    _ => None,
                };
                self.screen.command(
                    ManagerMode::Sources,
                    ViewCommand::AddRefused {
                        path,
                        reason: reason.to_string(),
                        merge,
                    },
                );
            }
            LibraryEvent::PlaylistsAdded {
                from,
                playlists,
                new,
            } => self.screen.command(
                ManagerMode::Playlists,
                ViewCommand::PlaylistsAdded {
                    from,
                    playlists,
                    new,
                },
            ),
            LibraryEvent::TagsProgress(progress) => {
                self.state.tag_write = Some(TagWrite {
                    done: progress.done,
                    total: progress.total,
                });
            }
            LibraryEvent::TagsWritten(report) => self.tags_written(&report),
            LibraryEvent::Reread(report) => {
                self.reread_done(&report);
                // A command may have fetched a cover or an artist image.
                if report.read > 0 {
                    return vec![Effect::RefreshArt];
                }
            }
            // Taken before this.
            LibraryEvent::Changed => {}
        }
        Vec::new()
    }

    /// Tag edits were written: a toast says how many files, each failure goes to the error view,
    /// and the Library is told, so its highlight follows the edited track (DESIGN.md §3.6a).
    /// `Ctrl-T` in a tag dialog: plans the command's runs on `target` (DESIGN.md §3.6b), and
    /// runs one at once; more than one, the Library asks first.
    fn plan_commands(&mut self, target: CommandTarget) -> Vec<Effect> {
        let library = &self.editor.config().library;
        let commands = Commands {
            track: &library.track_command,
            album: &library.album_command,
        };
        match CommandPlan::new(target, commands, self.library.as_ref(), &self.home) {
            Ok(None) => Vec::new(),
            Ok(Some(plan)) if plan.runs.len() == 1 => self.run_commands(plan),
            Ok(Some(plan)) => {
                let question = plan.question();
                self.pending_commands = Some(plan);
                self.state
                    .view_commands
                    .push((ManagerMode::Library, ViewCommand::ConfirmCommand(question)));
                Vec::new()
            }
            Err(error) => {
                tracing::warn!(%error, "can't read the tracks to run the command on");
                self.state.toasts.error(format!(
                    "Couldn't read the tracks to run the command on: {error}"
                ));
                Vec::new()
            }
        }
    }

    /// Runs `plan`: the run loop hands the terminal over and takes it (DESIGN.md §3.6b).
    pub(crate) fn run_commands(&mut self, plan: CommandPlan) -> Vec<Effect> {
        self.reread = plan
            .runs
            .iter()
            .flat_map(|run| &run.files)
            .map(|file| Locator::File(file.clone()))
            .collect();
        self.commands = Some(plan);
        vec![Effect::RunCommands]
    }

    /// The track or album command to run, for the run loop.
    pub(crate) const fn take_commands(&mut self) -> Option<CommandPlan> {
        self.commands.take()
    }

    /// Starts reading `locator` for File info, noting what the library recorded of it to tell
    /// whether it changed since. An answer still to come for another file is dropped when it
    /// does.
    fn inspect(&mut self, locator: Locator) {
        let recorded = self.library.file_state(&locator).unwrap_or_else(|error| {
            tracing::warn!(%error, "couldn't read what the library recorded of a file");
            None
        });
        self.inspecting = Some(Inspecting {
            locator: locator.clone(),
            mode: self.state.ui.mode,
            recorded,
        });
        self.inspections.inspect(locator);
    }

    /// A file read for File info: to the view that asked, if it's the file asked about last.
    fn inspected(&mut self, locator: Locator, read: Result<Box<FileInfo>, InspectError>) {
        let Some(asked) = self.inspecting.take_if(|asked| asked.locator == locator) else {
            return;
        };
        let stale = inspect::changed(&read, asked.recorded);
        self.state.view_commands.push((
            asked.mode,
            ViewCommand::FileInfo {
                locator,
                read: read.map_err(|error| error.0),
                stale,
            },
        ));
    }

    /// The commands ran: their files are read again, whether they succeeded or not (one that
    /// failed may have changed some first); each failure goes to the error view, and a toast
    /// sums them up.
    fn commands_ran(&mut self, outcome: &Outcome) {
        let reread = std::mem::take(&mut self.reread);
        if !reread.is_empty() {
            self.executor.reread(reread);
        }
        let summary = outcome.summary();
        let summary = summary.trim_end_matches('.');
        let key = self.errors_key();
        let toasts = &mut self.state.toasts;
        if outcome.failures.is_empty() {
            toasts.info(summary);
            return;
        }
        for failure in &outcome.failures {
            toasts.log(format!(
                "The command failed on {}: {}",
                failure.label, failure.ended
            ));
        }
        toasts.alert(format!("{summary}{key}"));
    }

    /// ` (press !)`: the key that shows the error view, for a toast that sums errors up.
    fn errors_key(&self) -> String {
        self.keymap
            .binding(KeyContext::Global, Action::ShowErrors)
            .and_then(|binding| binding.keys.iter().find(|keys| keys.len() == 1))
            .map(|keys| format!(" (press {})", keys[0].label(self.state.ui.keys)))
            .unwrap_or_default()
    }

    /// The files a command ran on were read again: those that couldn't be go to the error view.
    fn reread_done(&mut self, report: &RereadReport) {
        if report.failed.is_empty() {
            return;
        }
        for failure in &report.failed {
            let path = tilde(Path::new(&failure.location), &self.home);
            self.state
                .toasts
                .log(format!("Couldn't read {path} again: {}", failure.error));
        }
        let failed = u64::try_from(report.failed.len()).unwrap_or(u64::MAX);
        let key = self.errors_key();
        self.state.toasts.alert(format!(
            "Couldn't read {} again{key}",
            count_noun(failed, "file", "files")
        ));
    }

    fn tags_written(&mut self, report: &TagsReport) {
        self.state.tag_write = None;
        let failed = report.failed.len();
        let total = report.written + failed;
        let files = |n: usize| count_noun(u64::try_from(n).unwrap_or(u64::MAX), "file", "files");
        let toasts = &mut self.state.toasts;
        if failed == 0 {
            toasts.info(format!("Wrote {}", files(report.written)));
        } else {
            for failure in &report.failed {
                let path = tilde(Path::new(&failure.location), &self.home);
                toasts.log(format!(
                    "Couldn't write the tags of {path}: {}",
                    failure.error
                ));
            }
            let key = self.errors_key();
            let toasts = &mut self.state.toasts;
            toasts.alert(if report.written == 0 {
                format!("Couldn't write {}{key}", files(failed))
            } else {
                format!(
                    "Wrote {} of {}; {failed} failed{key}",
                    report.written,
                    files(total)
                )
            });
        }
        self.screen.command(
            ManagerMode::Library,
            ViewCommand::TagsWritten {
                written: report.written,
            },
        );
    }

    /// Reads the queue's library tracks again, and the one being heard, so they show the tags the
    /// library has now: after a rescan, or a tag edit (DESIGN.md §4.11). Every copy is read, since
    /// the queue can hold a hidden one. A track the library no longer has keeps what it had.
    fn refresh_queue(&mut self) {
        let state = &mut self.state;
        let mut ids = state.queue.track_ids();
        let heard = state.playing.as_ref().and_then(|entry| entry.track.id);
        if let Some(id) = heard.filter(|id| !ids.contains(id)) {
            ids.push(id);
        }
        if ids.is_empty() {
            return;
        }
        let browse = Browse {
            all_copies: true,
            ..Browse::default()
        };
        let tracks = match self.library.tracks(&TrackSet::Tracks(ids), &browse) {
            Ok(tracks) => tracks,
            Err(error) => {
                tracing::warn!(%error, "couldn't read the queue's tracks again");
                return;
            }
        };
        let tracks: HashMap<TrackId, Arc<Track>> = tracks
            .into_iter()
            .filter_map(|track| track.id.map(|id| (id, Arc::new(track))))
            .collect();
        // The engine's entries, with the gains they were sent.
        let gains: Vec<(EntryId, ReplayGain)> = self
            .executor
            .loaded(state)
            .into_iter()
            .filter_map(|entry| Some((entry, state.queue.get(entry)?.track.replay_gain)))
            .collect();
        state.queue.refresh(&tracks);
        // New ReplayGain tags (a command's) take effect at once.
        for (entry, gain) in gains {
            if state
                .queue
                .get(entry)
                .is_some_and(|queued| queued.track.replay_gain != gain)
            {
                self.executor.refresh_gain(entry, state);
            }
        }
        if let Some(entry) = &mut state.playing
            && let Some(newer) = entry.track.id.and_then(|id| tracks.get(&id))
            && *entry.track != **newer
        {
            entry.track = Arc::clone(newer);
        }
    }

    /// Writes the playlists' held line changes once the Playlists view is done with them
    /// (DESIGN.md §3.8 *When the file is written*): it isn't showing (another mode, or inline),
    /// or sap is quitting or being suspended.
    fn write_held(&mut self, effects: &[Effect]) {
        if !self.playlists.has_held() {
            return;
        }
        let state = &self.state;
        let shown = state.ui.mode == ManagerMode::Playlists && !state.ui.inline;
        if shown && !state.quit && !effects.contains(&Effect::Suspend) {
            return;
        }
        for error in self.playlists.write_all_held() {
            executor::held_failed(&error, &mut self.state);
        }
        self.state.playlists_version += 1;
    }

    /// Reads the player's status, and remembers the entry being heard.
    fn follow_player(&mut self) {
        let state = &mut self.state;
        state.status = self.player.status();
        state.playing = state.status.entry.and_then(|id| {
            state
                .queue
                .get(id)
                .cloned()
                .or_else(|| state.playing.take().filter(|entry| entry.id == id))
        });
    }

    /// Tells the media controls what's changed, where playback is, and whether it jumped there.
    fn follow_media(&mut self) {
        let state = &self.state;
        let current = state.queue.current().and_then(|id| state.queue.get(id));
        let shown = MediaState::new(
            &state.status,
            state.playing.as_ref(),
            current,
            &state.ui,
            !state.queue.is_empty(),
        );
        if self.media_shown.as_ref() != Some(&shown) {
            self.media.publish(&shown);
            self.media_shown = Some(shown);
        }
        let status = &state.status;
        self.media.position(status.position);
        let playing = status.state == PlayState::Playing;
        if self
            .seeks
            .jumped(status.entry, status.position, playing, self.clock.now())
        {
            self.media.seeked(status.position);
        }
    }

    /// Follows the terminal's new size. Inline, the viewport changes height when the player's
    /// arrangement does (expanded ↔ compact, the help bar).
    fn resize(&mut self, size: Size) -> Vec<Effect> {
        let before = self.display_mode();
        self.state.terminal = size;
        let after = self.display_mode();
        if after == before {
            Vec::new()
        } else {
            vec![Effect::Display(after)]
        }
    }

    /// Queues `tracks`, sorts the queue as `sort` says (`--sort`), and plays the first that can
    /// be played. The sort is a queue edit of its own, so undoing it gives `tracks`' order.
    pub fn play(&mut self, tracks: Vec<Track>, sort: Option<QueueSort>) {
        let tracks = tracks.into_iter().map(Arc::new).collect();
        if self.state.queue.apply(QueueOp::Append(tracks)).is_empty() {
            return;
        }
        if let Some(sort) = sort {
            self.executor.sort_queue(sort, &mut self.state);
        }
        if let Some(first) = self.state.queue.entries().first().map(|entry| entry.id) {
            self.executor.play(first, &mut self.state);
        }
        self.follow_player();
        self.dirty = true;
    }

    /// Marks the screen for drawing (after the terminal was given back, say).
    pub const fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// Draws the screen, with artwork from `art`.
    pub fn render(&mut self, frame: &mut Frame<'_>, art: Option<&ArtPainter<'_>>) {
        if self.state.ui.mode == ManagerMode::Settings && !self.state.ui.inline {
            // Their samples follow the running app (`Ctrl-P`, `t`).
            self.read_settings();
        }
        let ctx = view_ctx!(self, art);
        self.screen.render(frame, &ctx);
    }
}

/// `text` with its first letter a capital, for a message that starts a toast.
fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}
