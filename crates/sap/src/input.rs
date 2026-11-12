// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The input reader (DESIGN.md §4.3): keys, the mouse and resizes on a thread of its own.
//!
//! It pauses while the terminal is being asked something, such as the cursor position to place
//! an inline viewport, since the reply comes in on the same input and the reader would take it
//! instead. It also pauses while sap is suspended. To be sure it isn't reading, it waits for input
//! with a short timeout rather than blocking, and [`InputReader::pause`] returns only once it's
//! between waits. Keys typed meanwhile stay queued in the terminal and arrive after.

use std::io;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use ratatui::crossterm::event::{self, Event, KeyEventKind};
use ratatui::layout::Size;
use sap_ui::keymap::KeyChord;
use sap_ui::mouse::Mouse;

use crate::app::AppEvent;

/// How long the reader waits for input at a time: the longest a pause waits for it.
const POLL: Duration = Duration::from_millis(100);

/// Where input comes from: the terminal, or a fake in tests.
pub trait InputSource: Send + 'static {
    /// Waits up to `timeout` for input: whether there is some.
    ///
    /// # Errors
    ///
    /// When the terminal can't be read.
    fn poll(&mut self, timeout: Duration) -> io::Result<bool>;

    /// Reads what's there.
    ///
    /// # Errors
    ///
    /// When the terminal can't be read.
    fn read(&mut self) -> io::Result<Event>;
}

/// The terminal, through crossterm.
pub struct Terminal;

impl InputSource for Terminal {
    fn poll(&mut self, timeout: Duration) -> io::Result<bool> {
        event::poll(timeout)
    }

    fn read(&mut self) -> io::Result<Event> {
        event::read()
    }
}

#[derive(Debug, Default)]
struct GateState {
    /// A pause is asked for.
    paused: bool,
    /// The reader is waiting for the pause to end, not reading.
    parked: bool,
}

#[derive(Debug, Default)]
struct Gate {
    state: Mutex<GateState>,
    changed: Condvar,
}

impl Gate {
    fn lock(&self) -> MutexGuard<'_, GateState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The reader's side: waits while paused, saying it's parked.
    fn wait_open(&self) {
        let mut state = self.lock();
        while state.paused {
            state.parked = true;
            self.changed.notify_all();
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        state.parked = false;
    }
}

/// The input thread.
pub struct InputReader {
    gate: Arc<Gate>,
}

/// While this lives, the reader doesn't read.
pub struct Paused<'a> {
    gate: &'a Gate,
}

impl Drop for Paused<'_> {
    fn drop(&mut self) {
        self.gate.lock().paused = false;
        self.gate.changed.notify_all();
    }
}

impl InputReader {
    /// Starts reading `source`, sending keys, the mouse and resizes to `sender`, until it goes away or
    /// the source fails.
    pub fn spawn(mut source: impl InputSource, sender: Sender<AppEvent>) -> Self {
        let gate = Arc::new(Gate::default());
        let reader_gate = Arc::clone(&gate);
        let spawned = thread::Builder::new()
            .name("sap-input".into())
            .spawn(move || {
                loop {
                    reader_gate.wait_open();
                    match source.poll(POLL) {
                        Ok(false) => continue,
                        Ok(true) => {}
                        Err(error) => {
                            tracing::error!("can't read the terminal: {error}");
                            return;
                        }
                    }
                    let event = match source.read() {
                        Ok(Event::Key(key)) if key.kind != KeyEventKind::Release => {
                            match KeyChord::from_event(key) {
                                Some(chord) => AppEvent::Key(chord),
                                None => continue,
                            }
                        }
                        Ok(Event::Mouse(mouse)) => match Mouse::from_event(mouse) {
                            Some(mouse) => AppEvent::Mouse(mouse),
                            None => continue,
                        },
                        Ok(Event::Resize(width, height)) => {
                            AppEvent::Resize(Size::new(width, height))
                        }
                        Ok(_) => continue,
                        Err(error) => {
                            tracing::error!("can't read the terminal: {error}");
                            return;
                        }
                    };
                    if sender.send(event).is_err() {
                        return;
                    }
                }
            });
        if let Err(error) = spawned {
            tracing::error!("can't start the input thread: {error}");
        }
        Self { gate }
    }

    /// Stops reading until the returned guard is dropped. Waits until the reader is between
    /// waits for input (at most [`POLL`]). If the reader has stopped, returns at once.
    #[must_use]
    pub fn pause(&self) -> Paused<'_> {
        let mut state = self.gate.lock();
        state.paused = true;
        // A stopped reader never parks: give it a little longer than a poll, then go on.
        let deadline = POLL * 3;
        while !state.parked {
            let (next, timeout) = self
                .gate
                .changed
                .wait_timeout(state, deadline)
                .unwrap_or_else(PoisonError::into_inner);
            state = next;
            if timeout.timed_out() {
                break;
            }
        }
        Paused { gate: &self.gate }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc;

    use ratatui::crossterm::event::{
        KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    };
    use sap_ui::mouse::MouseKind;

    use super::*;

    /// Input that arrives on a schedule, and records whether it's touched while it shouldn't be.
    struct Fake {
        events: Arc<Mutex<VecDeque<Event>>>,
        reading: Arc<AtomicBool>,
        polls: Arc<AtomicUsize>,
    }

    impl InputSource for Fake {
        fn poll(&mut self, timeout: Duration) -> io::Result<bool> {
            self.reading.store(true, Ordering::SeqCst);
            self.polls.fetch_add(1, Ordering::SeqCst);
            let waited = Duration::from_millis(5).min(timeout);
            thread::sleep(waited);
            let ready = !self.events.lock().unwrap().is_empty();
            self.reading.store(false, Ordering::SeqCst);
            Ok(ready)
        }

        fn read(&mut self) -> io::Result<Event> {
            Ok(self.events.lock().unwrap().pop_front().unwrap())
        }
    }

    fn mouse(kind: MouseEventKind) -> Event {
        Event::Mouse(MouseEvent {
            kind,
            column: 4,
            row: 2,
            modifiers: KeyModifiers::NONE,
        })
    }

    fn key(c: char) -> Event {
        Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
    }

    #[test]
    fn keys_the_mouse_and_resizes_are_sent_and_the_rest_dropped() {
        let events = Arc::new(Mutex::new(VecDeque::from([
            key('a'),
            Event::Key(KeyEvent {
                kind: KeyEventKind::Release,
                ..KeyEvent::new(KeyCode::Char('b'), KeyModifiers::NONE)
            }),
            Event::Resize(80, 24),
            Event::FocusGained,
            mouse(MouseEventKind::Moved),
            mouse(MouseEventKind::Down(MouseButton::Right)),
            mouse(MouseEventKind::Down(MouseButton::Left)),
            key('c'),
        ])));
        let (sender, receiver) = mpsc::channel();
        let _reader = InputReader::spawn(
            Fake {
                events,
                reading: Arc::default(),
                polls: Arc::default(),
            },
            sender,
        );
        let got: Vec<AppEvent> = (0..4)
            .map(|_| receiver.recv_timeout(Duration::from_secs(5)).unwrap())
            .collect();
        assert!(matches!(&got[0], AppEvent::Key(chord) if *chord == KeyChord::char('a')));
        assert!(matches!(got[1], AppEvent::Resize(size) if size == Size::new(80, 24)));
        assert!(matches!(
            got[2],
            AppEvent::Mouse(mouse) if mouse == Mouse::new(MouseKind::Press, 4, 2)
        ));
        assert!(matches!(&got[3], AppEvent::Key(chord) if *chord == KeyChord::char('c')));
    }

    #[test]
    fn a_pause_returns_only_once_the_reader_has_stopped_reading() {
        let events = Arc::new(Mutex::new(VecDeque::new()));
        let reading = Arc::new(AtomicBool::new(false));
        let polls = Arc::new(AtomicUsize::new(0));
        let (sender, receiver) = mpsc::channel();
        let reader = InputReader::spawn(
            Fake {
                events: Arc::clone(&events),
                reading: Arc::clone(&reading),
                polls: Arc::clone(&polls),
            },
            sender,
        );
        for _ in 0..20 {
            let paused = reader.pause();
            assert!(!reading.load(Ordering::SeqCst), "reading during a pause");
            let before = polls.load(Ordering::SeqCst);
            // A key typed meanwhile waits.
            events.lock().unwrap().push_back(key('x'));
            thread::sleep(Duration::from_millis(20));
            assert_eq!(
                polls.load(Ordering::SeqCst),
                before,
                "polled during a pause"
            );
            assert!(receiver.try_recv().is_err());
            drop(paused);
            let got = receiver.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(matches!(got, AppEvent::Key(_)), "and arrives after");
        }
    }

    #[test]
    fn pausing_a_stopped_reader_returns() {
        struct Broken;
        impl InputSource for Broken {
            fn poll(&mut self, _: Duration) -> io::Result<bool> {
                Err(io::Error::other("gone"))
            }
            fn read(&mut self) -> io::Result<Event> {
                Err(io::Error::other("gone"))
            }
        }
        let (sender, _receiver) = mpsc::channel();
        let reader = InputReader::spawn(Broken, sender);
        thread::sleep(Duration::from_millis(20));
        let started = std::time::Instant::now();
        drop(reader.pause());
        assert!(started.elapsed() < Duration::from_secs(2));
    }
}
