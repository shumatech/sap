// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use super::*;

fn parse(text: &str) -> (Config, Vec<String>) {
    Config::parse(text).unwrap()
}

#[test]
fn an_empty_file_is_the_defaults() {
    assert_eq!(parse(""), (Config::default(), vec![]));
}

#[test]
fn defaults_round_trip() {
    let text = toml::to_string(&Config::default()).unwrap();
    assert_eq!(parse(&text), (Config::default(), vec![]));
}

#[test]
fn the_default_file_parses_to_the_defaults() {
    assert_eq!(parse(DEFAULT_FILE), (Config::default(), vec![]));
}

#[test]
fn the_default_file_spells_out_every_key() {
    let written: toml::Table = toml::from_str(DEFAULT_FILE).unwrap();
    let defaults = toml::Table::try_from(Config::default()).unwrap();
    assert_eq!(written, defaults);
}

#[test]
fn some_defaults() {
    let config = Config::default();
    assert_eq!(config.ui.theme, "default");
    assert!(config.ui.mouse);
    assert!(config.ui.media_controls);
    assert_eq!(config.playback.seek_small, Duration::from_secs(10));
    assert_eq!(config.playback.seek_large, Duration::from_secs(60));
    assert_eq!(config.library.ignore_articles, ["The"]);
    assert_eq!(config.library.db_path, PathBuf::new());
    assert_eq!(config.library.art_cache_size.to_string(), "200 MB");
    assert!(config.playlists.upgrade);
    assert!(config.keys.is_empty());
}

#[test]
fn values_are_read() {
    let (config, unknown) = parse(
        r#"
        [ui]
        start = "inline"
        artwork = "iterm2"
        keymap = "vim"
        mouse = false
        media_controls = false
        borders = "minimal"
        inline_help = false
        inline_theme = "nord"

        [player]
        layout = "expanded"

        [playback]
        seek_small = "5s"
        seek_large = "1m 30s"
        resume = "none"

        [library]
        db_path = "~/music.db"
        artists = "track"
        ignore_articles = ["The", "A", "Die"]
        art_cache_size = "1 GiB"
        "#,
    );
    assert_eq!(unknown, Vec::<String>::new());
    assert_eq!(config.ui.start, Start::Inline);
    assert_eq!(config.ui.artwork, Artwork::Iterm2);
    assert_eq!(config.ui.keymap, KeymapPreset::Vim);
    assert!(!config.ui.mouse);
    assert!(!config.ui.media_controls);
    assert_eq!(config.ui.borders, Borders::Minimal);
    assert!(!config.ui.inline_help);
    assert_eq!(config.ui.theme, "default", "unset keys keep their defaults");
    assert!(Config::default().ui.inline_help, "shown by default");
    assert_eq!(config.ui.inline_theme(), Some("nord"));
    assert_eq!(
        Config::default().ui.inline_theme(),
        None,
        "the full screen's"
    );
    assert_eq!(config.player.layout, crate::config::StartLayout::Expanded);
    assert_eq!(config.library.artists, crate::config::StartArtists::Track);
    let defaults = Config::default();
    assert_eq!(defaults.player.layout, crate::config::StartLayout::Last);
    assert_eq!(defaults.library.artists, crate::config::StartArtists::Last);
    assert_eq!(config.playback.seek_small, Duration::from_secs(5));
    assert_eq!(config.playback.seek_large, Duration::from_secs(90));
    assert_eq!(config.playback.resume, Resume::None);
    assert_eq!(config.library.db_path, PathBuf::from("~/music.db"));
    assert_eq!(config.library.ignore_articles, ["The", "A", "Die"]);
    assert_eq!(config.library.art_cache_size, ByteSize(1 << 30));
}

#[test]
fn key_bindings_take_one_key_or_a_list() {
    let (config, _) = parse(
        r#"
        [keys]
        "global.next" = "n"
        "queue.move_up" = ["alt-up", "K"]
        "#,
    );
    assert_eq!(config.keys["global.next"].keys(), ["n"]);
    assert_eq!(config.keys["queue.move_up"].keys(), ["alt-up", "K"]);
}

#[test]
fn unknown_keys_are_warnings_not_errors() {
    let (config, unknown) = parse(
        r#"
        colour = "red"

        [ui]
        theme = "dusk"
        colour = "red"

        [library.extra]
        x = 1

        [future]
        y = 2
        "#,
    );
    assert_eq!(config.ui.theme, "dusk");
    assert_eq!(unknown, ["colour", "future", "library.extra", "ui.colour"]);
}

#[test]
fn bad_values_are_errors_with_the_line() {
    let error = Config::parse("[ui]\nmouse = true\nstart = \"sideways\"\n").unwrap_err();
    let message = error.to_string();
    assert!(message.contains("line 3"), "{message}");
    assert!(message.contains("sideways"), "{message}");

    let error = Config::parse("[playback]\nseek_small = \"soon\"\n").unwrap_err();
    assert!(error.to_string().contains("line 2"), "{error}");
    let error = Config::parse("[library]\nart_cache_size = \"lots\"\n").unwrap_err();
    assert!(
        error.to_string().contains("200 MB"),
        "names the format: {error}"
    );
    assert!(Config::parse("[ui]\nmouse = \"yes\"\n").is_err());
    let error = Config::parse("[ui]\nborders = \"none\"\n").unwrap_err();
    assert!(
        error.to_string().contains("expected `full` or `minimal`"),
        "lists the choices: {error}"
    );
    assert!(Config::parse("[ui\n").is_err());
}

#[test]
fn first_load_writes_the_default_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sap").join("config.toml");
    let loaded = Config::load(&path, true).unwrap();
    assert!(loaded.created);
    assert_eq!(loaded.config, Config::default());
    assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULT_FILE);

    let again = Config::load(&path, true).unwrap();
    assert!(!again.created);
    assert_eq!(again.config, Config::default());
}

#[test]
fn an_existing_file_is_never_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    fs::write(&path, "[ui]\ntheme = \"dusk\"\nshape = 1\n").unwrap();
    let loaded = Config::load(&path, true).unwrap();
    assert!(!loaded.created);
    assert_eq!(loaded.config.ui.theme, "dusk");
    assert_eq!(loaded.unknown_keys, ["ui.shape"]);
    assert!(!write_default(&path).unwrap());
    assert!(fs::read_to_string(&path).unwrap().contains("dusk"));
}

#[test]
fn a_missing_file_is_an_error_unless_created() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("elsewhere.toml");
    let error = Config::load(&path, false).unwrap_err();
    assert!(error.to_string().contains("not found"), "{error}");
    assert!(!path.exists());
}

#[test]
fn load_errors_name_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    fs::write(&path, "[ui]\nstart = 3\n").unwrap();
    let error = format!("{:#}", Config::load(&path, true).unwrap_err());
    assert!(error.contains(&path.display().to_string()), "{error}");
    assert!(error.contains("line 2"), "{error}");
}
