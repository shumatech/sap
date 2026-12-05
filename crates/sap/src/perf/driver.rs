// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Runs a UI workload's script as the run loop would: each event, then a frame when the app is
//! dirty, through ratatui's crossterm backend into a byte counter, with artwork from a
//! synchronous cache. Each frame's phases are timed.

use std::cell::Cell;
use std::io::{self, Write};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ratatui::backend::CrosstermBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::{Rect, Size};
use ratatui::{Terminal, TerminalOptions, Viewport};
use sap_library::fixture::{LibraryFixture, SyntheticArt};
use sap_ui::graphics::{
    ArtPainter, Artwork, ArtworkCache, CellSize, GraphicsCaps, ImageProtocol, ProbeOutcome,
};
use sap_ui::terminal::DisplayMode;

use super::report::{Counts, Frame, Phase, Report};
use super::{Art, Options};
use crate::app::{AppEvent, Effect};
use crate::config::Config;
use crate::harness::AppHarness;

/// How many frames in a row an event may cause (artwork arriving, then drawn) before the
/// driver stops: a guard against a bug looping forever.
const MAX_FRAMES_AN_EVENT: usize = 8;

/// A terminal that only counts what it's sent, into a total the driver keeps a handle on.
#[derive(Debug, Default)]
pub(crate) struct Counter {
    bytes: Rc<Cell<u64>>,
}

impl Write for Counter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.bytes.set(self.bytes.get() + buf.len() as u64);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The cells of `screen` that differ from `last`'s, and the rows they're on; every cell when
/// there's no last screen.
fn changed(last: Option<&Buffer>, screen: &Buffer) -> (u64, u64) {
    let area = screen.area;
    let Some(last) = last.filter(|last| last.area == area) else {
        return (
            u64::from(area.width) * u64::from(area.height),
            u64::from(area.height),
        );
    };
    let mut rows = std::collections::BTreeSet::new();
    let mut cells = 0;
    for (_, y, _) in last.diff(screen) {
        rows.insert(y);
        cells += 1;
    }
    (cells, rows.len() as u64)
}

/// A terminal of `area` sending its bytes to a counter that adds them to `bytes`.
fn terminal(area: Rect, bytes: &Rc<Cell<u64>>) -> Terminal<CrosstermBackend<Counter>> {
    let counter = Counter {
        bytes: Rc::clone(bytes),
    };
    Terminal::with_options(
        CrosstermBackend::new(counter),
        TerminalOptions {
            viewport: Viewport::Fixed(area),
        },
    )
    .unwrap_or_else(|error| panic!("a terminal over a counter: {error}"))
}

/// The app, its terminal and its artwork, and the frames drawn so far.
pub(crate) struct Driver {
    harness: AppHarness,
    terminal: Terminal<CrosstermBackend<Counter>>,
    cache: ArtworkCache,
    /// What the terminal has been sent.
    bytes: Rc<Cell<u64>>,
    /// The last frame's screen, for the cells the next one changes; `None` after the terminal
    /// was made again, when every cell is new.
    last: Option<Buffer>,
    /// The allocations made so far, if the run counts them.
    allocations: Option<fn() -> u64>,
    /// The counters when the last frame ended.
    mark: Counts,
    step: &'static str,
    frames: Vec<Frame>,
}

/// The work counters' totals so far.
fn counted(allocations: Option<fn() -> u64>) -> Counts {
    Counts {
        statements: sap_library::counters::statements(),
        decodes: sap_ui::graphics::decodes(),
        encodes: sap_ui::graphics::encodes(),
        cells: 0,
        rows: 0,
        allocations: allocations.map_or(0, |count| count()),
    }
}

/// What a frame did: the totals now less those at the last frame's end.
fn since(now: Counts, mark: Counts) -> Counts {
    Counts {
        statements: now.statements - mark.statements,
        decodes: now.decodes - mark.decodes,
        encodes: now.encodes - mark.encodes,
        cells: 0,
        rows: 0,
        allocations: now.allocations.saturating_sub(mark.allocations),
    }
}

impl Driver {
    /// The app over `library`, with its first frame drawn (the `startup` step).
    pub(crate) fn new(library: LibraryFixture, options: &Options, art: &Arc<SyntheticArt>) -> Self {
        let mark = counted(options.allocations);
        let start = Instant::now();
        let mut harness = AppHarness::with_library(library, &Config::default());
        harness.app_mut().state_mut().terminal = options.size;
        let mut cache = ArtworkCache::synchronous(Arc::clone(art) as _);
        let caps = GraphicsCaps {
            image: (options.art == Art::Kitty).then_some(ImageProtocol::Kitty),
            cell: Some(CellSize {
                width: 10,
                height: 20,
            }),
            tmux: false,
            true_color: true,
            keyboard: true,
            outcome: ProbeOutcome::Answered,
            elapsed: Duration::ZERO,
        };
        let artwork = match options.art {
            Art::Off => None,
            Art::Blocks => Some(Artwork::Blocks),
            Art::Kitty => Some(Artwork::Image(ImageProtocol::Kitty)),
        };
        cache.configure(artwork, &caps);
        harness.app_mut().set_artwork_shown(cache.artwork());
        let made = start.elapsed();
        let area = Rect::new(0, 0, options.size.width, options.size.height);
        let bytes = Rc::new(Cell::new(0));
        let terminal = terminal(area, &bytes);
        let mut driver = Self {
            harness,
            terminal,
            cache,
            bytes,
            last: None,
            allocations: options.allocations,
            mark,
            step: "startup",
            frames: Vec::new(),
        };
        driver.harness.app_mut().mark_dirty();
        driver.settle(made);
        driver
    }

    /// Names the frames that follow, for the report.
    pub(crate) fn step(&mut self, name: &'static str) -> &mut Self {
        self.step = name;
        self
    }

    /// The harness, to set up what a script needs (the queue, the player).
    pub(crate) fn harness(&mut self) -> &mut AppHarness {
        &mut self.harness
    }

    /// Presses each key in `script` (`down down /`), a frame after each.
    pub(crate) fn keys(&mut self, script: &str) -> &mut Self {
        let chords = sap_ui::keymap::parse_sequence(script)
            .unwrap_or_else(|error| panic!("key script {script:?}: {error}"));
        for chord in chords {
            self.event(AppEvent::Key(chord));
        }
        self
    }

    /// Presses `key` `times` times.
    pub(crate) fn repeat(&mut self, key: &str, times: usize) -> &mut Self {
        for _ in 0..times {
            self.keys(key);
        }
        self
    }

    /// Types `text` a character at a time, `gap` apart, as someone typing would.
    pub(crate) fn type_text(&mut self, text: &str, gap: Duration) -> &mut Self {
        for c in text.chars() {
            let key = match c {
                ' ' => "space".to_owned(),
                c => c.to_string(),
            };
            self.keys(&key);
            self.wait(gap);
        }
        self
    }

    /// Draws the whole screen again, as after `Ctrl-L`.
    pub(crate) fn redraw(&mut self) -> &mut Self {
        self.harness.app_mut().mark_dirty();
        self.settle(Duration::ZERO);
        self
    }

    /// Lets `by` pass on the clock, then delivers the tick the run loop would wake for.
    pub(crate) fn wait(&mut self, by: Duration) -> &mut Self {
        let start = Instant::now();
        self.harness.advance(by);
        let update = start.elapsed();
        self.follow();
        self.settle(update);
        self
    }

    /// Delivers `event`, then draws.
    pub(crate) fn event(&mut self, event: AppEvent) -> &mut Self {
        let start = Instant::now();
        self.harness.event(event);
        let update = start.elapsed();
        self.follow();
        self.settle(update);
        self
    }

    /// The terminal resized to `width` × `height`.
    pub(crate) fn resize(&mut self, width: u16, height: u16) -> &mut Self {
        self.event(AppEvent::Resize(Size::new(width, height)))
    }

    /// Keeps the terminal's viewport where the app wants it, as the terminal session does: the
    /// whole terminal, or the inline player's rows.
    fn follow(&mut self) {
        for effect in self.harness.take_effects() {
            if effect == Effect::Display(DisplayMode::FullScreen) {
                self.harness.app_mut().state_mut().ui.inline = false;
            }
        }
        let size = self.harness.app().state().terminal;
        let height = match self.harness.app().display_mode() {
            DisplayMode::FullScreen => size.height,
            DisplayMode::Inline { height } => height.min(size.height),
        };
        let area = Rect::new(0, 0, size.width, height);
        if self.terminal.get_frame().area() != area {
            // As the session does on a switch, and as ratatui's own resize ends up: a terminal
            // with nothing drawn yet, so the next frame is drawn whole. (Its resize asks the
            // terminal for the cursor, which a counter can't answer.)
            self.terminal = terminal(area, &self.bytes);
            self.last = None;
            self.harness.app_mut().mark_dirty();
        }
    }

    /// Draws while the app is dirty: once for the event, and again for artwork it made ready.
    fn settle(&mut self, update: Duration) {
        let mut update = update;
        for _ in 0..MAX_FRAMES_AN_EVENT {
            if self.cache.poll() {
                self.harness.app_mut().mark_dirty();
            }
            if !self.harness.app_mut().take_dirty() {
                return;
            }
            self.draw(update);
            update = Duration::ZERO;
        }
    }

    fn draw(&mut self, update: Duration) {
        let Self {
            harness,
            terminal,
            cache,
            bytes,
            last,
            ..
        } = self;
        let before = bytes.get();
        let mut render = Duration::ZERO;
        let start = Instant::now();
        let painter = ArtPainter::new(cache);
        let screen = terminal
            .draw(|frame| {
                let start = Instant::now();
                harness.app_mut().render(frame, Some(&painter));
                render = start.elapsed();
            })
            .unwrap_or_else(|error| panic!("drawing to a counter: {error}"))
            .buffer
            .clone();
        let drawn = start.elapsed();
        let (cells, rows) = changed(last.as_ref(), &screen);
        *last = Some(screen);
        let used = painter.into_used();
        let start = Instant::now();
        cache.update(used);
        let art = start.elapsed();
        let mut times = [Duration::ZERO; 4];
        times[Phase::Update as usize] = update;
        times[Phase::Render as usize] = render;
        times[Phase::Flush as usize] = drawn.saturating_sub(render);
        times[Phase::Art as usize] = art;
        let now = counted(self.allocations);
        let counts = Counts {
            cells,
            rows,
            ..since(now, self.mark)
        };
        self.mark = now;
        self.frames.push(Frame {
            step: self.step,
            times,
            bytes: bytes.get() - before,
            counts,
        });
    }

    /// Adds this run's frames to `report`, and gives the library back for the next run.
    pub(crate) fn finish(self, report: &mut Report) -> LibraryFixture {
        report.add_run(self.frames);
        self.harness.into_library()
    }
}
