// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use super::*;
use crate::config::{Borders, Config, StartLayout};

fn changes(pairs: &[(&'static str, Value)]) -> Vec<(&'static str, Value)> {
    pairs.to_vec()
}

#[test]
fn only_the_changed_keys_change_and_everything_else_stays_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let before = "\
# mine
[ui]
# The theme I like.
theme   = \"nord\"     # was default
borders = \"full\"
keymap = { not = \"a value sap reads\" }

[player]
time_right = \"remaining\"
";
    fs::write(&path, before).unwrap();
    save_changes(
        &path,
        &changes(&[
            ("ui.borders", Value::from("minimal")),
            ("ui.theme", Value::from("gruvbox-dark")),
        ]),
    )
    .unwrap();
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        before
            .replace("\"nord\"", "\"gruvbox-dark\"")
            .replace("\"full\"", "\"minimal\""),
        "the spacing and the comment after a value kept"
    );
}

#[test]
fn a_missing_key_goes_at_the_end_of_its_table_and_a_missing_table_at_the_end() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    fs::write(
        &path,
        "[ui]\ntheme = \"nord\"\n\n[library]\nenter = \"next\"\n",
    )
    .unwrap();
    save_changes(
        &path,
        &changes(&[
            ("ui.mouse", Value::from(false)),
            ("player.layout", Value::from("expanded")),
        ]),
    )
    .unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert_eq!(
        text,
        "[ui]\ntheme = \"nord\"\nmouse = false\n\n[library]\nenter = \"next\"\n\n[player]\nlayout = \"expanded\"\n"
    );
    let config = Config::load(&path, false).unwrap().config;
    assert!(!config.ui.mouse);
    assert_eq!(config.player.layout, StartLayout::Expanded);
}

#[test]
fn a_gone_file_is_written_from_the_commented_defaults_first() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sap").join("config.toml");
    save_changes(&path, &changes(&[("ui.borders", Value::from("minimal"))])).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert_eq!(
        text,
        DEFAULT_FILE.replace("borders = \"full\"", "borders = \"minimal\"")
    );
    let config = Config::load(&path, false).unwrap().config;
    assert_eq!(
        config,
        Config {
            ui: crate::config::Ui {
                borders: Borders::Minimal,
                ..Config::default().ui
            },
            ..Config::default()
        }
    );
    assert!(
        fs::read_dir(path.parent().unwrap())
            .unwrap()
            .all(|entry| !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".tmp")),
        "no temporary file left"
    );
}

#[test]
fn a_file_that_does_not_parse_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let broken = "[ui]\ntheme = \"nord\"\nborders \"full\"\n";
    fs::write(&path, broken).unwrap();
    let error =
        save_changes(&path, &changes(&[("ui.borders", Value::from("minimal"))])).unwrap_err();
    let shown = error.to_string();
    assert!(shown.starts_with("config.toml line 3: "), "{shown}");
    assert_eq!(fs::read_to_string(&path).unwrap(), broken);

    fs::write(&path, "ui = 3\n").unwrap();
    let error =
        save_changes(&path, &changes(&[("ui.borders", Value::from("minimal"))])).unwrap_err();
    assert_eq!(error.to_string(), "config.toml: [ui] isn't a table");
}
