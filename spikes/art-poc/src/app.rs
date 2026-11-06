// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The interactive spike: the event loop, switching between full screen and inline, history
//! lines above the inline player, and a scripted scroll for measuring frame times.

use std::cell::Cell;
use std::collections::VecDeque;
use std::io::{self, Stdout, Write as _};
use std::time::{Duration, Instant};

use anyhow::Result;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::crossterm::terminal::{
    self as term, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode,
    enable_raw_mode,
};
use ratatui::crossterm::{cursor, execute};
use ratatui::layout::{Position, Rect, Size};
use ratatui::text::Line;
use ratatui::widgets::Widget as _;
use ratatui::{CompletedFrame, Frame, Terminal, TerminalOptions, Viewport};
use ratatui_image::picker::Picker;

use crate::cache::ArtCache;
use crate::caps::{self, ArtMode, Probe, ProbeKind};
use crate::library::Album;
use crate::ui::{self, ArtSource, NowPlaying, PlayerLayout};

type Term = Terminal<CrosstermBackend<Stdout>>;

/// Fake track length for the progress bar.
const TRACK_SECONDS: u64 = 245;

/// Full screen or inline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Display {
    FullScreen,
    Inline,
}

/// Everything drawn, apart from the cache.
pub(crate) struct State {
    pub(crate) albums: Vec<Album>,
    pub(crate) probe: Probe,
    pub(crate) probe_kind: ProbeKind,
    /// The user's choice, possibly `Auto`.
    pub(crate) mode: ArtMode,
    pub(crate) display: Display,
    pub(crate) layout: PlayerLayout,
    pub(crate) selected: usize,
    /// The first visible list entry. Adjusted while drawing, once the list height is known.
    pub(crate) offset: Cell<usize>,
    pub(crate) playing: usize,
    pub(crate) elapsed: u64,
    pub(crate) frame_time: Duration,
    pub(crate) clean_on_switch: bool,
    pub(crate) auto_history: bool,
    pub(crate) history: usize,
    pub(crate) message: String,
    /// Lines printed after exit, such as stress results.
    pub(crate) results: Vec<String>,
}

impl State {
    pub(crate) fn new(albums: Vec<Album>, probe: Probe, mode: ArtMode, display: Display) -> Self {
        Self {
            albums,
            probe,
            probe_kind: ProbeKind::Owned,
            mode,
            display,
            layout: PlayerLayout::Compact,
            selected: 0,
            offset: Cell::new(0),
            playing: 0,
            elapsed: 0,
            frame_time: Duration::ZERO,
            clean_on_switch: true,
            auto_history: false,
            history: 0,
            message: String::new(),
            results: Vec::new(),
        }
    }

    /// The protocol in use, with `Auto` replaced by the detected one.
    pub(crate) fn resolved(&self) -> ArtMode {
        self.mode.resolve(self.probe.picker.protocol_type())
    }

    /// The probe's picker, switched to the protocol in use.
    pub(crate) fn picker(&self) -> Picker {
        let mut picker = self.probe.picker.clone();
        if let Some(protocol) = self.resolved().protocol() {
            picker.set_protocol_type(protocol);
        }
        picker
    }

    fn mode_label(&self) -> String {
        let resolved = self.resolved().label();
        if self.mode == ArtMode::Auto {
            format!("art {resolved} (auto)")
        } else {
            format!("art {resolved} (forced)")
        }
    }

    fn status(&self, cache: &ArtCache) -> String {
        let stats = &cache.stats;
        format!(
            "{} · {} · frame {:.1} ms · cache {} ready, {} pending, {} failed · last decode {:.1} \
             resize {:.1} encode {:.1} ms · clean on switch {} · {}",
            self.mode_label(),
            self.probe.summary(),
            ms(self.frame_time),
            cache.len(),
            cache.pending(),
            stats.failed,
            ms(stats.last_decode),
            ms(stats.last_resize),
            ms(stats.last_encode),
            if self.clean_on_switch { "on" } else { "off" },
            self.message,
        )
    }

    fn help(&self) -> &'static str {
        match self.display {
            Display::FullScreen => {
                "q quit · f inline · e expand · ↑↓ PgUp PgDn scroll · ⏎ play · n/p next/prev · \
                 0-7 auto/kitty/sixel/iterm2/halfblocks/ascii/blocks/sextants · S stress scroll · c clear cache · \
                 x kitty clean · g clean on switch · r re-probe"
            }
            Display::Inline => {
                "q quit · f full screen · e expand · n/p next/prev · h/H history · a auto history · \
                 0-7 art · x kitty clean · g clean on switch · r re-probe"
            }
        }
    }

    fn say(&mut self, message: &str) {
        message.clone_into(&mut self.message);
    }

    fn select(&mut self, index: usize) {
        self.selected = index.min(self.albums.len().saturating_sub(1));
    }

    fn step(&mut self, delta: isize) {
        self.select(self.selected.saturating_add_signed(delta));
    }

    fn history_line(&mut self) -> String {
        self.history += 1;
        let album = &self.albums[self.playing];
        format!(
            "♪ {:>3}  Track {} of {} — {} · {}",
            self.history,
            self.playing + 1,
            album.title,
            album.artist,
            album.title
        )
    }
}

/// The offset that keeps `selected` visible with `visible` entries showing.
pub(crate) fn scroll_offset(offset: usize, selected: usize, visible: usize) -> usize {
    if visible == 0 || selected < offset {
        selected
    } else if selected >= offset + visible {
        selected + 1 - visible
    } else {
        offset
    }
}

/// Draws one frame.
pub(crate) fn draw(frame: &mut Frame<'_>, state: &State, art: &ArtSource<'_>) {
    let area = frame.area();
    let album = &state.albums[state.playing];
    let playing = NowPlaying {
        album,
        index: state.playing,
        count: state.albums.len(),
        elapsed: state.elapsed,
        duration: TRACK_SECONDS,
    };
    match state.display {
        Display::FullScreen => {
            let [status, list, player, help] = ui::split_full_screen(area, state.layout);
            ui::bar(frame, status, &state.status(art.cache));
            let offset = scroll_offset(
                state.offset.get(),
                state.selected,
                ui::visible_entries(list.height),
            );
            state.offset.set(offset);
            ui::album_list(frame, list, art, &state.albums, state.selected, offset);
            ui::player(frame, player, art, state.layout, &playing);
            ui::bar(frame, help, state.help());
        }
        Display::Inline => {
            let [player, help] = ui::split_inline(area, state.layout);
            ui::player(frame, player, art, state.layout, &playing);
            let text = format!(
                "{} │ {} · frame {:.1} ms · {}",
                state.help(),
                state.mode_label(),
                ms(state.frame_time),
                state.message
            );
            ui::bar(frame, help, &text);
        }
    }
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

/// What a key asks the loop to do.
#[derive(Debug, Clone, Copy)]
enum Command {
    None,
    Redraw,
    Quit,
    SwitchDisplay,
    Relayout,
    History(u16),
    CleanKitty,
    ClearCache,
    Reprobe,
    Stress,
}

fn handle_key(state: &mut State, key: KeyEvent) -> Command {
    let page = 5;
    match key.code {
        KeyCode::Char('q') | KeyCode::Esc => Command::Quit,
        KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => Command::Quit,
        KeyCode::Char('f') => Command::SwitchDisplay,
        KeyCode::Char('e') => {
            state.layout = state.layout.toggle();
            Command::Relayout
        }
        KeyCode::Down | KeyCode::Char('j') => {
            state.step(1);
            Command::Redraw
        }
        KeyCode::Up | KeyCode::Char('k') => {
            state.step(-1);
            Command::Redraw
        }
        KeyCode::PageDown => {
            state.step(page);
            Command::Redraw
        }
        KeyCode::PageUp => {
            state.step(-page);
            Command::Redraw
        }
        KeyCode::Home => {
            state.select(0);
            Command::Redraw
        }
        KeyCode::End => {
            state.select(usize::MAX);
            Command::Redraw
        }
        KeyCode::Enter => {
            state.playing = state.selected;
            Command::Redraw
        }
        KeyCode::Char('n') => {
            state.playing = (state.playing + 1) % state.albums.len();
            Command::Redraw
        }
        KeyCode::Char('p') => {
            state.playing = state
                .playing
                .checked_sub(1)
                .unwrap_or(state.albums.len() - 1);
            Command::Redraw
        }
        KeyCode::Char('h') => Command::History(1),
        KeyCode::Char('H') => Command::History(20),
        KeyCode::Char('a') => {
            state.auto_history = !state.auto_history;
            state.message = format!(
                "auto history {}",
                if state.auto_history { "on" } else { "off" }
            );
            Command::Redraw
        }
        KeyCode::Char(digit @ '0'..='7') => {
            let index = usize::from(digit as u8 - b'0');
            state.mode = ArtMode::ALL[index];
            state.message = format!("switched to {}", state.mode.label());
            Command::Redraw
        }
        KeyCode::Char('c') => Command::ClearCache,
        KeyCode::Char('x') => Command::CleanKitty,
        KeyCode::Char('g') => {
            state.clean_on_switch = !state.clean_on_switch;
            Command::Redraw
        }
        KeyCode::Char('r') => Command::Reprobe,
        KeyCode::Char('S') => Command::Stress,
        _ => Command::None,
    }
}

/// A scripted scroll to the end of the list and back, one entry per frame.
struct Stress {
    step: usize,
    frames: Vec<Duration>,
    encoded_before: u64,
    started: Instant,
}

impl Stress {
    fn new(cache: &ArtCache) -> Self {
        Self {
            step: 0,
            frames: Vec::new(),
            encoded_before: cache.stats.encoded,
            started: Instant::now(),
        }
    }

    /// Moves the selection. Returns false once the scroll is over.
    fn advance(&mut self, state: &mut State) -> bool {
        let last = state.albums.len().saturating_sub(1);
        if self.step > 2 * last {
            return false;
        }
        let position = if self.step <= last {
            self.step
        } else {
            2 * last - self.step
        };
        state.select(position);
        self.step += 1;
        true
    }

    fn report(&self, state: &State, cache: &ArtCache) -> String {
        let mut frames = self.frames.clone();
        frames.sort();
        let count = frames.len().max(1);
        let total: Duration = frames.iter().sum();
        let p95 = frames
            .get((count * 95 / 100).min(count - 1))
            .copied()
            .unwrap_or_default();
        format!(
            "stress scroll ({}, {} albums): {} frames, mean {:.2} ms, p95 {:.2} ms, max {:.2} ms, \
             {} encodes, {:.0} ms total",
            state.resolved().label(),
            state.albums.len(),
            frames.len(),
            ms(total) / count as f64,
            ms(p95),
            ms(frames.last().copied().unwrap_or_default()),
            cache.stats.encoded - self.encoded_before,
            ms(self.started.elapsed()),
        )
    }
}

fn open(display: Display, layout: PlayerLayout) -> Result<Term> {
    let backend = CrosstermBackend::new(io::stdout());
    let terminal = match display {
        Display::FullScreen => {
            execute!(io::stdout(), EnterAlternateScreen)?;
            Terminal::new(backend)?
        }
        Display::Inline => Terminal::with_options(
            backend,
            TerminalOptions {
                viewport: Viewport::Inline(layout.rows() + 1),
            },
        )?,
    };
    Ok(terminal)
}

/// Leaves the terminal as it was: the alternate screen is left, and the inline area is cleared
/// with the cursor back where it started.
fn close(terminal: &mut Term, display: Display, viewport: Rect) -> Result<()> {
    match display {
        Display::FullScreen => execute!(io::stdout(), LeaveAlternateScreen)?,
        Display::Inline => {
            terminal.clear()?;
            terminal.set_cursor_position(Position::new(0, viewport.y))?;
        }
    }
    terminal.show_cursor()?;
    Ok(())
}

/// Deletes every kitty image and placement (`d=A` also frees the image data).
fn clean_kitty(tmux: bool) -> io::Result<()> {
    let sequence = if tmux {
        "\x1bPtmux;\x1b\x1b_Ga=d,d=A,q=2\x1b\x1b\\\x1b\\"
    } else {
        "\x1b_Ga=d,d=A,q=2\x1b\\"
    };
    let mut stdout = io::stdout();
    stdout.write_all(sequence.as_bytes())?;
    stdout.flush()
}

fn install_panic_hook() {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen, cursor::Show);
        hook(info);
    }));
}

/// Runs the interactive spike until the user quits, then prints what it measured.
pub(crate) fn run(
    albums: Vec<Album>,
    probe: Probe,
    kind: ProbeKind,
    mode: ArtMode,
    inline: bool,
) -> Result<()> {
    let display = if inline {
        Display::Inline
    } else {
        Display::FullScreen
    };
    let mut state = State::new(albums, probe, mode, display);
    state.probe_kind = kind;
    let mut cache = ArtCache::threaded();
    install_panic_hook();
    enable_raw_mode()?;
    let mut session = Session::new(open(state.display, state.layout)?)?;
    let result = event_loop(&mut session, &mut state, &mut cache);
    let closed = close(&mut session.terminal, state.display, session.viewport);
    disable_raw_mode()?;
    result?;
    closed?;
    println!("{}", state.probe.summary());
    for line in &state.results {
        println!("{line}");
    }
    Ok(())
}

struct Session {
    terminal: Term,
    /// Where the last frame was drawn.
    viewport: Rect,
    /// The terminal size the viewport was placed for.
    size: Size,
}

impl Session {
    fn new(terminal: Term) -> Result<Self> {
        Ok(Self {
            size: terminal.size()?,
            terminal,
            viewport: Rect::default(),
        })
    }

    fn reopen(&mut self, state: &State, from: Display, cache: &mut ArtCache) -> Result<()> {
        close(&mut self.terminal, from, self.viewport)?;
        if state.resolved() == ArtMode::Kitty {
            if state.clean_on_switch {
                clean_kitty(state.probe.picker.tmux_detected())?;
                cache.clear();
            } else if from != state.display {
                // kitty keeps separate images for the main and alternate screens, and a cached
                // protocol only transmits once, so a new screen needs new protocols.
                cache.clear();
            }
        }
        *self = Self::new(open(state.display, state.layout)?)?;
        Ok(())
    }

    /// Moves the inline viewport to follow a resize. ratatui's own handling puts the viewport at
    /// the top of the screen and clears everything when the width shrinks, because the terminal
    /// may have reflowed the lines. Instead, [`Session::park_cursor`] leaves the cursor on the
    /// viewport's top line, terminals that reflow carry it along with that line, and the new
    /// viewport opens there.
    fn follow_resize(&mut self, layout: PlayerLayout) -> Result<()> {
        let (width, height) = term::size()?;
        if Size::new(width, height) == self.size {
            return Ok(());
        }
        execute!(io::stdout(), Clear(ClearType::FromCursorDown))?;
        *self = Self::new(open(Display::Inline, layout)?)?;
        Ok(())
    }

    /// Leaves the (hidden) cursor at the top left of the inline viewport.
    fn park_cursor(&mut self) -> Result<()> {
        self.terminal
            .set_cursor_position(self.viewport.as_position())?;
        Ok(())
    }
}

fn event_loop(session: &mut Session, state: &mut State, cache: &mut ArtCache) -> Result<()> {
    let started = Instant::now();
    let mut last_second = u64::MAX;
    let mut dirty = true;
    let mut recent: VecDeque<Duration> = VecDeque::new();
    let mut stress: Option<Stress> = None;
    loop {
        dirty |= cache.poll();
        let second = started.elapsed().as_secs();
        if second != last_second {
            last_second = second;
            state.elapsed = second % TRACK_SECONDS;
            dirty = true;
            if state.auto_history && state.display == Display::Inline {
                insert_history(session, state, 1)?;
            }
        }
        if let Some(run) = &mut stress {
            if run.advance(state) {
                dirty = true;
            } else if cache.pending() == 0 {
                let report = run.report(state, cache);
                state.message.clone_from(&report);
                state.results.push(report);
                stress = None;
                dirty = true;
            }
        }
        if dirty {
            let took = render(session, state, cache)?;
            recent.push_back(took);
            if recent.len() > 30 {
                recent.pop_front();
            }
            state.frame_time = recent.iter().sum::<Duration>() / recent.len() as u32;
            if let Some(run) = &mut stress {
                run.frames.push(took);
            }
            dirty = false;
        }
        let timeout = if stress.is_some() {
            Duration::ZERO
        } else {
            Duration::from_millis(20)
        };
        if !event::poll(timeout)? {
            continue;
        }
        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                let previous = state.display;
                let command = handle_key(state, key);
                match apply(command, previous, session, state, cache, &mut stress)? {
                    Flow::Quit => return Ok(()),
                    Flow::Redraw => dirty = true,
                    Flow::Continue => {}
                }
            }
            Event::Resize(..) => dirty = true,
            _ => {}
        }
    }
}

/// What the loop does after a command.
enum Flow {
    Continue,
    Redraw,
    Quit,
}

/// Carries out a key's command.
fn apply(
    command: Command,
    previous: Display,
    session: &mut Session,
    state: &mut State,
    cache: &mut ArtCache,
    stress: &mut Option<Stress>,
) -> Result<Flow> {
    match command {
        Command::None => return Ok(Flow::Continue),
        Command::Redraw => {}
        Command::Quit => return Ok(Flow::Quit),
        Command::SwitchDisplay => {
            state.display = match state.display {
                Display::FullScreen => Display::Inline,
                Display::Inline => Display::FullScreen,
            };
            session.reopen(state, previous, cache)?;
        }
        Command::Relayout => {
            if state.display == Display::Inline {
                session.reopen(state, previous, cache)?;
            }
        }
        Command::History(lines) => {
            if state.display == Display::Inline {
                insert_history(session, state, lines)?;
            } else {
                state.say("history lines only print inline");
            }
        }
        Command::CleanKitty => {
            clean_kitty(state.probe.picker.tmux_detected())?;
            cache.clear();
            session.terminal.clear()?;
            state.say("deleted kitty images");
        }
        Command::ClearCache => {
            cache.clear();
            state.say("cache cleared");
        }
        Command::Reprobe => {
            state.probe = caps::probe(state.probe_kind);
            cache.clear();
            session.terminal.clear()?;
            state.say("re-probed");
        }
        Command::Stress => {
            if state.display == Display::FullScreen {
                *stress = Some(Stress::new(cache));
                state.select(0);
                state.say("stress scroll running");
            }
        }
    }
    Ok(Flow::Redraw)
}

/// Draws a frame, then requests the artwork it was missing. Returns how long the draw took.
fn render(session: &mut Session, state: &State, cache: &mut ArtCache) -> Result<Duration> {
    if state.display == Display::Inline {
        session.follow_resize(state.layout)?;
    }
    let art = ArtSource::new(cache, state.resolved(), state.probe.font());
    let start = Instant::now();
    let completed = session.terminal.draw(|frame| draw(frame, state, &art))?;
    session.viewport = drawn_area(&completed);
    let took = start.elapsed();
    if state.display == Display::Inline {
        session.park_cursor()?;
    }
    let wanted = art.wanted.into_inner();
    let picker = state.picker();
    for key in wanted {
        cache.request(key, state.albums[key.album].cover.clone(), &picker);
    }
    Ok(took)
}

/// Where a frame was drawn. For an inline viewport that's the viewport, not the whole terminal
/// (which is what `CompletedFrame::area` holds).
fn drawn_area(completed: &CompletedFrame<'_>) -> Rect {
    completed.buffer.area
}

fn insert_history(session: &mut Session, state: &mut State, lines: u16) -> Result<()> {
    for _ in 0..lines {
        let text = state.history_line();
        session
            .terminal
            .insert_before(1, |buffer| Line::from(text).render(buffer.area, buffer))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::library;

    #[test]
    fn scrolling_keeps_the_selection_visible() {
        assert_eq!(scroll_offset(0, 3, 5), 0);
        assert_eq!(scroll_offset(0, 5, 5), 1);
        assert_eq!(scroll_offset(4, 2, 5), 2);
        assert_eq!(scroll_offset(2, 9, 0), 9);
    }

    fn state(display: Display, mode: ArtMode) -> State {
        let mut albums = library::fixture_covers();
        // Enough entries to scroll.
        albums.extend(library::fixture_covers());
        State::new(albums, Probe::fixed(), mode, display)
    }

    /// Draws twice, so the first frame's misses are encoded and the second shows them.
    fn render_twice(state: &State, width: u16, height: u16) -> TestBackend {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        let mut cache = ArtCache::synchronous();
        for _ in 0..2 {
            let art = ArtSource::new(&cache, state.resolved(), state.probe.font());
            terminal.draw(|frame| draw(frame, state, &art)).unwrap();
            let picker = state.picker();
            for key in art.wanted.into_inner() {
                cache.request(key, state.albums[key.album].cover.clone(), &picker);
            }
            cache.poll();
        }
        terminal.backend().clone()
    }

    fn text(backend: &TestBackend) -> String {
        let buffer = backend.buffer();
        let mut text = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                text.push_str(buffer[(x, y)].symbol());
            }
            text.push('\n');
        }
        text
    }

    /// Whether the art box of the player (at column 1, row `top`) has anything but placeholder
    /// and blank cells in it.
    fn art_drawn(backend: &TestBackend, top: u16, rows: u16) -> bool {
        let buffer = backend.buffer();
        let cols = caps::art_cols(rows, Probe::fixed().font());
        (top..top + rows).any(|y| (1..=cols).any(|x| !matches!(buffer[(x, y)].symbol(), " " | "░")))
    }

    #[test]
    fn the_inline_viewport_is_where_the_cursor_was() {
        let mut backend = TestBackend::new(40, 20);
        ratatui::backend::Backend::set_cursor_position(&mut backend, Position::new(0, 12)).unwrap();
        let mut terminal = Terminal::with_options(
            backend,
            TerminalOptions {
                viewport: Viewport::Inline(5),
            },
        )
        .unwrap();
        let completed = terminal.draw(|_| {}).unwrap();
        assert_eq!(drawn_area(&completed), Rect::new(0, 12, 40, 5));
        // The trap: the frame's own area is the whole terminal.
        assert_eq!(completed.area, Rect::new(0, 0, 40, 20));
    }

    #[test]
    fn every_layout_renders_with_halfblocks() {
        for display in [Display::FullScreen, Display::Inline] {
            for layout in [PlayerLayout::Compact, PlayerLayout::Expanded] {
                let mut state = state(display, ArtMode::Halfblocks);
                state.layout = layout;
                state.selected = 12;
                let height = match display {
                    Display::FullScreen => 40,
                    Display::Inline => layout.rows() + 1,
                };
                let backend = render_twice(&state, 100, height);
                let screen = text(&backend);
                assert!(screen.contains("Track 1 of JPEG cover"), "{screen}");
                assert!(screen.contains("q quit"), "{screen}");
                let player_top = match display {
                    Display::FullScreen => height - 1 - layout.rows(),
                    Display::Inline => 0,
                };
                assert!(
                    art_drawn(&backend, player_top, layout.rows()),
                    "{display:?} {layout:?}:\n{screen}"
                );
                if display == Display::FullScreen {
                    // Scrolled so the 13th entry is visible.
                    assert!(state.offset.get() > 0);
                }
            }
        }
    }

    #[test]
    fn ascii_mode_draws_the_placeholder() {
        let state = state(Display::Inline, ArtMode::Ascii);
        let screen = text(&render_twice(&state, 100, 5));
        assert!(screen.contains("╭──────╮"), "{screen}");
        assert!(screen.contains("♪♫"), "{screen}");
    }

    #[test]
    fn broken_covers_fall_back_to_the_placeholder() {
        let mut state = state(Display::Inline, ArtMode::Halfblocks);
        state.playing = state
            .albums
            .iter()
            .position(|album| album.title == "Not an image")
            .unwrap();
        let screen = text(&render_twice(&state, 100, 5));
        assert!(screen.contains("♪♫"), "{screen}");
    }

    #[test]
    fn tiny_terminals_do_not_panic() {
        for display in [Display::FullScreen, Display::Inline] {
            for (width, height) in [(1, 1), (10, 3), (30, 6), (200, 2)] {
                let state = state(display, ArtMode::Halfblocks);
                render_twice(&state, width, height);
            }
        }
    }

    #[test]
    fn the_stress_scroll_goes_to_the_end_and_back() {
        let mut state = state(Display::FullScreen, ArtMode::Halfblocks);
        let cache = ArtCache::synchronous();
        let mut stress = Stress::new(&cache);
        let mut positions = Vec::new();
        while stress.advance(&mut state) {
            positions.push(state.selected);
        }
        let last = state.albums.len() - 1;
        assert_eq!(positions.len(), 2 * last + 1);
        assert_eq!(positions[last], last);
        assert_eq!(positions.last(), Some(&0));
    }

    #[test]
    fn keys_switch_protocols_and_layouts() {
        let mut state = state(Display::FullScreen, ArtMode::Auto);
        let press = |code| KeyEvent::new(code, KeyModifiers::NONE);
        handle_key(&mut state, press(KeyCode::Char('2')));
        assert_eq!(state.mode, ArtMode::Sixel);
        assert_eq!(
            state.picker().protocol_type(),
            ratatui_image::picker::ProtocolType::Sixel
        );
        handle_key(&mut state, press(KeyCode::Char('e')));
        assert_eq!(state.layout, PlayerLayout::Expanded);
        handle_key(&mut state, press(KeyCode::End));
        assert_eq!(state.selected, state.albums.len() - 1);
        handle_key(&mut state, press(KeyCode::Char('p')));
        assert_eq!(state.playing, state.albums.len() - 1);
        assert!(matches!(
            handle_key(&mut state, press(KeyCode::Char('q'))),
            Command::Quit
        ));
    }
}
