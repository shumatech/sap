// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Startup (DESIGN.md §4.6): paths, the config file, then logging.

pub mod logging;
pub mod paths;

use std::ffi::OsString;
use std::path::PathBuf;

use anyhow::Context as _;
use tracing_appender::non_blocking::WorkerGuard;

pub use logging::LogFilter;
pub use paths::{Dirs, Overrides, Paths};

use crate::cli::Cli;
use crate::config::Config;

/// The environment variables sap reads.
#[derive(Debug, Clone, Default)]
pub struct Env {
    /// `SAP_CONFIG_DIR`
    pub config_dir: Option<OsString>,
    /// `SAP_LOG`
    pub log: Option<String>,
}

impl Env {
    /// The current process's environment.
    #[must_use]
    pub fn current() -> Self {
        Self {
            config_dir: std::env::var_os("SAP_CONFIG_DIR"),
            log: std::env::var("SAP_LOG").ok(),
        }
    }
}

/// What startup produced.
#[derive(Debug)]
pub struct Startup {
    /// Every path sap uses.
    pub paths: Paths,
    /// The configuration.
    pub config: Config,
    /// The config keys sap doesn't know, already logged.
    pub unknown_keys: Vec<String>,
    /// Keeps the log writer running. Dropping it flushes the log.
    pub log_guard: WorkerGuard,
}

/// Resolves the paths, loads the config (writing the commented default on first run), and starts
/// logging.
///
/// # Errors
///
/// No home directory, a config file that can't be read, written or parsed, or a log that can't be
/// opened.
pub fn start(cli: &Cli, env: &Env) -> anyhow::Result<Startup> {
    let dirs = Dirs::from_platform().context("can't find your home directory: is HOME set?")?;
    let overrides = Overrides {
        config_dir: env.config_dir.clone().map(PathBuf::from),
        config_file: cli.config.clone(),
    };
    let mut paths = Paths::resolve(dirs, &overrides);
    let loaded = Config::load(&paths.config_file, paths.default_config_file)?;
    paths.apply(&loaded.config);

    let filter = LogFilter::new(env.log.as_deref(), cli.verbose);
    let log_guard = logging::init(&paths.log_file, &filter)?;
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "sap started");
    tracing::debug!(?paths);
    if loaded.created {
        tracing::info!(file = %paths.config_file.display(), "wrote the default config");
    }
    for key in &loaded.unknown_keys {
        tracing::warn!(file = %paths.config_file.display(), "unknown config key {key:?} ignored");
    }
    Ok(Startup {
        paths,
        config: loaded.config,
        unknown_keys: loaded.unknown_keys,
        log_guard,
    })
}
