// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Logging to a file (DESIGN.md §4.9). Nothing goes to stdout or stderr, which belong to the TUI.
//! `SAP_LOG` takes `tracing` directives such as `debug` or `warn,sap_library=trace`; without it,
//! each `-v` raises sap's own level from `info` to `debug` to `trace`. Other crates log warnings
//! and errors only.

use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use tracing::level_filters::LevelFilter;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::filter::Targets;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;
use tracing_subscriber::{Layer as _, fmt};

/// The log is set aside as `sap.log.1` at startup once it's this big, replacing the one before.
pub const MAX_LOG_BYTES: u64 = 8 * 1024 * 1024;

/// The log filter.
#[derive(Debug, Clone)]
pub struct LogFilter {
    /// What gets logged.
    pub targets: Targets,
    /// Why `SAP_LOG` was ignored, if it was.
    pub problem: Option<String>,
}

impl LogFilter {
    /// The filter from `SAP_LOG`, if set and not empty, or else from the `-v` count.
    #[must_use]
    pub fn new(sap_log: Option<&str>, verbose: u8) -> Self {
        let from_verbose = || {
            let level = match verbose {
                0 => LevelFilter::INFO,
                1 => LevelFilter::DEBUG,
                _ => LevelFilter::TRACE,
            };
            // Targets match by prefix, so `sap` covers every `sap_*` crate, and frame timings
            // too unless they're turned off: only `SAP_LOG` turns them on (DESIGN.md §7.7).
            Targets::new()
                .with_default(LevelFilter::WARN)
                .with_target("sap", level)
                .with_target(crate::timing::TARGET, LevelFilter::OFF)
        };
        match sap_log.map(str::trim).filter(|text| !text.is_empty()) {
            None => Self {
                targets: from_verbose(),
                problem: None,
            },
            Some(text) => match text.parse() {
                Ok(targets) => Self {
                    targets,
                    problem: None,
                },
                Err(error) => Self {
                    targets: from_verbose(),
                    problem: Some(format!("SAP_LOG={text:?} ignored: {error}")),
                },
            },
        }
    }
}

/// Sets `path` aside as `<path>.1` if it's at least `limit` bytes. Returns whether it did.
///
/// # Errors
///
/// The file exists but can't be inspected or renamed.
pub fn rotate(path: &Path, limit: u64) -> io::Result<bool> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.len() >= limit => {
            let mut old = path.as_os_str().to_owned();
            old.push(".1");
            fs::rename(path, PathBuf::from(old))?;
            Ok(true)
        }
        Ok(_) => Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Starts logging to `path`, appending, after rotating it if it's grown too big. The log is
/// written on a background thread until the returned guard is dropped, which flushes it.
///
/// # Errors
///
/// The log can't be opened, or logging was already started.
pub fn init(path: &Path, filter: &LogFilter) -> anyhow::Result<WorkerGuard> {
    let open = || -> io::Result<fs::File> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        rotate(path, MAX_LOG_BYTES)?;
        OpenOptions::new().create(true).append(true).open(path)
    };
    let file = open().with_context(|| format!("can't open the log {}", path.display()))?;
    let (writer, guard) = tracing_appender::non_blocking(file);
    let layer = fmt::layer()
        .with_writer(writer)
        .with_ansi(false)
        .with_filter(filter.targets.clone());
    tracing_subscriber::registry()
        .with(layer)
        .try_init()
        .context("logging was already started")?;
    if let Some(problem) = &filter.problem {
        tracing::warn!("{problem}");
    }
    Ok(guard)
}

#[cfg(test)]
mod tests {
    use tracing::Level;

    use super::*;

    fn enabled(filter: &LogFilter, target: &str, level: Level) -> bool {
        filter.targets.would_enable(target, &level)
    }

    #[test]
    fn verbosity_raises_only_sap_levels() {
        let quiet = LogFilter::new(None, 0);
        assert!(quiet.problem.is_none());
        assert!(enabled(&quiet, "sap_library::scan", Level::INFO));
        assert!(!enabled(&quiet, "sap_library::scan", Level::DEBUG));
        assert!(enabled(&quiet, "symphonia", Level::WARN));
        assert!(!enabled(&quiet, "symphonia", Level::INFO));

        let debug = LogFilter::new(None, 1);
        assert!(enabled(&debug, "sap", Level::DEBUG));
        assert!(!enabled(&debug, "sap_ui", Level::TRACE));
        assert!(!enabled(&debug, "symphonia", Level::INFO));

        let trace = LogFilter::new(Some("  "), 3);
        assert!(enabled(&trace, "sap_core::queue", Level::TRACE));
        assert!(!enabled(&trace, "symphonia", Level::INFO));
        assert!(
            !enabled(&trace, "sap_timing", Level::DEBUG),
            "-v doesn't turn frame timings on"
        );
    }

    #[test]
    fn sap_log_turns_frame_timings_on() {
        let filter = LogFilter::new(Some("info,sap_timing=debug"), 0);
        assert!(enabled(&filter, "sap_timing", Level::DEBUG));
        assert!(!enabled(&filter, "sap_timing", Level::TRACE));
        assert!(enabled(&filter, "sap_ui", Level::INFO));
    }

    #[test]
    fn sap_log_takes_directives() {
        let filter = LogFilter::new(Some("debug"), 0);
        assert!(filter.problem.is_none());
        assert!(enabled(&filter, "symphonia", Level::DEBUG));

        let filter = LogFilter::new(Some("warn,sap_library=trace"), 2);
        assert!(enabled(&filter, "sap_library", Level::TRACE));
        assert!(
            !enabled(&filter, "sap_ui", Level::INFO),
            "SAP_LOG wins over -v"
        );
    }

    #[test]
    fn a_bad_sap_log_falls_back_to_verbosity() {
        let filter = LogFilter::new(Some("sap=loud"), 1);
        assert!(filter.problem.as_deref().unwrap().contains("sap=loud"));
        assert!(enabled(&filter, "sap", Level::DEBUG));
    }

    #[test]
    fn rotation() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("sap.log");
        let old = dir.path().join("sap.log.1");
        assert!(!rotate(&log, 10).unwrap(), "no log yet");

        fs::write(&log, "short").unwrap();
        assert!(!rotate(&log, 10).unwrap());
        assert!(log.exists());

        fs::write(&old, "older").unwrap();
        fs::write(&log, "0123456789").unwrap();
        assert!(rotate(&log, 10).unwrap());
        assert!(!log.exists());
        assert_eq!(fs::read_to_string(&old).unwrap(), "0123456789");
    }
}
