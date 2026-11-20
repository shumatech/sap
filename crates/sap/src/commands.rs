// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Running a track or album command's plan with the terminal handed over (DESIGN.md §3.6b).
//!
//! Each run is `sh -c <command> sap <files…>`, so `"$@"` is the files, in its directory with its
//! variables. `sh`, never `$SHELL`: zsh ties `$path` to `PATH`. A dim line before each says
//! which run it is. The run loop has left raw mode and the full screen, so the command has the
//! terminal; sap goes on playing meanwhile, on another thread.
//!
//! `Ctrl-C` reaches the command and sap alike, as they share the terminal. While commands run,
//! sap catches `SIGINT` and `SIGQUIT` and does nothing with them, as a shell does. It doesn't
//! ignore them: an ignored signal stays ignored across `exec`, so the command couldn't be
//! stopped. A command ended by a signal stops the runs left.

use std::fmt;
use std::io::{self, Write};
use std::os::unix::process::ExitStatusExt as _;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use ratatui::crossterm::event::{self, Event, KeyEventKind};
use ratatui::crossterm::terminal;

use crate::app::command_plan::{CommandPlan, Run};

/// What `sh -c` names the command, its `$0`.
const NAME: &str = "sap";

/// The exit status a shell gives a command it can't find.
const NOT_FOUND: i32 = 127;

/// How a run that failed ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// With this exit status, not 0.
    Exit(i32),
    /// Killed by this signal.
    Signal(i32),
    /// `sh` couldn't be started, for this reason.
    NotStarted(String),
}

impl fmt::Display for Ended {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exit(NOT_FOUND) => write!(f, "exit {NOT_FOUND}: command not found"),
            Self::Exit(code) => write!(f, "exit {code}"),
            Self::Signal(signal) => write!(f, "stopped by {}", signal_name(*signal)),
            Self::NotStarted(why) => write!(f, "couldn't start sh: {why}"),
        }
    }
}

/// `signal`'s name, `SIGINT`, or its number.
fn signal_name(signal: i32) -> String {
    let name = match signal {
        1 => "SIGHUP",
        2 => "SIGINT",
        3 => "SIGQUIT",
        6 => "SIGABRT",
        9 => "SIGKILL",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        15 => "SIGTERM",
        _ => return format!("signal {signal}"),
    };
    name.to_owned()
}

/// A run that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// The run's label: its file, or its directory and how many files.
    pub label: String,
    /// How it ended.
    pub ended: Ended,
}

/// What running a plan did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// The runs planned.
    pub planned: usize,
    /// The runs started, the one stopped by a signal included.
    pub ran: usize,
    /// The runs that failed, in order.
    pub failures: Vec<Failure>,
}

impl Outcome {
    /// Whether a run was stopped by a signal, leaving the rest unrun.
    #[must_use]
    pub fn stopped(&self) -> bool {
        self.failures
            .last()
            .is_some_and(|failure| matches!(failure.ended, Ended::Signal(_)))
            && self.ran < self.planned
    }

    /// What's said at the end: *Ran 12 times; 1 failed (exit 2).*, *Stopped after 3 of 12.*
    #[must_use]
    pub fn summary(&self) -> String {
        let text = if self.stopped() {
            format!("Stopped after {} of {}", self.ran, self.planned)
        } else {
            match self.ran {
                1 => "Ran once".to_owned(),
                ran => format!("Ran {ran} times"),
            }
        };
        // The run that stopped them was said already.
        let failed = self.failures.len() - usize::from(self.stopped());
        let failed = match failed {
            0 => String::new(),
            1 => format!("; 1 failed ({})", self.failures[0].ended),
            failed => format!("; {failed} failed"),
        };
        format!("{text}{failed}.")
    }
}

/// Runs each of `plan`'s runs in turn, the line before each written to `out`, with the
/// command's input and output from `stdio` (the terminal, or files in tests). A run killed by a
/// signal stops the rest.
pub(crate) fn run_plan(
    plan: &CommandPlan,
    out: &mut dyn Write,
    stdio: &dyn Fn() -> io::Result<[Stdio; 3]>,
) -> Outcome {
    let planned = plan.runs.len();
    let mut outcome = Outcome {
        planned,
        ran: 0,
        failures: Vec::new(),
    };
    for (index, run) in plan.runs.iter().enumerate() {
        let _ = writeln!(
            out,
            "\x1b[2m── {}/{planned} · {}\x1b[0m",
            index + 1,
            run.label
        );
        let _ = out.flush();
        outcome.ran += 1;
        let ended = match spawn(&plan.command, run, stdio) {
            Ok(status) => ended(status),
            Err(error) => Some(Ended::NotStarted(error.to_string())),
        };
        let Some(ended) = ended else {
            continue;
        };
        let signal = matches!(ended, Ended::Signal(_));
        outcome.failures.push(Failure {
            label: run.label.clone(),
            ended,
        });
        if signal {
            break;
        }
    }
    outcome
}

/// Runs `run` and waits for it.
fn spawn(
    command: &str,
    run: &Run,
    stdio: &dyn Fn() -> io::Result<[Stdio; 3]>,
) -> io::Result<ExitStatus> {
    let [input, output, errors] = stdio()?;
    let mut sh = Command::new("sh");
    sh.arg("-c")
        .arg(command)
        .arg(NAME)
        .args(&run.files)
        .current_dir(&run.directory)
        .stdin(input)
        .stdout(output)
        .stderr(errors);
    for (name, value) in &run.env {
        match value {
            Some(value) => sh.env(name, value),
            None => sh.env_remove(name),
        };
    }
    sh.status()
}

/// How `status` ended, if it failed.
fn ended(status: ExitStatus) -> Option<Ended> {
    match (status.code(), status.signal()) {
        (Some(0), _) => None,
        (Some(code), _) => Some(Ended::Exit(code)),
        (None, Some(signal)) => Some(Ended::Signal(signal)),
        (None, None) => Some(Ended::Exit(-1)),
    }
}

/// Runs `plan` on the terminal the run loop handed over: the runs, then the summary, then a key
/// to go back to sap.
pub(crate) fn run_in_terminal(plan: &CommandPlan) -> Outcome {
    let mut out = io::stdout();
    let outcome = {
        let _caught = Interrupts::catch();
        run_plan(plan, &mut out, &|| {
            Ok([Stdio::inherit(), Stdio::inherit(), Stdio::inherit()])
        })
    };
    let _ = writeln!(out, "{} Press any key to return to sap.", outcome.summary());
    let _ = out.flush();
    wait_for_key();
    outcome
}

/// Waits for a key in raw mode, so any key does. Keys typed while the commands ran are dropped
/// first, so none of them answers for the reader.
fn wait_for_key() {
    let _ = rustix::termios::tcflush(
        rustix::stdio::stdin(),
        rustix::termios::QueueSelector::IFlush,
    );
    if let Err(error) = terminal::enable_raw_mode() {
        tracing::warn!("can't wait for a key: {error}");
        return;
    }
    loop {
        match event::read() {
            Ok(Event::Key(key)) if key.kind == KeyEventKind::Press => break,
            Ok(_) => {}
            Err(error) => {
                tracing::warn!("can't read a key: {error}");
                break;
            }
        }
    }
    let _ = terminal::disable_raw_mode();
}

/// While this lives, `SIGINT` and `SIGQUIT` do nothing to sap; before and after, what they
/// always do.
struct Interrupts;

impl Interrupts {
    /// Catches them. The handler is installed once, acting as the signal's default until it's
    /// told not to.
    fn catch() -> Self {
        default_action().store(false, Ordering::SeqCst);
        Self
    }
}

impl Drop for Interrupts {
    fn drop(&mut self) {
        default_action().store(true, Ordering::SeqCst);
    }
}

/// Whether `SIGINT` and `SIGQUIT` do what they always do, the handlers installed the first time
/// it's asked.
fn default_action() -> &'static Arc<AtomicBool> {
    static DEFAULT: OnceLock<Arc<AtomicBool>> = OnceLock::new();
    DEFAULT.get_or_init(|| {
        let default = Arc::new(AtomicBool::new(true));
        for signal in [signal_hook::consts::SIGINT, signal_hook::consts::SIGQUIT] {
            if let Err(error) =
                signal_hook::flag::register_conditional_default(signal, Arc::clone(&default))
            {
                tracing::warn!("can't catch {}: {error}", signal_name(signal));
            }
        }
        default
    })
}

#[cfg(test)]
mod tests;
