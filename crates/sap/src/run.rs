// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The terminal UI's run loop (DESIGN.md §4.3, §4.6 *Startup*).
//!
//! Startup failures (no library, no audio device, nothing playable) are errors before the
//! terminal is taken over. Then: the terminal probe, the session, an input thread, and the loop
//! `recv → update → apply effects → draw`. The input thread pauses whenever the session asks
//! the terminal for the cursor position (placing an inline viewport) and while suspended. The loop wakes on each whole second of the playing
//! track's position to move the position bar.

use std::collections::VecDeque;
use std::io::{self, IsTerminal as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use anyhow::{Context as _, bail};
use ratatui::layout::Size;
use sap_audio::engine::{AudioEngine, EngineOptions};
use sap_audio::output::{Backend, CpalOutput};
use sap_core::model::{PlaylistKind, Track};
use sap_core::ports::{ArtProvider, SystemClock};
use sap_core::status::PlayState;
use sap_library::art::{ArtResolver, ArtSettings};
use sap_library::playlists::{PlaylistSettings, PlaylistStore};
use sap_library::sources::FolderSource;
use sap_library::{LibraryDb, LibraryService, ReadConn, TagReader};
use sap_ui::graphics::{ArtPainter, ArtworkCache, ArtworkSetting, GraphicsCaps, ProbeOutcome};
use sap_ui::graphics::{Artwork, CellWatch, probe, window_cell};
use sap_ui::terminal::{
    Crossterm, DisplayMode, ScreenHook, SessionOptions, TerminalSession, bytes_written,
    install_panic_hook,
};
use sap_ui::views::Places;

use crate::app::{
    App, AppEvent, BackgroundInspections, Effect, EventBus, ExecutorOptions, Overrides, Player,
    Services, Settings,
};
use crate::bootstrap::Startup;
use crate::cli::Cli;
use crate::commands::{self, Ended, Failure, Outcome};
use crate::config::{self, Config};
use crate::input::{self, InputReader};
use crate::play_names;
use crate::play_paths::{self, Item, Play};
use crate::session::{Display, SessionStore};
use crate::timing::{self, FrameClock};

/// Why sap won't start when it isn't in a terminal.
pub const NO_TERMINAL: &str =
    "sap needs a terminal: run it in one, not with its input or output redirected";

/// How long the loop sleeps when nothing is playing.
const IDLE_WAIT: Duration = Duration::from_secs(1);

/// A little past the next whole second, so the position has moved on when the loop wakes.
const TICK_SLACK: Duration = Duration::from_millis(5);

/// Runs the terminal UI until the user quits.
///
/// # Errors
///
/// What stops sap from starting (printed before the terminal is taken over), or a terminal
/// that stops working.
pub fn run_tui(startup: &Startup, cli: &Cli) -> anyhow::Result<()> {
    timing::init();
    let terminal = io::stdin().is_terminal() && io::stdout().is_terminal();
    if !(terminal || play_paths::reads_stdin(&cli.items)) {
        bail!("{NO_TERMINAL}");
    }
    let mut config = startup.config.clone();
    // `--theme` is the run's theme, inline too.
    if let Some(theme) = &cli.theme {
        config.ui.theme.clone_from(theme);
        config.ui.inline_theme.clone_from(theme);
    }
    // The library first: the command line's playlists are read from it.
    let paths = &startup.paths;
    LibraryDb::open(&paths.db_file)
        .with_context(|| format!("can't open the library {}", paths.db_file.display()))?;
    let read = || {
        ReadConn::open(&paths.db_file, config.library.ignore_articles.clone())
            .with_context(|| format!("can't read the library {}", paths.db_file.display()))
    };
    let library = read()?;
    let playlists = PlaylistStore::new(read()?, playlist_settings(&config, &paths.playlists_dir));
    let tracks = command_line_tracks(cli, &playlists, &paths.home)?;

    let caps = probe();
    tracing::info!("terminal: {}", caps.summary());

    let bus = EventBus::new();
    let service = LibraryService::spawn(&paths.db_file, bus.library_sink())
        .context("can't start the library service")?;
    let backend = backend(&config);
    let engine = start_engine(&config, backend, &bus)?;
    let player: Arc<dyn Player> = Arc::new(engine.handle());
    let (mut cache, art) = artwork(&config, cli, paths, &caps, &bus);

    let settings = settings(&config, startup, cli);
    // What `ui.artwork` asks for; `fit_text_art` keeps the cache at what the theme allows.
    let wanted = cache.artwork();
    // Preferences after every run; the session only after one without paths (C6).
    let store = SessionStore::new(paths.state_dir.clone());
    let remember = Remember {
        store: &store,
        session: cli.items.is_empty(),
    };
    let preferences = store.load_preferences();
    let saved = remember.session.then(|| store.load_session());
    let saved_display = saved.as_ref().map(|session| session.value.display);
    let mut app = App::new(
        settings,
        ExecutorOptions::new(&config),
        Services {
            player,
            library: Box::new(library),
            library_control: Arc::new(service.handle()),
            playlists: Box::new(playlists),
            clock: Arc::new(SystemClock),
            inspections: Arc::new(BackgroundInspections::new(
                Arc::new(sap_library::TagReader::new()),
                bus.sender(),
            )),
        },
    );
    app.restore(&store, preferences, saved, &config);
    app.state_mut().ui.inline = starts_inline(cli, &config, &caps, saved_display);
    let artwork = text_art_for(wanted, app.theme_has_color());
    if artwork != cache.artwork() {
        cache.configure(artwork, &caps);
    }
    if let Ok((width, height)) = ratatui::crossterm::terminal::size() {
        app.state_mut().terminal = Size::new(width, height);
    }
    if !tracks.is_empty() {
        app.play(tracks, cli.sort);
    }
    app.set_artwork_shown(cache.artwork());
    app.set_device_list(Box::new(CpalOutput::new(backend)));
    if config.ui.media_controls {
        app.set_media_controls(media_controls(true, &bus, &art));
    }

    install_panic_hook();
    let options = SessionOptions {
        mouse: config.ui.mouse,
        keyboard_enhancement: caps.keyboard,
        inline_exit: config.ui.inline_exit.into(),
    };
    let mut session = TerminalSession::open(Crossterm::new(), app.display_mode(), options)
        .context("can't set up the terminal")?;
    follow_session(&mut app, &session);
    let input = InputReader::spawn(input::Terminal, bus.sender());
    watch_signals(&bus);

    let result = event_loop(
        &mut app,
        &mut session,
        &mut cache,
        &bus,
        &input,
        &Live {
            caps: &caps,
            art: &art,
        },
        wanted,
    );
    // Saved only on the way out (quitting, SIGTERM, SIGHUP), so nothing is written while sap
    // runs. Before the terminal: after SIGHUP it may be gone.
    remember.save(&app);
    let closed = session.close(&mut cache);
    drop(engine);
    drop(service);
    result?;
    closed.context("can't put the terminal back")
}

/// The tracks the command line's items name, files shown under `home` with `~`.
fn command_line_tracks(
    cli: &Cli,
    playlists: &PlaylistStore,
    home: &Path,
) -> anyhow::Result<Vec<Track>> {
    if play_paths::reads_stdin(&cli.items) {
        piped_tracks(cli, playlists, home)
    } else {
        let items = play_paths::with_stdin(&cli.items, io::empty())?;
        tracks_to_play(&items, playlists, home)
    }
}

/// The tracks the command line's paths name, `-` among them, and the terminal checked. The
/// paths are read from stdin first, so what's wrong with them is said even without a terminal;
/// then stdout must be the terminal, which takes stdin's place for keys. (Without `-`, stdin
/// and stdout must be the terminal before anything is read.)
fn piped_tracks(cli: &Cli, playlists: &PlaylistStore, home: &Path) -> anyhow::Result<Vec<Track>> {
    if io::stdin().is_terminal() {
        bail!("`-` reads paths from stdin, but nothing is piped in");
    }
    let items = play_paths::with_stdin(&cli.items, io::stdin().lock())
        .context("can't read the paths on stdin")?;
    if items.is_empty() {
        bail!("nothing to play: no paths on stdin");
    }
    let tracks = tracks_to_play(&items, playlists, home)?;
    if !io::stdout().is_terminal() {
        bail!("{NO_TERMINAL}");
    }
    attach_terminal()?;
    Ok(tracks)
}

/// Puts the terminal in stdin's place, once the paths piped in have been read: keys, the probe
/// and raw mode all use stdin.
#[cfg(unix)]
fn attach_terminal() -> anyhow::Result<()> {
    let tty = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .map_err(|_| anyhow::anyhow!("{NO_TERMINAL}"))?;
    rustix::stdio::dup2_stdin(&tty).context("can't read keys from the terminal")?;
    Ok(())
}

#[cfg(not(unix))]
fn attach_terminal() -> anyhow::Result<()> {
    bail!("`-` isn't supported here yet")
}

/// The UI from `config` (the file's, with the command line's overrides), and for the Settings
/// mode the file's own values, what the command line overrides, and the file.
fn settings(config: &Config, startup: &Startup, cli: &Cli) -> Settings {
    let paths = &startup.paths;
    let mut settings = Settings::new(
        config,
        &paths.themes_dir,
        std::env::var_os("NO_COLOR").as_deref(),
    );
    settings.places = Places {
        home: paths.home.clone(),
        music: paths.music_dir.clone(),
    };
    settings.config_file.clone_from(&paths.config_file);
    settings.config = startup.config.clone();
    settings.overrides = overrides(cli);
    settings
}

/// What the command line overrides for this run, for Settings to say.
fn overrides(cli: &Cli) -> Overrides {
    Overrides {
        theme: cli.theme.clone(),
        inline_theme: cli.theme.clone(),
        no_art: cli.no_art,
        display: if cli.fullscreen {
            Some("--fullscreen")
        } else if cli.inline {
            Some("--inline")
        } else {
            None
        },
    }
}

/// Where playlists live and how they're written, from `[playlists]` and the resolved directory.
fn playlist_settings(config: &Config, dir: &std::path::Path) -> PlaylistSettings {
    PlaylistSettings {
        dir: dir.to_owned(),
        paths: config.playlists.paths.into(),
        upgrade: config.playlists.upgrade,
        all_copies: config.library.duplicates == config::Duplicates::All,
    }
}

/// The tracks `items` play, what's wrong with them said on stderr.
fn tracks_to_play(
    items: &[Item],
    playlists: &PlaylistStore,
    home: &Path,
) -> anyhow::Result<Vec<Track>> {
    if items.is_empty() {
        return Ok(Vec::new());
    }
    let found = queued(items, playlists, home);
    for problem in &found.problems {
        eprintln!("sap: {problem}");
    }
    if found.tracks.is_empty() {
        bail!("nothing to play");
    }
    Ok(found.tracks)
}

/// What the command line queues, and what's wrong with it.
#[derive(Debug, Default)]
struct Queued {
    /// The tracks, in play order.
    tracks: Vec<Track>,
    /// One line for each problem, without `sap: `.
    problems: Vec<String>,
}

/// The tracks `items` play, each one's in its place: audio files with their tags (an
/// unreadable one left out), and playlists, by file or by name, as loading them in the
/// Playlists view queues them (a stream left out). Files are shown under `home` with `~`.
fn queued(items: &[Item], playlists: &PlaylistStore, home: &Path) -> Queued {
    let found = play_paths::collect(items);
    let mut queued = Queued {
        tracks: Vec::new(),
        problems: found.problems,
    };
    let reader = TagReader::new();
    // Read the first time a name needs them.
    let mut listed: Option<Vec<PathBuf>> = None;
    for item in found.items {
        match item {
            Play::Files(files) => {
                for file in files {
                    match reader.read(&file) {
                        Ok(track) => queued.tracks.push(track),
                        Err(error) => queued.problems.push(format!("{}: {error}", file.display())),
                    }
                }
            }
            Play::Playlist(path) => add_playlist(&path, playlists, &mut queued),
            Play::Named { name, item } => {
                let listed = match &listed {
                    Some(listed) => listed,
                    None => match playlists.listed_files() {
                        Ok(files) => listed.insert(files),
                        Err(error) => {
                            queued
                                .problems
                                .push(format!("{name}: can't read the playlists: {error}"));
                            continue;
                        }
                    },
                };
                match play_names::find(&name, listed) {
                    Ok(path) => add_playlist(path, playlists, &mut queued),
                    Err(unmatched) => queued
                        .problems
                        .push(play_names::unmatched_text(&name, item, &unmatched, home)),
                }
            }
        }
    }
    queued
}

/// Adds the tracks of the playlist file at `path`, saying what's left out as loading it in the
/// Playlists view does, and the streams it can't play.
fn add_playlist(path: &Path, playlists: &PlaylistStore, queued: &mut Queued) {
    let read = match playlists.file_tracks(path) {
        Ok(read) => read,
        Err(error) => {
            queued.problems.push(format!("{}: {error}", path.display()));
            return;
        }
    };
    let name = path.file_stem().map_or_else(
        || path.display().to_string(),
        |stem| stem.to_string_lossy().into_owned(),
    );
    for skipped in &read.skipped {
        queued.problems.push(format!(
            "{name}: line {} skipped: {}",
            skipped.number, skipped.error
        ));
    }
    let before = queued.tracks.len();
    let entries = read.tracks.len();
    queued.tracks.extend(read.tracks.into_iter().flatten());
    let added = queued.tracks.len() - before;
    if PlaylistKind::of(path) == Some(PlaylistKind::Filter) {
        if added == 0 {
            queued.problems.push(format!("{name} matches no tracks"));
        }
    } else if added < entries {
        let streams = entries - added;
        let streams = if streams == 1 {
            "1 stream".to_owned()
        } else {
            format!("{streams} streams")
        };
        queued.problems.push(format!("{name}: {streams} left out"));
    }
}

/// The audio backend `playback.backend` names, or `auto` for one that isn't available here.
fn backend(config: &Config) -> Backend {
    match config.playback.backend {
        config::Backend::Auto => Backend::Auto,
        config::Backend::Pipewire => Backend::PipeWire,
        config::Backend::Pulseaudio => Backend::PulseAudio,
        config::Backend::Alsa => Backend::Alsa,
        config::Backend::Jack => Backend::Jack,
        other => {
            tracing::warn!("playback.backend {other:?} isn't available here; using auto");
            Backend::Auto
        }
    }
}

fn start_engine(config: &Config, backend: Backend, bus: &EventBus) -> anyhow::Result<AudioEngine> {
    let device = Some(config.playback.device.clone()).filter(|device| device != "default");
    AudioEngine::spawn(
        EngineOptions {
            backend: Box::new(CpalOutput::new(backend)),
            device,
            // A folder source opens any local file, inside it or not.
            opener: Arc::new(FolderSource::new("/")),
            volume: 100,
            muted: false,
        },
        bus.player_sink(),
    )
    .context("can't start audio playback")
}

fn artwork(
    config: &Config,
    cli: &Cli,
    paths: &crate::bootstrap::Paths,
    caps: &GraphicsCaps,
    bus: &EventBus,
) -> (ArtworkCache, Arc<dyn ArtProvider>) {
    let settings = ArtSettings {
        cover_names: config.library.cover_names.clone(),
        artist_images: config.library.artist_images.clone(),
        prefer_embedded: config.library.prefer_embedded_art,
        cache_limit: config.library.art_cache_size.0,
    };
    let sender = bus.sender();
    let notify = move || {
        let _ = sender.send(AppEvent::ArtReady);
    };
    let setting = if cli.no_art {
        ArtworkSetting::Off
    } else {
        config.ui.artwork.into()
    };
    let art: Arc<dyn ArtProvider> =
        match ArtResolver::open(&paths.db_file, &paths.art_dir, settings) {
            Ok(resolver) => Arc::new(resolver),
            Err(error) => {
                tracing::warn!("no artwork: {error}");
                let none: Arc<dyn ArtProvider> = Arc::new(NoArt);
                return (ArtworkCache::threaded(Arc::clone(&none), || {}), none);
            }
        };
    let mut cache = ArtworkCache::threaded(Arc::clone(&art), notify);
    cache.configure(setting.resolve(caps), caps);
    (cache, art)
}

/// What the run loop needs to apply settings changed in Settings: the terminal probe's answer,
/// for artwork, and where artwork comes from, for media controls.
struct Live<'a> {
    caps: &'a GraphicsCaps,
    art: &'a Arc<dyn ArtProvider>,
}

/// `artwork`, unless it's colored text art and the theme has no color (`NO_COLOR`, `mono`):
/// then no artwork.
fn text_art_for(artwork: Option<Artwork>, theme_has_color: bool) -> Option<Artwork> {
    match artwork {
        Some(Artwork::Blocks) if !theme_has_color => None,
        artwork => artwork,
    }
}

/// Keeps the cache at the artwork the theme on screen allows, `wanted` being what `ui.artwork`
/// asks for: that theme changes with the display mode (`ui.inline_theme`) and in Settings.
fn fit_text_art(
    app: &mut App,
    session: &mut TerminalSession<Crossterm>,
    cache: &mut ArtworkCache,
    wanted: Option<Artwork>,
    caps: &GraphicsCaps,
) -> io::Result<()> {
    let artwork = text_art_for(wanted, app.theme_has_color());
    if artwork != cache.artwork() {
        cache.reconfigure(artwork, caps, session.out())?;
        app.set_artwork_shown(cache.artwork());
        session.force_redraw();
        app.mark_dirty();
    }
    Ok(())
}

/// The desktop's media controls, `on` or not: MPRIS (Linux, with the `mpris` feature), showing
/// covers from `art`.
#[cfg_attr(
    not(all(feature = "mpris", target_os = "linux")),
    expect(unused_variables, reason = "no media controls here")
)]
fn media_controls(
    on: bool,
    bus: &EventBus,
    art: &Arc<dyn ArtProvider>,
) -> Box<dyn crate::media::MediaControls> {
    #[cfg(all(feature = "mpris", target_os = "linux"))]
    if on {
        return Box::new(crate::media::MprisControls::start(
            bus.sender(),
            Arc::clone(art),
        ));
    }
    Box::new(crate::media::NoopControls)
}

/// A provider with no artwork, when the resolver can't open.
struct NoArt;

impl ArtProvider for NoArt {
    fn load(
        &self,
        _key: &sap_core::model::ArtKey,
    ) -> Result<Option<Vec<u8>>, sap_core::ports::ArtError> {
        Ok(None)
    }
}

/// Where the state is saved, and whether the session is (C6: not after a launch with paths).
struct Remember<'a> {
    store: &'a SessionStore,
    session: bool,
}

impl Remember<'_> {
    fn save(&self, app: &App) {
        app.save(self.store, self.session);
    }
}

/// Sends [`AppEvent::Terminate`] on `SIGTERM` and `SIGHUP` (the terminal window closing), so
/// sap saves and quits.
fn watch_signals(bus: &EventBus) {
    #[cfg(unix)]
    {
        use signal_hook::consts::{SIGHUP, SIGTERM};
        use signal_hook::iterator::Signals;
        let mut signals = match Signals::new([SIGTERM, SIGHUP]) {
            Ok(signals) => signals,
            Err(error) => {
                tracing::warn!(%error, "can't watch for SIGTERM and SIGHUP");
                return;
            }
        };
        let sender = bus.sender();
        let spawned = std::thread::Builder::new()
            .name("signals".to_owned())
            .spawn(move || {
                if let Some(signal) = signals.forever().next() {
                    tracing::info!(signal, "quitting on a signal");
                    let _ = sender.send(AppEvent::Terminate);
                }
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "can't watch for SIGTERM and SIGHUP");
        }
    }
    #[cfg(not(unix))]
    let _ = bus;
}

/// Whether to start inline: the command line says, else paths mean inline, else `ui.start`,
/// `last` being the saved session's display mode. Inline needs a terminal that answered the
/// probe (it asks for the cursor position).
fn starts_inline(cli: &Cli, config: &Config, caps: &GraphicsCaps, saved: Option<Display>) -> bool {
    let wanted = if cli.fullscreen {
        false
    } else if cli.inline || !cli.items.is_empty() {
        true
    } else {
        match config.ui.start {
            config::Start::Inline => true,
            config::Start::Fullscreen => false,
            config::Start::Last => saved == Some(Display::Inline),
        }
    };
    wanted && caps.outcome == ProbeOutcome::Answered
}

/// Keeps the app's display mode in step with the session's, which falls back to full screen
/// when inline can't be placed.
fn follow_session(app: &mut App, session: &TerminalSession<Crossterm>) {
    if session.mode() == DisplayMode::FullScreen {
        app.state_mut().ui.inline = false;
    }
}

/// A track or album command running on its thread, the terminal handed over (DESIGN.md §3.6b).
struct Running<'a> {
    /// The input reader, paused: the command has the terminal's input.
    paused: input::Paused<'a>,
    worker: thread::JoinHandle<()>,
    /// Effects that change the terminal, applied once it's back.
    deferred: Vec<Effect>,
}

/// Hands the terminal over to the command the app holds, as `Ctrl-Z` would to the shell, and
/// runs it on a thread of its own: the loop goes on handling the player, the library and the
/// media keys, without drawing, until [`AppEvent::CommandsRan`].
fn hand_over<'a>(
    app: &mut App,
    session: &mut TerminalSession<Crossterm>,
    cache: &mut ArtworkCache,
    bus: &EventBus,
    input: &'a InputReader,
) -> anyhow::Result<Option<Running<'a>>> {
    let Some(plan) = app.take_commands() else {
        return Ok(None);
    };
    let planned = plan.runs.len();
    let paused = input.pause();
    session.suspend(cache)?;
    let sender = bus.sender();
    let spawned = thread::Builder::new()
        .name("sap-commands".to_owned())
        .spawn(move || {
            let outcome = commands::run_in_terminal(&plan);
            let _ = sender.send(AppEvent::CommandsRan(outcome));
        });
    match spawned {
        Ok(worker) => Ok(Some(Running {
            paused,
            worker,
            deferred: Vec::new(),
        })),
        Err(error) => {
            tracing::error!("can't start the commands' thread: {error}");
            session.resume(cache)?;
            drop(paused);
            let outcome = Outcome {
                planned,
                ran: 0,
                failures: vec![Failure {
                    label: "the commands".to_owned(),
                    ended: Ended::NotStarted(error.to_string()),
                }],
            };
            let _ = bus.sender().send(AppEvent::CommandsRan(outcome));
            Ok(None)
        }
    }
}

/// Takes the terminal back from finished commands, giving the effects held meanwhile.
fn take_back(
    running: Running<'_>,
    session: &mut TerminalSession<Crossterm>,
    cache: &mut ArtworkCache,
) -> anyhow::Result<Vec<Effect>> {
    if running.worker.join().is_err() {
        tracing::error!("the commands' thread panicked");
    }
    session.resume(cache)?;
    drop(running.paused);
    Ok(running.deferred)
}

fn event_loop(
    app: &mut App,
    session: &mut TerminalSession<Crossterm>,
    cache: &mut ArtworkCache,
    bus: &EventBus,
    input: &InputReader,
    live: &Live<'_>,
    mut wanted: Option<Artwork>,
) -> anyhow::Result<()> {
    // A font size change is a resize with a new cell size.
    let mut cells = CellWatch::new(window_cell());
    let mut running: Option<Running<'_>> = None;
    // Frame timings, when `sap_timing` is on (DESIGN.md §7.7); the summary is logged on the way
    // out.
    let mut clock = FrameClock::new();
    loop {
        if cache.poll() {
            app.mark_dirty();
        }
        if running.is_none() {
            fit_text_art(app, session, cache, wanted, live.caps)?;
        }
        if running.is_none() && app.take_dirty() {
            draw(app, session, cache, input, &mut clock)?;
        }
        let (effects, resized) = take_events(app, bus, &mut clock);
        if resized
            && running.is_none()
            && let Some(cell) = cells.changed(window_cell())
            && cache.set_cell(cell, session.out())?
        {
            tracing::debug!(
                width = cell.width,
                height = cell.height,
                "the cell size changed"
            );
            app.mark_dirty();
        }
        let mut effects = VecDeque::from(effects);
        while let Some(effect) = effects.pop_front() {
            if running.is_some() {
                match effect {
                    Effect::Quit => return Ok(()),
                    Effect::RefreshArt => cache.refresh_library(),
                    Effect::CommandsDone => {
                        if let Some(done) = running.take() {
                            effects.extend(take_back(done, session, cache)?);
                            follow_session(app, session);
                            // A resize meanwhile may have changed the cell size.
                            if let Some(cell) = cells.changed(window_cell()) {
                                cache.set_cell(cell, session.out())?;
                            }
                            app.mark_dirty();
                        }
                    }
                    other => {
                        if let Some(running) = &mut running {
                            running.deferred.push(other);
                        }
                    }
                }
                continue;
            }
            match effect {
                Effect::Display(mode) => {
                    // Inline asks for the cursor position.
                    let _paused = mode.is_inline().then(|| input.pause());
                    session.switch(mode, cache)?;
                    follow_session(app, session);
                }
                Effect::Redraw => session.force_redraw(),
                Effect::RefreshArt => cache.refresh_library(),
                Effect::InlineExit(exit) => session.set_inline_exit(exit),
                Effect::Artwork(artwork) => {
                    wanted = ArtworkSetting::from(artwork).resolve(live.caps);
                    let artwork = text_art_for(wanted, app.theme_has_color());
                    cache.reconfigure(artwork, live.caps, session.out())?;
                    app.set_artwork_shown(cache.artwork());
                    session.force_redraw();
                }
                Effect::Mouse(on) => session.set_mouse(on)?,
                Effect::MediaControls(on) => {
                    app.set_media_controls(media_controls(on, bus, live.art));
                }
                Effect::Suspend => {
                    let _paused = input.pause();
                    session.suspend(cache)?;
                    stop_this_process();
                    session.resume(cache)?;
                    follow_session(app, session);
                    app.mark_dirty();
                }
                Effect::RunCommands => {
                    running = hand_over(app, session, cache, bus, input)?;
                }
                // Nothing was handed over.
                Effect::CommandsDone => {}
                Effect::Quit => return Ok(()),
            }
        }
    }
}

/// Draws a frame, and follows a screen change the draw made (an inline viewport falling back to
/// full screen).
fn draw(
    app: &mut App,
    session: &mut TerminalSession<Crossterm>,
    cache: &mut ArtworkCache,
    input: &InputReader,
    clock: &mut FrameClock,
) -> anyhow::Result<()> {
    // Placing the inline viewport again asks for the cursor position.
    let _paused = session.draw_queries().then(|| input.pause());
    let painter = ArtPainter::new(cache);
    clock.drawing(bytes_written());
    let mut render = None;
    session.draw(|frame| {
        let start = clock.now();
        app.render(frame, Some(&painter));
        render = start.map(|start| start.elapsed());
    })?;
    clock.drawn(render, bytes_written());
    let used = painter.into_used();
    cache.update(used);
    if session.take_screen_change() {
        ScreenHook::enter(cache);
        follow_session(app, session);
    }
    Ok(())
}

/// Waits for an event, or for the time to tick, then updates the app with it and with every
/// event waiting behind it. The effects they asked for, and whether the terminal resized.
fn take_events(app: &mut App, bus: &EventBus, clock: &mut FrameClock) -> (Vec<Effect>, bool) {
    let (event, sent) = bus
        .recv_stamped(wait(app))
        .unwrap_or((AppEvent::Tick, None));
    let mut resized = matches!(event, AppEvent::Resize(_));
    let (kind, start) = (event.kind(), clock.now());
    let mut effects = app.update(event);
    clock.updated(kind, sent, start);
    while let Some((event, sent)) = bus.try_recv_stamped() {
        resized |= matches!(event, AppEvent::Resize(_));
        let (kind, start) = (event.kind(), clock.now());
        effects.extend(app.update(event));
        clock.updated(kind, sent, start);
    }
    (effects, resized)
}

/// How long to wait for an event: until the position reaches its next whole second while
/// playing, so the position bar moves, and no longer than until a view has something to do.
fn wait(app: &App) -> Duration {
    let status = &app.state().status;
    let tick = if status.state == PlayState::Playing {
        let into_second = Duration::from_nanos(u64::from(status.position.subsec_nanos()));
        Duration::from_secs(1).saturating_sub(into_second) + TICK_SLACK
    } else {
        IDLE_WAIT
    };
    app.wake_in().map_or(tick, |wake| tick.min(wake))
}

/// Stops sap the way `Ctrl-Z` stops a program, until the shell's `fg`. The terminal has been
/// put back by then.
fn stop_this_process() {
    #[cfg(unix)]
    {
        use rustix::process::{Signal, getpid, kill_process};
        if let Err(error) = kill_process(getpid(), Signal::TSTP) {
            tracing::error!("can't suspend: {}", io::Error::from(error));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration as D;

    use sap_audio::engine::PlayerCommand;
    use sap_core::model::{AudioProperties, Codec, Locator};

    use sap_core::ports::PlaylistRead as _;
    use sap_library::fixture::{LibraryFixture, track};

    use super::*;
    use crate::cli::CliItem;
    use crate::harness::AppHarness;

    fn caps(outcome: ProbeOutcome) -> GraphicsCaps {
        GraphicsCaps {
            image: None,
            cell: None,
            tmux: false,
            true_color: true,
            keyboard: false,
            outcome,
            elapsed: D::ZERO,
        }
    }

    #[test]
    fn colored_text_art_goes_without_color() {
        let kitty = Some(Artwork::Image(sap_ui::graphics::ImageProtocol::Kitty));
        assert_eq!(
            text_art_for(Some(Artwork::Blocks), true),
            Some(Artwork::Blocks)
        );
        assert_eq!(text_art_for(Some(Artwork::Blocks), false), None);
        assert_eq!(
            text_art_for(kitty, false),
            kitty,
            "images keep their colors"
        );
        assert_eq!(text_art_for(None, false), None);
    }

    #[test]
    fn paths_start_inline_unless_told_otherwise() {
        let answered = caps(ProbeOutcome::Answered);
        let config = Config::default();
        let with_paths = Cli {
            items: vec![CliItem::Path("album".into())],
            ..Cli::default()
        };
        assert!(starts_inline(&with_paths, &config, &answered, None));
        let full = Cli {
            fullscreen: true,
            ..with_paths
        };
        assert!(
            !starts_inline(&full, &config, &answered, None),
            "--fullscreen"
        );
        assert!(
            !starts_inline(&Cli::default(), &config, &answered, None),
            "no paths: full screen"
        );
        let inline = Cli {
            inline: true,
            ..Cli::default()
        };
        assert!(starts_inline(&inline, &config, &answered, None), "--inline");
        let mut config = Config::default();
        config.ui.start = config::Start::Inline;
        assert!(
            starts_inline(&Cli::default(), &config, &answered, None),
            "ui.start"
        );
        assert!(
            !starts_inline(&inline, &config, &caps(ProbeOutcome::TimedOut), None),
            "a terminal that didn't answer can't place an inline viewport"
        );
        // `last`, the default: the saved display mode, unless paths or a flag say otherwise.
        let config = Config::default();
        let last = Some(Display::Inline);
        assert!(starts_inline(&Cli::default(), &config, &answered, last));
        assert!(!starts_inline(
            &Cli::default(),
            &config,
            &answered,
            Some(Display::Fullscreen)
        ));
        assert!(
            !starts_inline(&Cli::default(), &config, &answered, None),
            "nothing saved"
        );
        let fullscreen = Cli {
            fullscreen: true,
            ..Cli::default()
        };
        assert!(!starts_inline(&fullscreen, &config, &answered, last));
    }

    #[test]
    fn the_loop_wakes_when_the_filter_bar_is_due() {
        let mut harness = AppHarness::new();
        let music = harness.library().source("Music", "/music");
        let mut track = Track::untagged(
            Locator::File("/music/a.flac".into()),
            AudioProperties::new(Codec::Flac),
        );
        track.artist = Some("Rush".to_owned());
        harness.library().add(music, track);
        harness.keys("tab r");
        assert_eq!(wait(harness.app()), D::from_millis(150));
        harness.advance(D::from_millis(100));
        assert_eq!(wait(harness.app()), D::from_millis(50));
        harness.advance(D::from_millis(50));
        assert_eq!(wait(harness.app()), IDLE_WAIT, "applied");

        // Inline the Library isn't drawn, and the tick still applies the filter.
        harness.keys("tab u ctrl-f");
        assert!(harness.app().state().ui.inline);
        harness.advance(D::from_millis(150));
        assert_eq!(wait(harness.app()), IDLE_WAIT);
    }

    #[test]
    fn the_loop_wakes_on_each_whole_second_while_playing() {
        let mut harness = AppHarness::new();
        assert_eq!(wait(harness.app()), IDLE_WAIT);
        let track = Track::untagged(
            Locator::File("/a.flac".into()),
            AudioProperties::new(Codec::Flac),
        );
        harness.playing(vec![track], D::from_millis(61_250));
        assert_eq!(wait(harness.app()), D::from_millis(750) + TICK_SLACK);
        harness.keys("space");
        assert_eq!(wait(harness.app()), IDLE_WAIT, "paused");
    }

    #[test]
    fn playing_paths_queues_them_and_loads_the_first() {
        let mut harness = AppHarness::new();
        let tracks: Vec<Track> = ["a", "b"]
            .iter()
            .map(|name| {
                Track::untagged(
                    Locator::File(format!("/{name}.flac").into()),
                    AudioProperties::new(Codec::Flac),
                )
            })
            .collect();
        harness.app_mut().play(tracks, None);
        let queue = &harness.app().state().queue;
        assert_eq!(queue.len(), 2);
        let first = queue.entries()[0].id;
        assert_eq!(queue.current(), Some(first));
        assert_eq!(
            harness.take_commands(),
            [PlayerCommand::Load {
                entry: first,
                locator: Locator::File("/a.flac".into()),
                gain: 1.0,
                start_at: D::ZERO,
                paused: false,
            }]
        );
    }

    /// A store over `library`, its playlist directory under `dir`.
    fn store(library: &LibraryFixture, dir: &Path) -> PlaylistStore {
        PlaylistStore::new(
            library.reader(),
            playlist_settings(&Config::default(), &dir.join("Playlists")),
        )
    }

    #[test]
    fn nothing_playable_is_an_error_before_the_terminal_is_touched() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes.txt"), "not audio").unwrap();
        std::fs::write(dir.path().join("Empty.m3u"), "").unwrap();
        let library = LibraryFixture::new();
        let playlists = store(&library, dir.path());
        let home = Path::new("/home/me");
        let error =
            tracks_to_play(&[Item::Given(dir.path().to_path_buf())], &playlists, home).unwrap_err();
        assert_eq!(error.to_string(), "nothing to play");
        let error = tracks_to_play(
            &[Item::Given(dir.path().join("Empty.m3u"))],
            &playlists,
            home,
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "nothing to play", "an empty playlist");
        let error = tracks_to_play(&[Item::Name("Nowhere".into())], &playlists, home).unwrap_err();
        assert_eq!(
            error.to_string(),
            "nothing to play",
            "a name that isn't listed"
        );
        assert!(
            tracks_to_play(&[], &playlists, home).unwrap().is_empty(),
            "no paths: nothing to queue"
        );
    }

    #[test]
    fn files_folders_and_playlists_play_in_the_order_given() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let write = |name: &str, text: &str| {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            path
        };
        let audio = |name: &str| {
            let path = write(name, "");
            std::fs::copy(sap_fixtures::path("audio/same-song.flac"), &path).unwrap();
            path
        };
        let mut library = LibraryFixture::new();
        let source = library.source("Music", &root.join("Library").display().to_string());
        let tom = root.join("Library/Tom Sawyer.flac");
        library.add(
            source,
            track(tom.to_str().unwrap())
                .artist("Rush")
                .title("Tom Sawyer"),
        );
        let first = audio("a.flac");
        let album = audio("Album/b.flac");
        write("Album/Album.m3u", "b.flac\n");
        write("notes.txt", "not audio");
        write(
            "Lists/Mix.m3u",
            &format!("{}\ngone.flac\nhttp://example.com/stream\n", tom.display()),
        );
        write("Lists/Rock.FLT", "artist=rush\nyeer>1970\n");
        write("Lists/Nothing.flt", "artist=nobody\n");
        let playlists = store(&library, root);

        let found = queued(
            &[
                first.clone(),
                root.join("Lists/Mix.m3u"),
                root.join("Album"),
                root.join("Lists/Rock.FLT"),
                root.join("Lists/Nothing.flt"),
                root.join("notes.txt"),
                root.join("Lists/Nowhere.m3u"),
            ]
            .map(Item::Given),
            &playlists,
            root,
        );
        let played: Vec<&Locator> = found.tracks.iter().map(|track| &track.locator).collect();
        assert_eq!(
            played,
            [
                &Locator::File(first),
                &Locator::File(tom.clone()),
                &Locator::File(root.join("Lists/gone.flac")),
                &Locator::File(album),
                &Locator::File(tom),
            ],
            "each in its place; a gone entry kept; the folder's playlist left out"
        );
        assert_eq!(found.tracks[1].title.as_deref(), Some("Tom Sawyer"));
        let problems: Vec<String> = found
            .problems
            .iter()
            .map(|problem| problem.replace(&format!("{}/", root.display()), ""))
            .collect();
        assert_eq!(problems.len(), 5, "{problems:#?}");
        assert_eq!(problems[0], "Mix: 1 stream left out");
        assert_eq!(
            problems[1],
            "Rock: line 2 skipped: unknown field 'yeer' — did you mean 'year'?"
        );
        assert_eq!(problems[2], "Nothing matches no tracks");
        assert!(problems[3].starts_with("notes.txt: "), "{problems:#?}");
        assert_eq!(
            problems[4], "Lists/Nowhere.m3u: no such file, folder or playlist",
            "no file there, and no playlist by that name"
        );
        assert_eq!(playlists.list().unwrap(), [], "nothing was listed");
    }

    #[test]
    fn listed_playlists_play_by_name_in_their_place() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let lists = root.join("Music/Playlists");
        std::fs::create_dir_all(&lists).unwrap();
        let song = root.join("song.flac");
        std::fs::copy(sap_fixtures::path("audio/same-song.flac"), &song).unwrap();
        let other = root.join("other.flac");
        std::fs::copy(&song, &other).unwrap();
        let mut library = LibraryFixture::new();
        let mut list = |name: &str, text: &str| {
            let path = lists.join(name);
            std::fs::write(&path, text).unwrap();
            let write = library.write();
            write
                .add_playlist_file(&path, std::time::SystemTime::now())
                .unwrap();
            write.commit().unwrap();
        };
        list("Road Trip.m3u8", &format!("{}\n", song.display()));
        list("Rock.m3u", &format!("{}\n", other.display()));
        list("Rock.flt", "genre=rock\n");
        // A folder in the way of a name.
        std::fs::create_dir(root.join("Road Trip")).unwrap();
        std::fs::copy(&other, root.join("Road Trip/folder.flac")).unwrap();
        let playlists = store(&library, root);

        let found = queued(
            &[
                Item::Given("road trip".into()),
                Item::Given(root.join("Road Trip")),
                Item::Name(root.join("Road Trip").display().to_string()),
                Item::Name("Road Trip".into()),
                Item::Given("Rock".into()),
                Item::Name("Rock.m3u".into()),
                Item::Given("Rok".into()),
                Item::Name("Rok".into()),
                Item::Piped("Road Trip".into()),
            ],
            &playlists,
            root,
        );
        let played: Vec<PathBuf> = found
            .tracks
            .iter()
            .map(|track| {
                let Locator::File(path) = &track.locator;
                path.strip_prefix(root).unwrap().to_path_buf()
            })
            .collect();
        assert_eq!(
            played,
            [
                "song.flac",
                "Road Trip/folder.flac",
                "song.flac",
                "other.flac"
            ]
            .map(PathBuf::from),
            "by name ignoring case; the folder is a path; -p gets past a folder"
        );
        let problems: Vec<String> = found
            .problems
            .iter()
            .map(|problem| problem.replace(&root.display().to_string(), "R"))
            .collect();
        assert_eq!(
            problems,
            [
                "Road Trip: no such file or folder",
                "R/Road Trip: no playlist is called that",
                "Rock: 2 playlists are called that (~/Music/Playlists/Rock.m3u, \
                 ~/Music/Playlists/Rock.flt); give the file, or the name with its extension",
                "Rok: no such file, folder or playlist",
                "Rok: no playlist is called that",
            ],
            "a piped line is never a name"
        );
    }
}
