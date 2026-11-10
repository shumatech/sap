// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Where sap keeps its files (DESIGN.md §4.8): config, data, state and cache in the platform's
//! directories (`XDG_*` on Linux), with overrides from the environment, the command line and the
//! config file.

use std::path::{Component, Path, PathBuf};

use directories::{BaseDirs, ProjectDirs, UserDirs};

use crate::config::Config;

/// The platform's directories for sap, before any overrides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dirs {
    /// The home directory, for `~` in config paths.
    pub home: PathBuf,
    /// `~/.config/sap`
    pub config: PathBuf,
    /// `~/.local/share/sap`
    pub data: PathBuf,
    /// `~/.local/state/sap`, or the local data directory where the platform has no state
    /// directory.
    pub state: PathBuf,
    /// `~/.cache/sap`
    pub cache: PathBuf,
    /// The system music folder (`XDG_MUSIC_DIR` on Linux), if there is one.
    pub music: Option<PathBuf>,
}

impl Dirs {
    /// The current user's directories, or `None` without a home directory.
    #[must_use]
    pub fn from_platform() -> Option<Self> {
        let base = BaseDirs::new()?;
        let project = ProjectDirs::from("", "", "sap")?;
        Some(Self {
            home: base.home_dir().to_owned(),
            config: project.config_dir().to_owned(),
            data: project.data_dir().to_owned(),
            state: project
                .state_dir()
                .unwrap_or_else(|| project.data_local_dir())
                .to_owned(),
            cache: project.cache_dir().to_owned(),
            music: UserDirs::new().and_then(|user| user.audio_dir().map(Path::to_owned)),
        })
    }
}

/// Overrides that apply before the config file is read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Overrides {
    /// `SAP_CONFIG_DIR`: the config directory.
    pub config_dir: Option<PathBuf>,
    /// `--config`: the config file.
    pub config_file: Option<PathBuf>,
}

/// Every file and directory sap uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// The config directory.
    pub config_dir: PathBuf,
    /// `config.toml`, or the file given with `--config`.
    pub config_file: PathBuf,
    /// Whether `config_file` is the usual one, which is written on first run, and not one given
    /// with `--config`.
    pub default_config_file: bool,
    /// User themes.
    pub themes_dir: PathBuf,
    /// The data directory.
    pub data_dir: PathBuf,
    /// The library database.
    pub db_file: PathBuf,
    /// The state directory.
    pub state_dir: PathBuf,
    /// The restorable session.
    pub session_file: PathBuf,
    /// The saved queue.
    pub queue_file: PathBuf,
    /// The log.
    pub log_file: PathBuf,
    /// The cache directory.
    pub cache_dir: PathBuf,
    /// Thumbnails and extracted covers.
    pub art_dir: PathBuf,
    /// Saved playlists.
    pub playlists_dir: PathBuf,
    /// The system music folder, if there is one: where the file picker adds sources from.
    pub music_dir: Option<PathBuf>,
    /// For `~` in config paths, and the file picker's home.
    pub home: PathBuf,
}

impl Paths {
    /// Resolves every path from the platform's directories and the early overrides. The database
    /// and playlist locations are the defaults until [`Paths::apply`] reads the config.
    #[must_use]
    pub fn resolve(dirs: Dirs, overrides: &Overrides) -> Self {
        let config_dir = overrides
            .config_dir
            .clone()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or(dirs.config);
        let (config_file, default_config_file) = match &overrides.config_file {
            Some(file) => (file.clone(), false),
            None => (config_dir.join("config.toml"), true),
        };
        let music_dir = dirs.music.clone();
        let playlists_dir = dirs.music.map_or_else(
            || dirs.data.join("playlists"),
            |music| music.join("Playlists"),
        );
        Self {
            themes_dir: config_dir.join("themes"),
            config_dir,
            config_file,
            default_config_file,
            db_file: dirs.data.join("library.db"),
            data_dir: dirs.data,
            session_file: dirs.state.join("session.toml"),
            queue_file: dirs.state.join("queue.m3u8"),
            log_file: dirs.state.join("sap.log"),
            state_dir: dirs.state,
            art_dir: dirs.cache.join("art"),
            cache_dir: dirs.cache,
            playlists_dir,
            music_dir,
            home: dirs.home,
        }
    }

    /// Applies the config's `library.db_path` and `playlists.dir`, where set. `~` is the home
    /// directory, and a relative path is relative to the config file's directory.
    pub fn apply(&mut self, config: &Config) {
        if let Some(path) = self.user_path(&config.library.db_path) {
            self.db_file = path;
        }
        if let Some(path) = self.user_path(&config.playlists.dir) {
            self.playlists_dir = path;
        }
    }

    /// A path from the config file, or `None` if it's empty.
    fn user_path(&self, path: &Path) -> Option<PathBuf> {
        if path.as_os_str().is_empty() {
            return None;
        }
        let mut components = path.components();
        let expanded = match components.next() {
            Some(Component::Normal(first)) if first == "~" => self.home.join(components.as_path()),
            _ => path.to_owned(),
        };
        if expanded.is_absolute() {
            return Some(expanded);
        }
        let base = self.config_file.parent().unwrap_or(&self.config_dir);
        Some(base.join(expanded))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirs(music: bool) -> Dirs {
        Dirs {
            home: PathBuf::from("/home/u"),
            config: PathBuf::from("/home/u/.config/sap"),
            data: PathBuf::from("/home/u/.local/share/sap"),
            state: PathBuf::from("/home/u/.local/state/sap"),
            cache: PathBuf::from("/home/u/.cache/sap"),
            music: music.then(|| PathBuf::from("/home/u/Music")),
        }
    }

    fn resolve(music: bool) -> Paths {
        Paths::resolve(dirs(music), &Overrides::default())
    }

    fn path(text: &str) -> PathBuf {
        PathBuf::from(text)
    }

    #[test]
    fn the_defaults() {
        let paths = resolve(true);
        assert_eq!(paths.config_file, path("/home/u/.config/sap/config.toml"));
        assert!(paths.default_config_file);
        assert_eq!(paths.themes_dir, path("/home/u/.config/sap/themes"));
        assert_eq!(paths.db_file, path("/home/u/.local/share/sap/library.db"));
        assert_eq!(
            paths.session_file,
            path("/home/u/.local/state/sap/session.toml")
        );
        assert_eq!(
            paths.queue_file,
            path("/home/u/.local/state/sap/queue.m3u8")
        );
        assert_eq!(paths.log_file, path("/home/u/.local/state/sap/sap.log"));
        assert_eq!(paths.art_dir, path("/home/u/.cache/sap/art"));
        assert_eq!(paths.playlists_dir, path("/home/u/Music/Playlists"));
    }

    #[test]
    fn playlists_fall_back_to_the_data_directory() {
        assert_eq!(
            resolve(false).playlists_dir,
            path("/home/u/.local/share/sap/playlists")
        );
    }

    #[test]
    fn the_config_directory_and_file_can_be_overridden() {
        let overrides = Overrides {
            config_dir: Some(path("/etc/sap")),
            config_file: None,
        };
        let paths = Paths::resolve(dirs(true), &overrides);
        assert_eq!(paths.config_file, path("/etc/sap/config.toml"));
        assert_eq!(paths.themes_dir, path("/etc/sap/themes"));
        assert!(paths.default_config_file);

        let overrides = Overrides {
            config_dir: Some(path("/etc/sap")),
            config_file: Some(path("/tmp/try.toml")),
        };
        let paths = Paths::resolve(dirs(true), &overrides);
        assert_eq!(paths.config_file, path("/tmp/try.toml"));
        assert!(!paths.default_config_file);
        assert_eq!(paths.themes_dir, path("/etc/sap/themes"));

        let empty = Overrides {
            config_dir: Some(PathBuf::new()),
            config_file: None,
        };
        assert_eq!(Paths::resolve(dirs(true), &empty), resolve(true));
    }

    #[test]
    fn the_config_file_moves_the_database_and_playlists() {
        let mut config = Config::default();
        let mut paths = resolve(true);
        paths.apply(&config);
        assert_eq!(paths, resolve(true), "empty values keep the defaults");

        config.library.db_path = path("~/db/sap.db");
        config.playlists.dir = path("/srv/playlists");
        paths.apply(&config);
        assert_eq!(paths.db_file, path("/home/u/db/sap.db"));
        assert_eq!(paths.playlists_dir, path("/srv/playlists"));

        config.library.db_path = path("~");
        config.playlists.dir = path("lists");
        paths.apply(&config);
        assert_eq!(paths.db_file, path("/home/u"));
        assert_eq!(paths.playlists_dir, path("/home/u/.config/sap/lists"));

        config.library.db_path = path("~user/x.db");
        paths.apply(&config);
        assert_eq!(paths.db_file, path("/home/u/.config/sap/~user/x.db"));
    }

    #[test]
    fn relative_config_paths_follow_an_alternate_config_file() {
        let overrides = Overrides {
            config_dir: None,
            config_file: Some(path("/tmp/try/sap.toml")),
        };
        let mut paths = Paths::resolve(dirs(true), &overrides);
        let mut config = Config::default();
        config.playlists.dir = path("lists");
        paths.apply(&config);
        assert_eq!(paths.playlists_dir, path("/tmp/try/lists"));
    }
}
