// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The terminal UI's run loop (DESIGN.md §4.3, §4.6 *Startup*).
//!
//! Startup failures (no library, no audio device, nothing playable) are errors before the
//! terminal is taken over. Then: the terminal probe, the session, an input thread, and the loop
//! `recv → update → apply effects → draw`. The input thread pauses whenever the session asks
//! the terminal for the cursor position (placing an inline viewport) and while suspended. The loop wakes on each whole second of the playing
//! track's position to move the position bar.

use std::io::{self, IsTerminal as _};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, bail};
use ratatui::layout::Size;
use sap_audio::engine::{AudioEngine, EngineOptions};
use sap_audio::output::{Backend, CpalOutput};
use sap_core::model::Track;
use sap_core::playlist::PathStyle;
use sap_core::ports::{ArtProvider, SystemClock};
use sap_core::status::PlayState;
use sap_library::art::{ArtResolver, ArtSettings};
use sap_library::playlists::{PlaylistSettings, PlaylistStore};
use sap_library::sources::FolderSource;
use sap_library::{LibraryDb, LibraryService, ReadConn, TagReader};
use sap_ui::graphics::{ArtPainter, ArtworkCache, ArtworkSetting, GraphicsCaps, ProbeOutcome};
use sap_ui::graphics::{Artwork, CellWatch, probe, window_cell};
use sap_ui::terminal::{
    Crossterm, DisplayMode, InlineExit, ScreenHook, SessionOptions, TerminalSession,
    install_panic_hook,
};
use sap_ui::views::Places;

use crate::app::{App, AppEvent, Effect, EventBus, ExecutorOptions, Player, Services, Settings};
use crate::bootstrap::Startup;
use crate::cli::Cli;
use crate::config::{self, Config};
use crate::input::{self, InputReader};
use crate::play_paths;
use crate::session::{Display, SessionStore};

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
    let tracks = command_line_tracks(cli)?;
    let mut config = startup.config.clone();
    if let Some(theme) = &cli.theme {
        config.ui.theme.clone_from(theme);
    }

    let caps = probe();
    tracing::info!("terminal: {}", caps.summary());
    let paths = &startup.paths;
    LibraryDb::open(&paths.db_file)
        .with_context(|| format!("can't open the library {}", paths.db_file.display()))?;
    let read = || {
        ReadConn::open(&paths.db_file, config.library.ignore_articles.clone())
            .with_context(|| format!("can't read the library {}", paths.db_file.display()))
    };
    let library = read()?;
    let playlists = PlaylistStore::new(read()?, playlist_settings(&config, &paths.playlists_dir));

    let bus = EventBus::new();
    let service = LibraryService::spawn(&paths.db_file, bus.library_sink())
        .context("can't start the library service")?;
    let engine = start_engine(&config, &bus)?;
    let player: Arc<dyn Player> = Arc::new(engine.handle());
    let (mut cache, art) = artwork(&config, cli, paths, &caps, &bus);

    let mut settings = Settings::new(
        &config,
        &paths.themes_dir,
        std::env::var_os("NO_COLOR").as_deref(),
    );
    settings.places = Places {
        home: paths.home.clone(),
        music: paths.music_dir.clone(),
    };
    let theme_has_color = settings.theme.uses_color();
    if !theme_has_color && cache.artwork() == Some(Artwork::Blocks) {
        // NO_COLOR and `mono` get the ASCII placeholder instead of colored text art.
        cache.configure(Some(Artwork::Ascii), &caps);
    }
    // Preferences after every run; the session only after one without paths (C6).
    let store = SessionStore::new(paths.state_dir.clone());
    let remember = Remember {
        store: &store,
        config: &config,
        session: cli.paths.is_empty(),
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
        },
    );
    app.restore(&store, preferences, saved, &config);
    app.state_mut().ui.inline = starts_inline(cli, &config, &caps, saved_display);
    if let Ok((width, height)) = ratatui::crossterm::terminal::size() {
        app.state_mut().terminal = Size::new(width, height);
    }
    if !tracks.is_empty() {
        app.play(tracks);
    }
    #[cfg(all(feature = "mpris", target_os = "linux"))]
    if config.ui.media_controls {
        app.set_media_controls(Box::new(crate::media::MprisControls::start(
            bus.sender(),
            Arc::clone(&art),
        )));
    }
    // Only media controls show artwork as a file.
    drop(art);

    install_panic_hook();
    let options = SessionOptions {
        mouse: config.ui.mouse,
        keyboard_enhancement: caps.keyboard,
        inline_exit: match config.ui.inline_exit {
            config::InlineExit::Clear => InlineExit::Clear,
            config::InlineExit::Keep => InlineExit::Keep,
        },
    };
    let mut session = TerminalSession::open(Crossterm::new(), app.display_mode(), options)
        .context("can't set up the terminal")?;
    follow_session(&mut app, &session);
    let input = InputReader::spawn(input::Terminal, bus.sender());
    watch_signals(&bus);

    let result = event_loop(&mut app, &mut session, &mut cache, &bus, &input);
    // Saved only on the way out (quitting, SIGTERM, SIGHUP), so nothing is written while sap
    // runs. Before the terminal: after SIGHUP it may be gone.
    remember.save(&app);
    let closed = session.close(&mut cache);
    drop(engine);
    drop(service);
    result?;
    closed.context("can't put the terminal back")
}

/// The tracks the command line's paths name, and the terminal checked. Without `-`, stdin and
/// stdout must be the terminal before anything is read. With it, the paths are read from stdin
/// first, so what's wrong with them is said even without a terminal; then stdout must be the
/// terminal, which takes stdin's place for keys.
fn command_line_tracks(cli: &Cli) -> anyhow::Result<Vec<Track>> {
    if !play_paths::reads_stdin(&cli.paths) {
        if !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
            bail!("{NO_TERMINAL}");
        }
        return tracks_to_play(&cli.paths);
    }
    if io::stdin().is_terminal() {
        bail!("`-` reads paths from stdin, but nothing is piped in");
    }
    let paths = play_paths::with_stdin(&cli.paths, io::stdin().lock())
        .context("can't read the paths on stdin")?;
    if paths.is_empty() {
        bail!("nothing to play: no paths on stdin");
    }
    let tracks = tracks_to_play(&paths)?;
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

/// Where playlists live and how they're written, from `[playlists]` and the resolved directory.
fn playlist_settings(config: &Config, dir: &std::path::Path) -> PlaylistSettings {
    PlaylistSettings {
        dir: dir.to_owned(),
        paths: match config.playlists.paths {
            config::PlaylistPaths::Relative => PathStyle::Relative,
            config::PlaylistPaths::Absolute => PathStyle::Absolute,
        },
        upgrade: config.playlists.upgrade,
        all_copies: config.library.duplicates == config::Duplicates::All,
    }
}

/// The tracks under `paths`, with their tags. Unreadable files are logged and left out.
fn tracks_to_play(paths: &[PathBuf]) -> anyhow::Result<Vec<Track>> {
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let found = play_paths::collect(paths);
    for problem in &found.problems {
        eprintln!("sap: {problem}");
    }
    let reader = TagReader::new();
    let tracks: Vec<Track> = found
        .files
        .iter()
        .filter_map(|file| match reader.read(file) {
            Ok(track) => Some(track),
            Err(error) => {
                eprintln!("sap: {}: {error}", file.display());
                None
            }
        })
        .collect();
    if tracks.is_empty() {
        bail!("nothing to play");
    }
    Ok(tracks)
}

fn start_engine(config: &Config, bus: &EventBus) -> anyhow::Result<AudioEngine> {
    let backend = match config.playback.backend {
        config::Backend::Auto => Backend::Auto,
        config::Backend::Pipewire => Backend::PipeWire,
        config::Backend::Pulseaudio => Backend::PulseAudio,
        config::Backend::Alsa => Backend::Alsa,
        config::Backend::Jack => Backend::Jack,
        other => {
            tracing::warn!("playback.backend {other:?} isn't available here; using auto");
            Backend::Auto
        }
    };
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
        match config.ui.artwork {
            config::Artwork::Auto => ArtworkSetting::Auto,
            config::Artwork::Kitty => ArtworkSetting::Kitty,
            config::Artwork::Sixel => ArtworkSetting::Sixel,
            config::Artwork::Iterm2 => ArtworkSetting::Iterm2,
            config::Artwork::Blocks => ArtworkSetting::Blocks,
            config::Artwork::Ascii => ArtworkSetting::Ascii,
            config::Artwork::Off => ArtworkSetting::Off,
        }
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
    config: &'a Config,
    session: bool,
}

impl Remember<'_> {
    fn save(&self, app: &App) {
        app.save(self.store, self.config, self.session);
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
    } else if cli.inline || !cli.paths.is_empty() {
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

fn event_loop(
    app: &mut App,
    session: &mut TerminalSession<Crossterm>,
    cache: &mut ArtworkCache,
    bus: &EventBus,
    input: &InputReader,
) -> anyhow::Result<()> {
    // A font size change is a resize with a new cell size.
    let mut cells = CellWatch::new(window_cell());
    loop {
        if cache.poll() {
            app.mark_dirty();
        }
        if app.take_dirty() {
            // Placing the inline viewport again asks for the cursor position.
            let _paused = session.draw_queries().then(|| input.pause());
            let painter = ArtPainter::new(cache);
            session.draw(|frame| app.render(frame, Some(&painter)))?;
            let used = painter.into_used();
            cache.update(used);
            if session.take_screen_change() {
                ScreenHook::enter(cache);
                follow_session(app, session);
            }
        }
        let event = bus.recv(wait(app)).unwrap_or(AppEvent::Tick);
        let mut resized = matches!(event, AppEvent::Resize(_));
        let mut effects = app.update(event);
        while let Some(event) = bus.try_recv() {
            resized |= matches!(event, AppEvent::Resize(_));
            effects.extend(app.update(event));
        }
        if resized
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
        for effect in effects {
            match effect {
                Effect::Display(mode) => {
                    // Inline asks for the cursor position.
                    let _paused = mode.is_inline().then(|| input.pause());
                    session.switch(mode, cache)?;
                    follow_session(app, session);
                }
                Effect::Redraw => session.force_redraw(),
                Effect::RefreshArt => cache.refresh_library(),
                Effect::Suspend => {
                    let _paused = input.pause();
                    session.suspend(cache)?;
                    stop_this_process();
                    session.resume(cache)?;
                    follow_session(app, session);
                    app.mark_dirty();
                }
                Effect::Quit => return Ok(()),
            }
        }
    }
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

    use super::*;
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
    fn paths_start_inline_unless_told_otherwise() {
        let answered = caps(ProbeOutcome::Answered);
        let config = Config::default();
        let with_paths = Cli {
            paths: vec!["album".into()],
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
        harness.app_mut().play(tracks);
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

    #[test]
    fn nothing_playable_is_an_error_before_the_terminal_is_touched() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes.txt"), "not audio").unwrap();
        let error = tracks_to_play(&[dir.path().to_path_buf()]).unwrap_err();
        assert_eq!(error.to_string(), "nothing to play");
        assert!(
            tracks_to_play(&[]).unwrap().is_empty(),
            "no paths: nothing to queue"
        );
    }
}
