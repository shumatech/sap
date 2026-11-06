// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! `xtask/sample-library.toml`: which albums to copy and which variants to derive from them.

use std::collections::HashSet;
use std::path::{Component, Path};

use anyhow::{Context as _, Result, bail, ensure};
use serde::Deserialize;

/// The sample library configuration.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    /// Album folders, relative to the music folder, copied into `music/`.
    pub(crate) albums: Vec<String>,
    /// Whether to copy every album's `cover.jpg` into `covers/`.
    #[serde(default)]
    pub(crate) copy_all_covers: bool,
    /// Which albums the derived variants are built from.
    pub(crate) variants: Variants,
}

/// The albums and sizes the derived variants use. Every album must also be in `albums`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Variants {
    /// How many tracks of an album each variant uses.
    pub(crate) tracks: usize,
    /// Transcoded to every supported format.
    pub(crate) transcode: String,
    /// Transcoded to FLAC in a second source tree.
    pub(crate) overlap: Vec<String>,
    /// Retagged copies and artwork layouts.
    pub(crate) retag: String,
    /// A compilation, copied without its album artist.
    pub(crate) compilation: String,
    /// An album by an artist whose name starts with "The", copied with sort tags.
    pub(crate) sort: String,
    /// How many synthetic files to generate for scan performance.
    pub(crate) tiny_files: usize,
    /// How deep the deep folder tree goes.
    pub(crate) deep_levels: usize,
}

impl Config {
    /// Reads and validates a configuration file.
    pub(crate) fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("couldn't read {}", path.display()))?;
        Self::parse(&text).with_context(|| format!("invalid {}", path.display()))
    }

    /// Parses and validates a configuration.
    pub(crate) fn parse(text: &str) -> Result<Self> {
        let config: Self = toml::from_str(text)?;
        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<()> {
        ensure!(!self.albums.is_empty(), "`albums` is empty");
        let mut seen = HashSet::new();
        for album in &self.albums {
            ensure!(
                is_plain_relative(album),
                "album {album:?} isn't a plain relative path"
            );
            ensure!(seen.insert(album), "album {album:?} is listed twice");
        }

        let variants = &self.variants;
        // The multi-disc layout splits the tracks across two discs.
        ensure!(variants.tracks >= 2, "`variants.tracks` must be at least 2");
        ensure!(
            variants.deep_levels >= 1,
            "`variants.deep_levels` must be at least 1"
        );
        let used = [
            ("transcode", &variants.transcode),
            ("retag", &variants.retag),
            ("compilation", &variants.compilation),
            ("sort", &variants.sort),
        ]
        .into_iter()
        .chain(variants.overlap.iter().map(|album| ("overlap", album)));
        for (variant, album) in used {
            ensure!(
                seen.contains(album),
                "`variants.{variant}` album {album:?} isn't in `albums`"
            );
        }
        if sort_name(artist_of(&variants.sort)).is_none() {
            bail!(
                "`variants.sort` album {:?} needs an artist starting with \"The \"",
                variants.sort
            );
        }
        Ok(())
    }
}

/// The artist folder of an album path, such as `The Beatles` for `The Beatles/Abbey Road`.
pub(crate) fn artist_of(album: &str) -> &str {
    album.split('/').next().unwrap_or(album)
}

/// The sort name for an artist starting with "The", such as `Beatles, The`.
pub(crate) fn sort_name(artist: &str) -> Option<String> {
    let rest = artist.strip_prefix("The ")?;
    (!rest.is_empty()).then(|| format!("{rest}, The"))
}

/// Whether a path is relative, uses `/` separators, and has no `.` or `..` parts.
fn is_plain_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.contains('\\')
        && path.split('/').all(|part| !part.is_empty())
        && Path::new(path)
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = r#"
albums = ["A/One", "The Band/Two", "Various Artists/Three"]
copy_all_covers = true

[variants]
tracks = 3
transcode = "A/One"
overlap = ["A/One", "Various Artists/Three"]
retag = "A/One"
compilation = "Various Artists/Three"
sort = "The Band/Two"
tiny_files = 100
deep_levels = 4
"#;

    fn with(old: &str, new: &str) -> String {
        assert!(VALID.contains(old), "{old}");
        VALID.replacen(old, new, 1)
    }

    fn error(text: &str) -> String {
        format!("{:#}", Config::parse(text).unwrap_err())
    }

    #[test]
    fn parses_a_valid_config() {
        let config = Config::parse(VALID).unwrap();
        assert_eq!(config.albums.len(), 3);
        assert!(config.copy_all_covers);
        assert_eq!(config.variants.tracks, 3);
        assert_eq!(config.variants.overlap, ["A/One", "Various Artists/Three"]);
        assert_eq!(config.variants.tiny_files, 100);
    }

    #[test]
    fn copy_all_covers_defaults_to_off() {
        let config = Config::parse(&with("copy_all_covers = true\n", "")).unwrap();
        assert!(!config.copy_all_covers);
    }

    #[test]
    fn the_committed_config_is_valid() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("sample-library.toml");
        Config::load(&path).unwrap();
    }

    #[test]
    fn rejects_unknown_keys() {
        assert!(error(&with("tracks = 3", "tracks = 3\ncolor = 1")).contains("color"));
    }

    #[test]
    fn rejects_album_paths_that_could_escape_the_music_folder() {
        for bad in ["/abs/olute", "../up", "A/../B", "./A", "A//B", "A\\B", ""] {
            let text = with(
                r#"albums = ["A/One","#,
                &format!("albums = [{bad:?}, \"A/One\","),
            );
            assert!(error(&text).contains("plain relative path"), "{bad:?}");
        }
    }

    #[test]
    fn rejects_duplicate_and_missing_albums() {
        assert!(error(&with(r#""A/One", "The"#, r#""A/One", "A/One", "The"#)).contains("twice"));
        assert!(error(&with("albums = [", "albums = [], old = [")).contains("old"));
        let empty = with(
            r#"albums = ["A/One", "The Band/Two", "Various Artists/Three"]"#,
            "albums = []",
        );
        assert!(error(&empty).contains("empty"));
    }

    #[test]
    fn variant_albums_must_be_copied_albums() {
        let text = with(r#"retag = "A/One""#, r#"retag = "B/Other""#);
        assert!(error(&text).contains("`variants.retag` album \"B/Other\""));
        let text = with(r#"overlap = ["A/One","#, r#"overlap = ["C/X","#);
        assert!(error(&text).contains("`variants.overlap`"));
    }

    #[test]
    fn rejects_too_few_tracks_and_levels() {
        assert!(error(&with("tracks = 3", "tracks = 1")).contains("at least 2"));
        assert!(error(&with("deep_levels = 4", "deep_levels = 0")).contains("at least 1"));
    }

    #[test]
    fn the_sort_album_needs_a_the_artist() {
        let text = with(r#"sort = "The Band/Two""#, r#"sort = "A/One""#);
        assert!(error(&text).contains("starting with \"The \""));
    }

    #[test]
    fn sort_names_move_the_article_to_the_end() {
        assert_eq!(sort_name("The Beatles").as_deref(), Some("Beatles, The"));
        assert_eq!(sort_name("Them"), None);
        assert_eq!(sort_name("The "), None);
        assert_eq!(artist_of("The Beatles/Abbey Road"), "The Beatles");
    }
}
