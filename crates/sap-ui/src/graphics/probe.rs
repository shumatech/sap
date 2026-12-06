// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! sap's terminal graphics probe (DESIGN.md §4.6, step 3 findings).
//!
//! It sends ratatui-image's query and reads the replies with ratatui-image's parser, but on the
//! calling thread against a hard deadline. ratatui-image's own probe leaves a reader thread behind
//! when the terminal is slow, which swallows a keypress and undoes raw mode.

use std::io;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use ratatui_image::picker::ProtocolType;
use ratatui_image::picker::cap_parser::{Parser, QueryStdioOptions, Response};

use super::caps::{CellSize, GraphicsCaps, Hints, ProbeOutcome, interpret};

/// How long to wait for the terminal when nothing has arrived yet.
pub const PROBE_TIMEOUT: Duration = Duration::from_millis(200);

/// How long to wait once the terminal has started answering. Stopping halfway would leave the
/// rest of its replies to be read as keypresses.
pub const PROBE_TIMEOUT_ANSWERING: Duration = Duration::from_secs(1);

/// Asks whether the terminal has the kitty keyboard protocol. One that has it answers
/// `CSI ? flags u`, which ratatui-image's parser skips. It goes outside any tmux passthrough, so
/// inside tmux it's tmux that answers (or doesn't).
const KEYBOARD_QUERY: &str = "\x1b[?u";

/// The cell size the terminal's window reports (its size in pixels over its size in cells),
/// without writing to the terminal: cheap enough for every resize. `None` when it reports no
/// pixel size, as some terminals and multiplexers don't.
#[must_use]
pub fn window_cell() -> Option<CellSize> {
    terminal::window_cell()
}

/// Queries the terminal for its image protocol and cell size, and whether it has the kitty
/// keyboard protocol.
///
/// Must run before anything else reads stdin. Puts the terminal in raw mode for the query and
/// leaves it as it found it.
#[must_use]
pub fn probe() -> GraphicsCaps {
    let start = Instant::now();
    let var = |name: &str| std::env::var(name).ok();
    let hints = Hints::from_env(var);
    if let Some(reason) = hints.skip_query {
        return interpret(
            hints,
            &[],
            None,
            ProbeOutcome::Skipped(reason),
            start.elapsed(),
        );
    }
    match turn_on_passthrough(hints, var, run_tmux) {
        Passthrough::NotAsked => {}
        Passthrough::TurnedOn => tracing::debug!("tmux: passthrough turned on for the pane"),
        Passthrough::Failed(error) => {
            tracing::info!("tmux: couldn't turn on passthrough for the pane ({error})");
        }
    }
    // The deadline starts once tmux has answered; the elapsed time counts tmux too.
    let exchange =
        terminal::query(&query(hints), Instant::now()).unwrap_or_else(|error| Exchange {
            responses: Vec::new(),
            keyboard: false,
            outcome: ProbeOutcome::Failed(error.to_string()),
        });
    GraphicsCaps {
        keyboard: exchange.keyboard,
        ..interpret(
            hints,
            &exchange.responses,
            terminal::window_cell(),
            exchange.outcome,
            start.elapsed(),
        )
    }
}

/// The tmux command that turns on passthrough for the current pane: ratatui-image's own, which
/// every `Picker` runs too (DESIGN.md §5).
const PASSTHROUGH_ON: [&str; 4] = ["set", "-p", "allow-passthrough", "on"];

/// What [`turn_on_passthrough`] did.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Passthrough {
    /// Not inside tmux, or no tmux server to ask: `TERM` says tmux but `TMUX` isn't set, as in an
    /// ssh session started from tmux.
    NotAsked,
    TurnedOn,
    /// tmux refused (one older than 3.3 has no `allow-passthrough`) or couldn't be run.
    Failed(String),
}

/// Inside tmux, turns on passthrough for sap's pane, so the image queries reach the terminal
/// outside tmux: with it off (tmux's default), they're dropped and the probe times out. `var`
/// reads an environment variable; `tmux` runs tmux with arguments.
pub(crate) fn turn_on_passthrough(
    hints: Hints,
    var: impl Fn(&str) -> Option<String>,
    tmux: impl FnOnce(&[&str]) -> io::Result<()>,
) -> Passthrough {
    if !hints.tmux || var("TMUX").is_none_or(|value| value.is_empty()) {
        return Passthrough::NotAsked;
    }
    match tmux(&PASSTHROUGH_ON) {
        Ok(()) => Passthrough::TurnedOn,
        Err(error) => Passthrough::Failed(error.to_string()),
    }
}

/// Runs tmux, away from the terminal: it mustn't read the keys meant for sap.
fn run_tmux(args: &[&str]) -> io::Result<()> {
    let output = Command::new("tmux")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()?;
    if output.status.success() {
        return Ok(());
    }
    let message = String::from_utf8_lossy(&output.stderr);
    Err(io::Error::other(match message.trim() {
        "" => output.status.to_string(),
        message => message.to_owned(),
    }))
}

/// The query for these hints.
fn query(hints: Hints) -> String {
    let mut options = QueryStdioOptions::default();
    if hints.skip_kitty_and_sixel {
        options.blacklist_protocols = vec![ProtocolType::Kitty, ProtocolType::Sixel];
    }
    format!("{KEYBOARD_QUERY}{}", Parser::query(hints.tmux, options))
}

/// Talking to the terminal, so the exchange can be tested without one.
pub(crate) trait ProbeIo {
    /// Sends the query.
    fn send(&mut self, bytes: &[u8]) -> io::Result<()>;

    /// Waits up to `timeout` for input, then reads what's there: `None` if nothing arrived in
    /// time, `Some(0)` at the end of input.
    fn receive(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<Option<usize>>;
}

/// The replies, and how the exchange ended.
#[derive(Debug, PartialEq)]
pub(crate) struct Exchange {
    pub(crate) responses: Vec<Response>,
    /// Whether the keyboard protocol's reply came.
    pub(crate) keyboard: bool,
    pub(crate) outcome: ProbeOutcome,
}

/// Sends `query` and collects replies until the closing status report, the end of input, or the
/// deadline: [`PROBE_TIMEOUT`] after `start`, or [`PROBE_TIMEOUT_ANSWERING`] once anything has
/// arrived.
pub(crate) fn exchange(io: &mut impl ProbeIo, query: &str, start: Instant) -> io::Result<Exchange> {
    io.send(query.as_bytes())?;
    let mut parser = Parser::new();
    let mut responses = Vec::new();
    let mut keyboard = KeyboardReply::default();
    let mut answering = false;
    let mut buffer = [0_u8; 256];
    let end = |outcome, responses, keyboard: KeyboardReply| {
        Ok(Exchange {
            responses,
            keyboard: keyboard.seen,
            outcome,
        })
    };
    loop {
        let limit = if answering {
            PROBE_TIMEOUT_ANSWERING
        } else {
            PROBE_TIMEOUT
        };
        let remaining = (start + limit).saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return end(ProbeOutcome::TimedOut, responses, keyboard);
        }
        let count = match io.receive(&mut buffer, remaining)? {
            None => continue,
            Some(0) => return end(ProbeOutcome::InputClosed, responses, keyboard),
            Some(count) => count,
        };
        answering = true;
        for &byte in &buffer[..count] {
            keyboard.push(byte);
            for response in parser.push(char::from(byte)) {
                if response == Response::Status {
                    return end(ProbeOutcome::Answered, responses, keyboard);
                }
                responses.push(response);
            }
        }
    }
}

/// Spots the keyboard protocol's reply, `ESC [ ? digits u`, as the bytes arrive.
#[derive(Debug, Default, Clone, Copy)]
struct KeyboardReply {
    /// How much of the reply has matched: 1 after `ESC`, 2 after `[`, 3 after `?`, 4 after a
    /// digit.
    matched: u8,
    seen: bool,
}

impl KeyboardReply {
    fn push(&mut self, byte: u8) {
        self.matched = match (self.matched, byte) {
            (_, 0x1b) => 1,
            (1, b'[') => 2,
            (2, b'?') => 3,
            (3 | 4, b'0'..=b'9') => 4,
            (4, b'u') => {
                self.seen = true;
                0
            }
            _ => 0,
        };
    }
}

#[cfg(unix)]
mod terminal {
    //! The real terminal: stdout for the query, stdin read with `poll`.

    use std::io::{self, Write as _};
    use std::os::fd::{AsFd as _, BorrowedFd};
    use std::time::{Duration, Instant};

    use ratatui::crossterm::terminal;
    use rustix::event::{PollFd, PollFlags, Timespec};

    use super::{Exchange, ProbeIo, exchange};
    use crate::graphics::caps::CellSize;

    struct Stdio<'a> {
        stdin: BorrowedFd<'a>,
    }

    impl ProbeIo for Stdio<'_> {
        fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
            let mut stdout = io::stdout();
            stdout.write_all(bytes)?;
            stdout.flush()
        }

        fn receive(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<Option<usize>> {
            let timeout = Timespec {
                tv_sec: timeout.as_secs().try_into().unwrap_or(i64::MAX),
                tv_nsec: timeout.subsec_nanos().into(),
            };
            let mut fds = [PollFd::new(&self.stdin, PollFlags::IN)];
            if rustix::event::poll(&mut fds, Some(&timeout))? == 0 {
                return Ok(None);
            }
            Ok(Some(rustix::io::read(self.stdin, buffer)?))
        }
    }

    /// Sends the query to the terminal on stdin and stdout, in raw mode.
    pub(super) fn query(query: &str, start: Instant) -> io::Result<Exchange> {
        let stdin = io::stdin();
        let stdin = stdin.as_fd();
        if !rustix::termios::isatty(stdin) {
            return Err(io::Error::other("stdin isn't a terminal"));
        }
        let was_raw = terminal::is_raw_mode_enabled()?;
        if !was_raw {
            terminal::enable_raw_mode()?;
        }
        let result = exchange(&mut Stdio { stdin }, query, start);
        if !was_raw {
            terminal::disable_raw_mode()?;
        }
        result
    }

    /// The cell size from the terminal's size in pixels, if it reports one.
    pub(super) fn window_cell() -> Option<CellSize> {
        let size = terminal::window_size().ok()?;
        if size.columns == 0 || size.rows == 0 {
            return None;
        }
        CellSize::new(size.width / size.columns, size.height / size.rows)
    }
}

#[cfg(not(unix))]
mod terminal {
    //! Querying needs `poll` on stdin. Until there's a Windows implementation, the environment
    //! hints decide.

    use std::io;
    use std::time::Instant;

    use super::Exchange;
    use crate::graphics::caps::CellSize;

    pub(super) fn query(_query: &str, _start: Instant) -> io::Result<Exchange> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "not supported on this platform",
        ))
    }

    pub(super) fn window_cell() -> Option<CellSize> {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::thread;

    use super::*;

    /// One event from the fake terminal.
    enum Event {
        /// Bytes that are ready to read.
        Bytes(&'static str),
        /// Nothing arrives for this long (or until the timeout, if that's sooner).
        Silence(Duration),
    }

    /// A terminal that replays `events`, then reports the end of input.
    struct Fake {
        events: VecDeque<Event>,
        sent: Vec<u8>,
    }

    impl Fake {
        fn new(events: Vec<Event>) -> Self {
            Self {
                events: events.into(),
                sent: Vec::new(),
            }
        }
    }

    impl ProbeIo for Fake {
        fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.sent.extend_from_slice(bytes);
            Ok(())
        }

        fn receive(&mut self, buffer: &mut [u8], timeout: Duration) -> io::Result<Option<usize>> {
            match self.events.pop_front() {
                None => Ok(Some(0)),
                Some(Event::Bytes(text)) => {
                    let count = text.len().min(buffer.len());
                    buffer[..count].copy_from_slice(&text.as_bytes()[..count]);
                    if count < text.len() {
                        let rest = &text[count..];
                        self.events.push_front(Event::Bytes(rest));
                    }
                    Ok(Some(count))
                }
                Some(Event::Silence(length)) => {
                    thread::sleep(length.min(timeout));
                    if length > timeout {
                        self.events
                            .push_front(Event::Silence(length.saturating_sub(timeout)));
                    }
                    Ok(None)
                }
            }
        }
    }

    const KITTY: &str = "\x1b_Gi=31;OK\x1b\\";
    const SIXEL: &str = "\x1b[?64;4c";
    const CELL: &str = "\x1b[6;18;8t";
    const STATUS: &str = "\x1b[0n";

    fn run(events: Vec<Event>) -> Exchange {
        exchange(&mut Fake::new(events), "query", Instant::now()).unwrap()
    }

    #[test]
    fn a_full_answer() {
        let mut fake = Fake::new(vec![
            Event::Bytes(KITTY),
            Event::Bytes(SIXEL),
            Event::Bytes(CELL),
            Event::Bytes(STATUS),
        ]);
        let result = exchange(&mut fake, "the query", Instant::now()).unwrap();
        assert_eq!(fake.sent, b"the query");
        assert_eq!(
            result,
            Exchange {
                responses: vec![
                    Response::Kitty,
                    Response::Sixel,
                    Response::CellSize(Some((8, 18)))
                ],
                keyboard: false,
                outcome: ProbeOutcome::Answered,
            }
        );
    }

    #[test]
    fn replies_split_across_reads() {
        let split = vec![
            Event::Bytes("\x1b_Gi=3"),
            Event::Bytes("1;OK\x1b"),
            Event::Bytes("\\\x1b[6;18"),
            Event::Bytes(";8t\x1b[0"),
            Event::Bytes("n"),
        ];
        assert_eq!(
            run(split),
            Exchange {
                responses: vec![Response::Kitty, Response::CellSize(Some((8, 18)))],
                keyboard: false,
                outcome: ProbeOutcome::Answered,
            }
        );
    }

    #[test]
    fn garbage_is_ignored() {
        let garbage = vec![
            Event::Bytes("\x1bjunk\x1b[42"),
            Event::Bytes(CELL),
            Event::Bytes("\x1bmore junk"),
            Event::Bytes(STATUS),
        ];
        assert_eq!(
            run(garbage),
            Exchange {
                responses: vec![Response::CellSize(Some((8, 18)))],
                keyboard: false,
                outcome: ProbeOutcome::Answered,
            }
        );
    }

    #[test]
    fn the_keyboard_protocol_reply_is_spotted() {
        let with = run(vec![
            Event::Bytes("\x1b[?"),
            Event::Bytes("1u"),
            Event::Bytes(CELL),
            Event::Bytes(STATUS),
        ]);
        assert!(with.keyboard);
        assert_eq!(with.responses, [Response::CellSize(Some((8, 18)))]);
        for without in ["\x1b[?u", "\x1b[1u", "\x1b[?1;2c", "?1u"] {
            assert!(
                !run(vec![Event::Bytes(without), Event::Bytes(STATUS)]).keyboard,
                "{without:?}"
            );
        }
    }

    #[test]
    fn nothing_stops_at_the_short_timeout() {
        let started = Instant::now();
        let result = run(vec![Event::Silence(Duration::from_secs(5))]);
        let elapsed = started.elapsed();
        assert_eq!(result.outcome, ProbeOutcome::TimedOut);
        assert_eq!(result.responses, Vec::new());
        assert!(
            elapsed >= PROBE_TIMEOUT && elapsed < PROBE_TIMEOUT_ANSWERING,
            "{elapsed:?}"
        );
    }

    #[test]
    fn a_slow_answer_gets_the_long_timeout() {
        // The terminal starts answering in time, then pauses past the short timeout.
        let slow = vec![
            Event::Bytes(KITTY),
            Event::Silence(PROBE_TIMEOUT + Duration::from_millis(100)),
            Event::Bytes(CELL),
            Event::Bytes(STATUS),
        ];
        assert_eq!(
            run(slow),
            Exchange {
                responses: vec![Response::Kitty, Response::CellSize(Some((8, 18)))],
                keyboard: false,
                outcome: ProbeOutcome::Answered,
            }
        );
    }

    #[test]
    fn a_stalled_answer_keeps_what_arrived() {
        let stalled = vec![Event::Bytes(KITTY), Event::Silence(Duration::from_secs(5))];
        let started = Instant::now();
        let result = run(stalled);
        assert!(started.elapsed() >= PROBE_TIMEOUT_ANSWERING);
        assert_eq!(
            result,
            Exchange {
                responses: vec![Response::Kitty],
                keyboard: false,
                outcome: ProbeOutcome::TimedOut,
            }
        );
    }

    #[test]
    fn the_end_of_input() {
        assert_eq!(
            run(vec![Event::Bytes(KITTY)]),
            Exchange {
                responses: vec![Response::Kitty],
                keyboard: false,
                outcome: ProbeOutcome::InputClosed,
            }
        );
    }

    /// A tmux that records what it was asked, and answers `answer`.
    fn passthrough(
        hints: Hints,
        vars: &[(&str, &str)],
        answer: io::Result<()>,
    ) -> (Passthrough, Vec<String>) {
        let mut asked = Vec::new();
        let outcome = turn_on_passthrough(
            hints,
            |name| {
                vars.iter()
                    .find(|(var, _)| *var == name)
                    .map(|(_, value)| (*value).to_owned())
            },
            |args| {
                asked = args.iter().map(|&arg| arg.to_owned()).collect();
                answer
            },
        );
        (outcome, asked)
    }

    const IN_TMUX: Hints = Hints {
        tmux: true,
        skip_kitty_and_sixel: false,
        iterm2: false,
        true_color: false,
        skip_query: None,
    };

    const TMUX_VAR: (&str, &str) = ("TMUX", "/tmp/tmux-1000/default,1234,0");

    #[test]
    fn passthrough_is_turned_on_inside_tmux() {
        let (outcome, asked) = passthrough(IN_TMUX, &[TMUX_VAR], Ok(()));
        assert_eq!(outcome, Passthrough::TurnedOn);
        assert_eq!(asked, ["set", "-p", "allow-passthrough", "on"]);
    }

    #[test]
    fn tmux_isnt_asked_outside_tmux_or_without_its_server() {
        for (hints, vars) in [
            (Hints::default(), &[TMUX_VAR][..]),
            (IN_TMUX, &[][..]),
            (IN_TMUX, &[("TMUX", "")][..]),
        ] {
            let (outcome, asked) = passthrough(hints, vars, Ok(()));
            assert_eq!(outcome, Passthrough::NotAsked, "{hints:?} {vars:?}");
            assert_eq!(asked, Vec::<String>::new());
        }
    }

    #[test]
    fn the_probe_goes_on_when_tmux_refuses() {
        let (outcome, _) = passthrough(
            IN_TMUX,
            &[TMUX_VAR],
            Err(io::Error::other("invalid option: allow-passthrough")),
        );
        assert_eq!(
            outcome,
            Passthrough::Failed("invalid option: allow-passthrough".to_owned())
        );
    }

    #[test]
    fn the_query_follows_the_hints() {
        let plain = query(Hints::default());
        assert!(plain.starts_with(KEYBOARD_QUERY));
        assert!(
            plain.contains("\x1b_Gi=31") && plain.contains("\x1b[c") && plain.ends_with("\x1b[5n")
        );
        let wezterm = query(Hints {
            skip_kitty_and_sixel: true,
            ..Hints::default()
        });
        assert!(!wezterm.contains("\x1b_Gi=31") && !wezterm.contains("\x1b[c"));
        assert!(wezterm.contains("\x1b[16t"));
        let tmux = query(Hints {
            tmux: true,
            ..Hints::default()
        });
        assert!(
            tmux.starts_with("\x1b[?u\x1bPtmux;"),
            "keyboard query outside passthrough"
        );
    }
}
