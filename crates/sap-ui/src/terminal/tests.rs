// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::cell::RefCell;
use std::rc::Rc;

use ratatui::backend::{TestBackend, WindowSize};
use ratatui::buffer::{Buffer, Cell};
use ratatui::widgets::Paragraph;

use super::*;

/// What the fake terminal was told, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Event {
    Set(Mode, bool),
    Out(String),
}

/// A terminal with a main and an alternate screen, like xterm's mode 1049: entering the alternate
/// screen saves the cursor and shows a blank screen, and leaving it restores both.
struct Screen {
    main: TestBackend,
    alt: TestBackend,
    on_alt: bool,
    saved: Position,
    /// The cursor's visibility, which is the terminal's, not each screen's.
    cursor_visible: bool,
    /// Whether cursor position queries get a reply.
    answers: bool,
    /// Turning this mode on fails.
    refuse: Option<Mode>,
    /// The size to take just after the next time the size is asked for.
    resize_after_asked: Option<(u16, u16)>,
    events: Vec<Event>,
}

impl Screen {
    fn active(&mut self) -> &mut TestBackend {
        if self.on_alt {
            &mut self.alt
        } else {
            &mut self.main
        }
    }
}

#[derive(Clone)]
struct Fake(Rc<RefCell<Screen>>);

impl Fake {
    /// A `width` × `height` terminal showing `lines` from the top, with the cursor below them.
    fn new(width: u16, height: u16, lines: &[&str]) -> Self {
        let width_usize = usize::from(width);
        let rows: Vec<String> = (0..height)
            .map(|row| {
                let line = lines.get(usize::from(row)).copied().unwrap_or("");
                format!("{line:width_usize$}")
            })
            .collect();
        let mut main = TestBackend::with_lines(rows.iter().map(String::as_str));
        let below = u16::try_from(lines.len()).unwrap();
        Backend::set_cursor_position(&mut main, Position::new(0, below)).unwrap();
        Self(Rc::new(RefCell::new(Screen {
            main,
            alt: TestBackend::new(width, height),
            on_alt: false,
            saved: Position::ORIGIN,
            cursor_visible: true,
            answers: true,
            refuse: None,
            resize_after_asked: None,
            events: Vec::new(),
        })))
    }

    fn screen(&self) -> std::cell::RefMut<'_, Screen> {
        self.0.borrow_mut()
    }

    /// The main screen's rows, without trailing spaces.
    fn main_rows(&self) -> Vec<String> {
        rows(self.screen().main.buffer())
    }

    /// The alternate screen's rows, without trailing spaces.
    fn alt_rows(&self) -> Vec<String> {
        rows(self.screen().alt.buffer())
    }

    fn cursor(&self) -> Position {
        self.screen().active().cursor_position()
    }

    fn cursor_visible(&self) -> bool {
        self.screen().cursor_visible
    }

    fn on_alt(&self) -> bool {
        self.screen().on_alt
    }

    fn events(&self) -> Vec<Event> {
        self.screen().events.clone()
    }

    /// The modes on now.
    fn modes(&self) -> Vec<Mode> {
        let mut on = Vec::new();
        for event in self.events() {
            match event {
                Event::Set(mode, true) => on.push(mode),
                Event::Set(mode, false) => on.retain(|&other| other != mode),
                Event::Out(_) => {}
            }
        }
        on
    }

    /// Resizes both screens, keeping each row's text (cut off or padded) and the cursor.
    fn resize(&self, width: u16, height: u16) {
        let mut screen = self.screen();
        let Screen { main, alt, .. } = &mut *screen;
        for backend in [main, alt] {
            let cursor = backend.cursor_position();
            let old = rows(backend.buffer());
            let width_usize = usize::from(width);
            let lines: Vec<String> = (0..usize::from(height))
                .map(|row| {
                    let line: String = old
                        .get(row)
                        .map_or("", String::as_str)
                        .chars()
                        .take(width_usize)
                        .collect();
                    format!("{line:width_usize$}")
                })
                .collect();
            *backend = TestBackend::with_lines(lines.iter().map(String::as_str));
            Backend::set_cursor_position(backend, cursor).unwrap();
        }
    }
}

fn rows(buffer: &Buffer) -> Vec<String> {
    let area = buffer.area;
    (area.top()..area.bottom())
        .map(|y| {
            let row: String = (area.left()..area.right())
                .map(|x| buffer[(x, y)].symbol())
                .collect();
            row.trim_end().to_owned()
        })
        .collect()
}

impl Console for Fake {
    type Backend = FakeBackend;

    fn backend(&mut self) -> FakeBackend {
        FakeBackend(self.clone())
    }

    fn set(&mut self, mode: Mode, on: bool) -> io::Result<()> {
        let mut screen = self.screen();
        if on && screen.refuse == Some(mode) {
            return Err(io::Error::other("refused"));
        }
        screen.events.push(Event::Set(mode, on));
        if mode == Mode::AlternateScreen && on != screen.on_alt {
            if on {
                screen.saved = screen.main.cursor_position();
                let size = Backend::size(&screen.main).unwrap();
                screen.alt = TestBackend::new(size.width, size.height);
            } else {
                let saved = screen.saved;
                Backend::set_cursor_position(&mut screen.main, saved).unwrap();
            }
            screen.on_alt = on;
        }
        Ok(())
    }

    fn out(&mut self) -> &mut dyn Write {
        self
    }
}

impl Write for Fake {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let text = String::from_utf8_lossy(bytes).into_owned();
        self.screen().events.push(Event::Out(text));
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Draws on whichever screen the fake is showing.
struct FakeBackend(Fake);

impl FakeBackend {
    fn with<T>(&self, run: impl FnOnce(&mut TestBackend) -> T) -> T {
        run(self.0.screen().active())
    }
}

impl Backend for FakeBackend {
    type Error = io::Error;

    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        self.with(|backend| backend.draw(content))
            .map_err(io::Error::other)
    }

    fn append_lines(&mut self, count: u16) -> io::Result<()> {
        self.with(|backend| backend.append_lines(count))
            .map_err(io::Error::other)
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        self.0.screen().cursor_visible = false;
        Ok(())
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        self.0.screen().cursor_visible = true;
        Ok(())
    }

    fn get_cursor_position(&mut self) -> io::Result<Position> {
        if !self.0.screen().answers {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "no cursor position reply",
            ));
        }
        self.with(TestBackend::get_cursor_position)
            .map_err(io::Error::other)
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        let position = position.into();
        self.with(|backend| backend.set_cursor_position(position))
            .map_err(io::Error::other)
    }

    fn clear(&mut self) -> io::Result<()> {
        self.with(TestBackend::clear).map_err(io::Error::other)
    }

    fn clear_region(&mut self, clear_type: ClearType) -> io::Result<()> {
        self.with(|backend| backend.clear_region(clear_type))
            .map_err(io::Error::other)
    }

    fn size(&self) -> io::Result<Size> {
        let size = self
            .with(|backend| Backend::size(backend))
            .map_err(io::Error::other)?;
        let pending = self.0.screen().resize_after_asked.take();
        if let Some((width, height)) = pending {
            self.0.resize(width, height);
        }
        Ok(size)
    }

    fn window_size(&mut self) -> io::Result<WindowSize> {
        self.with(TestBackend::window_size)
            .map_err(io::Error::other)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Counts the screen changes it's told about, and marks the output on leaving.
#[derive(Debug, Default)]
struct Hook {
    left: usize,
    entered: usize,
}

impl ScreenHook for Hook {
    fn leave(&mut self, out: &mut dyn Write) -> io::Result<()> {
        self.left += 1;
        out.write_all(b"<leave>")
    }

    fn enter(&mut self) {
        self.entered += 1;
    }
}

const SHELL: [&str; 3] = ["$ ls", "notes.txt", "$ sap"];

const EVERYTHING: SessionOptions = SessionOptions {
    mouse: true,
    keyboard_enhancement: true,
    inline_exit: InlineExit::Clear,
};

fn open(fake: &Fake, mode: DisplayMode) -> TerminalSession<Fake> {
    TerminalSession::open(fake.clone(), mode, EVERYTHING).unwrap()
}

/// Draws `text` over the whole frame.
fn draw(session: &mut TerminalSession<Fake>, text: &str) {
    session
        .draw(|frame| frame.render_widget(Paragraph::new(text), frame.area()))
        .unwrap();
}

const INLINE: DisplayMode = DisplayMode::Inline { height: 2 };

#[test]
fn full_screen_draws_on_the_alternate_screen_and_leaves_the_shell_alone() {
    let fake = Fake::new(20, 6, &SHELL);
    let mut session = open(&fake, DisplayMode::FullScreen);
    assert_eq!(session.mode(), DisplayMode::FullScreen);
    assert_eq!(
        fake.modes(),
        [
            Mode::Raw,
            Mode::BracketedPaste,
            Mode::KeyboardEnhancement,
            Mode::AlternateScreen,
            Mode::Mouse
        ]
    );
    draw(&mut session, "player");
    assert!(fake.on_alt());
    assert_eq!(fake.alt_rows()[0], "player");
    assert_eq!(session.viewport(), Rect::new(0, 0, 20, 6));

    session.close(&mut ()).unwrap();
    assert_eq!(fake.modes(), []);
    let closing: Vec<_> = fake.events().into_iter().skip(5).collect();
    assert_eq!(
        closing,
        [
            Event::Set(Mode::Mouse, false),
            Event::Set(Mode::AlternateScreen, false),
            Event::Set(Mode::KeyboardEnhancement, false),
            Event::Set(Mode::BracketedPaste, false),
            Event::Set(Mode::Raw, false),
        ],
        "newest first"
    );
    assert!(!fake.on_alt());
    assert_eq!(fake.main_rows()[..4], ["$ ls", "notes.txt", "$ sap", ""]);
    assert_eq!(fake.cursor(), Position::new(0, 3));
    assert!(fake.cursor_visible());
}

#[test]
fn inline_draws_below_the_shell_and_parks_the_cursor_at_the_top() {
    let fake = Fake::new(20, 8, &SHELL);
    let mut session = open(&fake, INLINE);
    assert_eq!(session.mode(), INLINE);
    assert!(
        !fake.modes().contains(&Mode::Mouse) && !fake.on_alt(),
        "no mouse or alternate screen inline"
    );
    draw(&mut session, "title\nprogress");
    assert_eq!(session.viewport(), Rect::new(0, 3, 20, 2));
    assert_eq!(
        fake.main_rows()[..6],
        ["$ ls", "notes.txt", "$ sap", "title", "progress", ""]
    );
    assert_eq!(
        fake.cursor(),
        Position::new(1, 3),
        "column 1: WezTerm moves a cursor in column 0 up a row when it re-wraps"
    );
    assert!(!fake.cursor_visible());
}

#[test]
fn inline_at_the_bottom_scrolls_the_shell_up() {
    let fake = Fake::new(20, 4, &SHELL);
    let mut session = open(&fake, INLINE);
    draw(&mut session, "title\nprogress");
    assert_eq!(session.viewport(), Rect::new(0, 2, 20, 2));
    assert_eq!(
        fake.main_rows(),
        ["notes.txt", "$ sap", "title", "progress"]
    );
    assert_eq!(fake.cursor(), Position::new(1, 2));
}

#[test]
fn a_terminal_that_doesnt_report_the_cursor_starts_in_full_screen() {
    let fake = Fake::new(20, 8, &SHELL);
    fake.screen().answers = false;
    let mut session = open(&fake, INLINE);
    assert_eq!(session.mode(), DisplayMode::FullScreen);
    assert!(fake.on_alt());
    draw(&mut session, "player");
    assert_eq!(fake.alt_rows()[0], "player");
}

#[test]
fn switching_brings_the_viewport_back_where_it_was() {
    let fake = Fake::new(20, 8, &SHELL);
    let mut session = open(&fake, INLINE);
    let mut hook = Hook::default();
    draw(&mut session, "title\nprogress");

    session.switch(DisplayMode::FullScreen, &mut hook).unwrap();
    assert_eq!((hook.left, hook.entered), (1, 1));
    let events = fake.events();
    let leave = events
        .iter()
        .position(|event| *event == Event::Out("<leave>".into()));
    let enter = events
        .iter()
        .position(|event| *event == Event::Set(Mode::AlternateScreen, true));
    assert!(
        leave < enter,
        "art is cleared on the screen it was drawn on"
    );
    assert_eq!(fake.main_rows()[3], "", "the inline player is cleared");
    assert!(fake.on_alt() && fake.modes().contains(&Mode::Mouse));
    draw(&mut session, "manager");
    assert_eq!(fake.alt_rows()[0], "manager");

    session.switch(INLINE, &mut hook).unwrap();
    assert_eq!((hook.left, hook.entered), (2, 2));
    assert!(!fake.on_alt() && !fake.modes().contains(&Mode::Mouse));
    draw(&mut session, "title\nprogress");
    assert_eq!(session.viewport(), Rect::new(0, 3, 20, 2));
    assert_eq!(fake.main_rows()[..3], SHELL);

    // A taller player opens on the same row, and stays on the same screen.
    session
        .switch(DisplayMode::Inline { height: 4 }, &mut hook)
        .unwrap();
    assert_eq!((hook.left, hook.entered), (2, 2));
    draw(&mut session, "1\n2\n3\n4");
    assert_eq!(session.viewport(), Rect::new(0, 3, 20, 4));
    assert_eq!(
        fake.main_rows()[..8],
        ["$ ls", "notes.txt", "$ sap", "1", "2", "3", "4", ""]
    );
}

#[test]
fn switching_to_inline_without_a_cursor_reply_stays_in_full_screen() {
    let fake = Fake::new(20, 8, &SHELL);
    let mut session = open(&fake, DisplayMode::FullScreen);
    fake.screen().answers = false;
    let mut hook = Hook::default();
    session.switch(INLINE, &mut hook).unwrap();
    assert_eq!(session.mode(), DisplayMode::FullScreen);
    assert!(fake.on_alt());
    assert_eq!(
        (hook.left, hook.entered),
        (1, 1),
        "the alternate screen was left and entered again"
    );
}

#[test]
fn a_resize_reopens_the_viewport_on_its_row() {
    let fake = Fake::new(20, 8, &SHELL);
    let mut session = open(&fake, INLINE);
    draw(&mut session, "title\nprogress");
    // ratatui would move a narrower viewport to the top and clear the whole screen.
    fake.resize(15, 8);
    draw(&mut session, "title\nprogress");
    assert_eq!(session.viewport(), Rect::new(0, 3, 15, 2));
    assert_eq!(
        fake.main_rows()[..6],
        ["$ ls", "notes.txt", "$ sap", "title", "progress", ""]
    );
    fake.resize(30, 8);
    draw(&mut session, "title\nprogress");
    assert_eq!(session.viewport(), Rect::new(0, 3, 30, 2));
    assert_eq!(fake.main_rows()[..3], SHELL);
    assert_eq!(fake.cursor(), Position::new(1, 3));
}

#[test]
fn a_resize_follows_the_cursor_and_clears_its_whole_row() {
    let fake = Fake::new(20, 8, &SHELL);
    let mut session = open(&fake, INLINE);
    draw(&mut session, "title\nprogress");
    // A terminal that re-wraps the shell's lines moves the player, and the cursor with it.
    {
        let mut screen = fake.screen();
        let mut cell = Cell::default();
        cell.set_symbol("~");
        screen.main.draw([(0, 4, &cell)].into_iter()).unwrap();
        Backend::set_cursor_position(&mut screen.main, Position::new(1, 4)).unwrap();
    }
    fake.resize(15, 8);
    draw(&mut session, "title\nprogress");
    assert_eq!(session.viewport(), Rect::new(0, 4, 15, 2));
    assert_eq!(
        fake.main_rows()[3..7],
        ["title", "title", "progress", ""],
        "from column 0"
    );
}

#[test]
fn a_new_inline_height_after_a_resize_opens_where_the_cursor_went() {
    let fake = Fake::new(20, 8, &SHELL);
    let mut session = open(&fake, DisplayMode::Inline { height: 4 });
    draw(&mut session, "1\n2\n3\n4");
    // A terminal that re-wraps moves the player down a row, and the cursor with it.
    Backend::set_cursor_position(&mut fake.screen().main, Position::new(1, 4)).unwrap();
    fake.resize(15, 8);
    // Narrower, the app asks for a shorter player before the next draw.
    session.switch(INLINE, &mut Hook::default()).unwrap();
    draw(&mut session, "title\nprogress");
    assert_eq!(session.viewport(), Rect::new(0, 4, 15, 2));
    assert_eq!(
        fake.main_rows()[3..8],
        ["1", "title", "progress", "", ""],
        "cleared from the cursor's row down"
    );
}

#[test]
fn ratatui_never_moves_the_viewport_by_itself() {
    let fake = Fake::new(20, 8, &SHELL);
    let mut session = open(&fake, INLINE);
    draw(&mut session, "title\nprogress");
    // The terminal narrows after the session looked at its size, before ratatui does. ratatui
    // would move the viewport to the top and clear the screen.
    fake.screen().resize_after_asked = Some((15, 8));
    draw(&mut session, "title\nprogress");
    assert_eq!(session.viewport(), Rect::new(0, 3, 20, 2));
    assert_eq!(fake.main_rows()[..3], SHELL);
    // The next draw follows the resize.
    assert!(session.draw_queries());
    draw(&mut session, "title\nprogress");
    assert_eq!(session.viewport(), Rect::new(0, 3, 15, 2));
    assert_eq!(
        fake.main_rows()[..6],
        ["$ ls", "notes.txt", "$ sap", "title", "progress", ""]
    );
}

#[test]
fn a_forced_redraw_draws_every_cell_again() {
    for mode in [DisplayMode::FullScreen, INLINE] {
        let fake = Fake::new(20, 8, &SHELL);
        let mut session = open(&fake, mode);
        let top = session.viewport().y;
        draw(&mut session, "player");
        // Something else wrote over the player.
        let scribble = |fake: &Fake| {
            let mut screen = fake.screen();
            let backend = screen.active();
            let mut cell = Cell::default();
            cell.set_symbol("#");
            backend.draw([(0, top, &cell)].into_iter()).unwrap();
        };
        let player_row = |fake: &Fake| {
            let rows = if fake.on_alt() {
                fake.alt_rows()
            } else {
                fake.main_rows()
            };
            rows[usize::from(top)].clone()
        };
        scribble(&fake);
        draw(&mut session, "player");
        assert_eq!(
            player_row(&fake),
            "#layer",
            "{mode:?}: only changes are drawn"
        );
        session.force_redraw();
        draw(&mut session, "player");
        assert_eq!(player_row(&fake), "player", "{mode:?}");
        assert_eq!(fake.main_rows()[..3], SHELL, "{mode:?}");
    }
}

#[test]
fn suspending_puts_the_terminal_back_and_resuming_sets_it_up_again() {
    let fake = Fake::new(20, 8, &SHELL);
    let mut session = open(&fake, INLINE);
    let mut hook = Hook::default();
    draw(&mut session, "title\nprogress");

    session.suspend(&mut hook).unwrap();
    assert!(session.is_suspended());
    assert_eq!(fake.modes(), []);
    assert_eq!(fake.main_rows()[3], "", "the player is cleared");
    assert_eq!(fake.cursor(), Position::new(0, 3));
    assert!(fake.cursor_visible());
    draw(&mut session, "not drawn");
    assert_eq!(fake.main_rows()[3], "");

    // The shell prints a line while sap is stopped.
    {
        let mut screen = fake.screen();
        let mut cell = Cell::default();
        cell.set_symbol("$");
        screen.main.draw([(0, 3, &cell)].into_iter()).unwrap();
        Backend::set_cursor_position(&mut screen.main, Position::new(0, 4)).unwrap();
    }
    session.resume(&mut hook).unwrap();
    assert_eq!((hook.left, hook.entered), (1, 1));
    assert_eq!(
        fake.modes(),
        [Mode::Raw, Mode::BracketedPaste, Mode::KeyboardEnhancement]
    );
    draw(&mut session, "title\nprogress");
    assert_eq!(session.viewport(), Rect::new(0, 4, 20, 2));
    assert_eq!(fake.main_rows()[3..6], ["$", "title", "progress"]);

    let fake = Fake::new(20, 8, &SHELL);
    let mut session = open(&fake, DisplayMode::FullScreen);
    session.suspend(&mut hook).unwrap();
    assert!(!fake.on_alt());
    assert_eq!(fake.modes(), []);
    session.resume(&mut hook).unwrap();
    assert!(fake.on_alt() && fake.modes().contains(&Mode::Mouse));
    assert_eq!((hook.left, hook.entered), (2, 2));
}

#[test]
fn quitting_inline_clears_or_keeps_the_player() {
    let fake = Fake::new(20, 8, &SHELL);
    let mut session = open(&fake, INLINE);
    draw(&mut session, "title\nprogress");
    session.close(&mut ()).unwrap();
    assert_eq!(
        fake.main_rows()[..5],
        ["$ ls", "notes.txt", "$ sap", "", ""]
    );
    assert_eq!(
        fake.cursor(),
        Position::new(0, 3),
        "the prompt comes back there"
    );
    assert!(fake.cursor_visible());
    assert_eq!(fake.modes(), []);

    let fake = Fake::new(20, 4, &SHELL);
    let options = SessionOptions {
        inline_exit: InlineExit::Keep,
        ..EVERYTHING
    };
    let mut session = TerminalSession::open(fake.clone(), INLINE, options).unwrap();
    draw(&mut session, "title\nprogress");
    session.close(&mut ()).unwrap();
    assert_eq!(fake.main_rows(), ["$ sap", "title", "progress", ""]);
    assert_eq!(
        fake.cursor(),
        Position::new(0, 3),
        "the prompt comes back below it"
    );
}

#[test]
fn a_failed_setup_puts_back_what_it_did() {
    let fake = Fake::new(20, 8, &SHELL);
    fake.screen().refuse = Some(Mode::AlternateScreen);
    let result = TerminalSession::open(fake.clone(), DisplayMode::FullScreen, EVERYTHING);
    assert!(result.is_err());
    assert_eq!(
        fake.events(),
        [
            Event::Set(Mode::Raw, true),
            Event::Set(Mode::BracketedPaste, true),
            Event::Set(Mode::KeyboardEnhancement, true),
            Event::Set(Mode::KeyboardEnhancement, false),
            Event::Set(Mode::BracketedPaste, false),
            Event::Set(Mode::Raw, false),
        ]
    );
}

#[test]
fn dropping_the_session_puts_the_terminal_back() {
    let fake = Fake::new(20, 8, &SHELL);
    let options = SessionOptions::default();
    let mut session =
        TerminalSession::open(fake.clone(), DisplayMode::FullScreen, options).unwrap();
    assert_eq!(
        fake.modes(),
        [Mode::Raw, Mode::BracketedPaste, Mode::AlternateScreen],
        "no mouse or keyboard flags unless asked"
    );
    draw(&mut session, "player");
    drop(session);
    assert_eq!(fake.modes(), []);
    assert!(!fake.on_alt());
    assert!(fake.cursor_visible());
}

#[test]
fn a_new_inline_height_that_falls_back_tells_the_hook() {
    let fake = Fake::new(20, 8, &SHELL);
    let mut session = open(&fake, INLINE);
    let mut hook = Hook::default();
    draw(&mut session, "title\nprogress");
    fake.screen().answers = false;
    session
        .switch(DisplayMode::Inline { height: 4 }, &mut hook)
        .unwrap();
    assert_eq!(session.mode(), DisplayMode::FullScreen);
    assert!(fake.on_alt());
    assert_eq!(
        (hook.left, hook.entered),
        (0, 1),
        "the cache must forget images sent on the main screen"
    );
}

#[test]
fn draws_that_would_query_the_terminal_say_so() {
    let fake = Fake::new(20, 8, &SHELL);
    let mut session = open(&fake, INLINE);
    draw(&mut session, "title\nprogress");
    assert!(!session.draw_queries());
    session.force_redraw();
    assert!(
        session.draw_queries(),
        "a forced redraw reopens the viewport"
    );
    draw(&mut session, "title\nprogress");
    assert!(!session.draw_queries());
    fake.resize(30, 8);
    assert!(session.draw_queries(), "so does a resize");

    // A draw that can't place the viewport again falls back, and says the screen changed.
    fake.screen().answers = false;
    draw(&mut session, "title\nprogress");
    assert_eq!(session.mode(), DisplayMode::FullScreen);
    assert!(session.take_screen_change());
    assert!(!session.take_screen_change(), "once");
    assert!(!session.draw_queries(), "full screen never asks");
    session.force_redraw();
    assert!(!session.draw_queries());
}

#[test]
fn the_mouse_turns_on_and_off_at_once_in_full_screen_and_later_inline() {
    let fake = Fake::new(20, 8, &SHELL);
    let mut session = open(&fake, DisplayMode::FullScreen);
    let mut hook = Hook::default();
    assert!(fake.modes().contains(&Mode::Mouse));
    session.set_mouse(false).unwrap();
    assert!(!fake.modes().contains(&Mode::Mouse));
    session.set_mouse(true).unwrap();
    assert!(fake.modes().contains(&Mode::Mouse));

    // Inline, it waits for full screen.
    session.switch(INLINE, &mut hook).unwrap();
    session.set_mouse(false).unwrap();
    assert!(!fake.modes().contains(&Mode::Mouse));
    session.switch(DisplayMode::FullScreen, &mut hook).unwrap();
    assert!(!fake.modes().contains(&Mode::Mouse), "off, as asked");
}
