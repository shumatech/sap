// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::ffi::OsString;
use std::fs;

use tempfile::TempDir;

use super::*;

/// A themes directory holding `files` as (name, TOML).
fn themes(files: &[(&str, &str)]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        fs::write(dir.path().join(format!("{name}.toml")), text).unwrap();
    }
    dir
}

fn load(dir: &TempDir, name: &str) -> Loaded {
    Theme::load(name, dir.path()).unwrap()
}

#[test]
fn every_builtin_loads_cleanly_and_styles_every_key() {
    let names: Vec<_> = builtin_names().collect();
    assert_eq!(
        names,
        [
            "default",
            "mono",
            "catppuccin-latte",
            "catppuccin-mocha",
            "dracula",
            "everforest-dark",
            "github-light",
            "gruvbox-dark",
            "nord",
            "solarized-dark",
            "solarized-light",
            "tokyo-night"
        ]
    );
    let empty = themes(&[]);
    for name in names {
        let Loaded { theme, warnings } = load(&empty, name);
        assert_eq!(theme.name(), name);
        assert_eq!(warnings, Vec::<String>::new(), "{name}");
        let (_, text) = BUILTINS
            .iter()
            .find(|(builtin, _)| *builtin == name)
            .unwrap();
        let file: ThemeFile = toml::from_str(text).unwrap();
        assert_eq!(file.extends, None, "{name} stands alone");
        for key in StyleKey::ALL {
            assert!(
                file.styles.contains_key(key.name()),
                "{name} doesn't style {}",
                key.name()
            );
        }
        assert_eq!(theme.uses_color(), name != "mono", "{name}");
    }
}

#[test]
fn style_keys_round_trip_their_names() {
    for (index, key) in StyleKey::ALL.iter().enumerate() {
        assert_eq!(*key as usize, index);
        assert_eq!(StyleKey::from_name(key.name()), Some(*key));
    }
    assert_eq!(StyleKey::from_name("player.name"), None);
}

#[test]
fn styles_resolve_palette_names_and_every_color_form() {
    let dir = themes(&[(
        "colors",
        r##"
        [palette]
        accent = "#89b4fa"
        warm   = 208

        [styles]
        "player.title"  = { fg = "accent", bold = true }
        "player.artist" = { fg = "warm", bg = "bright-black" }
        "player.album"  = { fg = 33, bg = "white" }
        "player.label"  = { fg = "default", dim = true, italic = true }
        "player.status" = { fg = "117", underline = true, strikethrough = true }
        "list.selected.blur" = { fg = "red", reverse = false }
        "##,
    )]);
    let Loaded { theme, warnings } = load(&dir, "colors");
    assert_eq!(warnings, Vec::<String>::new());
    assert_eq!(
        theme.style(StyleKey::PlayerTitle),
        Style::new()
            .fg(Color::Rgb(0x89, 0xb4, 0xfa))
            .add_modifier(Modifier::BOLD)
    );
    assert_eq!(
        theme.style(StyleKey::PlayerArtist),
        Style::new().fg(Color::Indexed(208)).bg(Color::DarkGray)
    );
    assert_eq!(
        theme.style(StyleKey::PlayerAlbum),
        Style::new().fg(Color::Indexed(33)).bg(Color::Gray),
        "ANSI white is ratatui's Gray"
    );
    assert_eq!(
        theme.style(StyleKey::PlayerLabel),
        Style::new()
            .fg(Color::Reset)
            .add_modifier(Modifier::DIM | Modifier::ITALIC)
    );
    assert_eq!(
        theme.style(StyleKey::PlayerStatus),
        Style::new()
            .fg(Color::Indexed(117))
            .add_modifier(Modifier::UNDERLINED | Modifier::CROSSED_OUT)
    );
    // `false` takes reverse off whatever the style is drawn over.
    let blur = theme.style(StyleKey::ListSelectedBlur);
    assert_eq!(blur.sub_modifier, Modifier::REVERSED);
    let over_reversed = Style::new().add_modifier(Modifier::REVERSED).patch(blur);
    assert!(!over_reversed.add_modifier.contains(Modifier::REVERSED));
    assert_eq!(
        theme.style(StyleKey::Text),
        Style::new(),
        "an unset style is plain"
    );
}

#[test]
fn extending_overrides_palette_entries_and_whole_styles() {
    let dir = themes(&[(
        "dusk",
        r##"
        name    = "dusk"
        extends = "default"

        [palette]
        accent = "#89b4fa"

        [styles]
        "player.artist" = { fg = "warn" }
        "##,
    )]);
    let Loaded { theme, warnings } = load(&dir, "dusk");
    assert_eq!(warnings, Vec::<String>::new());
    assert_eq!(theme.name(), "dusk");
    let accent = Color::Rgb(0x89, 0xb4, 0xfa);
    // The default theme's styles take the new accent.
    assert_eq!(
        theme.style(StyleKey::PlayerTitle),
        Style::new().fg(accent).add_modifier(Modifier::BOLD)
    );
    assert_eq!(
        theme.style(StyleKey::BorderFocused),
        Style::new().fg(accent)
    );
    // The replaced style loses the default's bold.
    assert_eq!(
        theme.style(StyleKey::PlayerArtist),
        Style::new().fg(Color::Yellow)
    );
    let default = Theme::builtin("default").unwrap();
    assert_eq!(
        theme.style(StyleKey::ListSecondary),
        default.style(StyleKey::ListSecondary)
    );
}

#[test]
fn a_user_theme_wins_over_a_builtin_and_can_extend_it() {
    let dir = themes(&[(
        "nord",
        r#"
        extends = "nord"
        [palette]
        accent = "green"
        "#,
    )]);
    let Loaded { theme, warnings } = load(&dir, "nord");
    assert_eq!(warnings, Vec::<String>::new());
    assert_eq!(
        theme.style(StyleKey::ProgressFilled),
        Style::new().fg(Color::Green)
    );
    let builtin = Theme::builtin("nord").unwrap();
    assert_eq!(
        theme.style(StyleKey::Text),
        builtin.style(StyleKey::Text),
        "the rest is the built-in nord"
    );
}

#[test]
fn themes_can_extend_user_themes() {
    let dir = themes(&[
        ("base", "extends = \"mono\"\n[palette]\naccent = \"red\"\n"),
        (
            "child",
            "extends = \"base\"\n[styles]\n\"player.title\" = { fg = \"accent\" }\n",
        ),
    ]);
    let Loaded { theme, .. } = load(&dir, "child");
    assert_eq!(
        theme.style(StyleKey::PlayerTitle),
        Style::new().fg(Color::Red)
    );
    assert_eq!(
        theme.style(StyleKey::ListSelected),
        Style::new().add_modifier(Modifier::REVERSED),
        "from mono"
    );
}

#[test]
fn unknown_keys_styles_and_colors_are_warnings() {
    let dir = themes(&[(
        "sloppy",
        r##"
        extends = "default"
        colour  = "blue"

        [palette]
        accent = "#12345"

        [styles]
        "player.name" = { fg = "red" }
        "player.title" = { fg = "sky", blink = true }
        "progress.knob" = { fg = 300 }
        "player.label" = { fg = "accent" }
        "##,
    )]);
    let Loaded { theme, warnings } = load(&dir, "sloppy");
    let file = dir.path().join("sloppy.toml");
    let file = file.display();
    assert_eq!(
        warnings,
        [
            format!("{file}: unknown key `colour`"),
            format!("{file}: unknown key `styles.player.title.blink`"),
            format!("{file}: palette \"accent\": unknown color \"#12345\""),
            format!("{file}: unknown style \"player.name\""),
            format!("{file}: style \"player.title\": unknown color \"sky\""),
            format!("{file}: style \"progress.knob\": unknown color 300"),
        ]
    );
    // What could be read still applies, and the default's accent stays.
    assert_eq!(theme.style(StyleKey::PlayerTitle), Style::new());
    assert_eq!(theme.style(StyleKey::ProgressKnob), Style::new());
    assert_eq!(
        theme.style(StyleKey::PlayerLabel),
        Style::new().fg(Color::Cyan)
    );
}

#[test]
fn missing_themes_loops_and_bad_files_are_errors() {
    let dir = themes(&[
        ("a", "extends = \"b\""),
        ("b", "extends = \"a\""),
        ("broken", "[styles\n"),
        ("wrong-type", "extends = 3"),
        ("lost", "extends = \"nowhere\""),
    ]);
    let error = |name| Theme::load(name, dir.path()).unwrap_err();
    assert!(matches!(error("nowhere"), ThemeError::NotFound(name) if name == "nowhere"));
    assert!(matches!(error("lost"), ThemeError::NotFound(name) if name == "nowhere"));
    let ThemeError::Cycle(chain) = error("a") else {
        panic!("not a loop");
    };
    let path = |name: &str| {
        dir.path()
            .join(format!("{name}.toml"))
            .display()
            .to_string()
    };
    assert_eq!(chain, [path("a"), path("b"), "a".to_owned()]);
    let message = error("broken").to_string();
    assert!(
        message.starts_with(&format!("in {}", path("broken"))),
        "{message}"
    );
    assert!(matches!(error("wrong-type"), ThemeError::Parse { .. }));
    assert!(
        matches!(error("../a"), ThemeError::NotFound(_)),
        "names aren't paths"
    );
}

#[test]
fn no_color_means_mono() {
    assert!(no_color(Some(OsString::from("1").as_os_str())));
    assert!(
        !no_color(Some(OsString::new().as_os_str())),
        "empty is unset"
    );
    assert!(!no_color(None));
    let dir = themes(&[]);
    let chosen = Theme::choose("nord", dir.path(), true).unwrap();
    assert_eq!(chosen.theme.name(), "mono");
    assert!(!chosen.theme.uses_color());
    let chosen = Theme::choose("nord", dir.path(), false).unwrap();
    assert_eq!(chosen.theme.name(), "nord");
}

#[test]
fn the_default_theme_is_the_builtin() {
    assert_eq!(Theme::default(), Theme::builtin("default").unwrap());
    assert_eq!(Theme::builtin("nowhere"), None);
}

#[test]
fn icon_sets() {
    assert_eq!(Icons::new(IconSet::default()), Icons::UNICODE);
    assert_eq!(Icons::default(), Icons::UNICODE);
    let ascii = Icons::new(IconSet::Ascii);
    for glyph in [
        ascii.playing,
        ascii.paused,
        ascii.stopped,
        ascii.repeat,
        ascii.scanning,
        ascii.selected,
        ascii.selected_blur,
        ascii.breadcrumb,
    ] {
        assert!(glyph.is_ascii(), "{glyph:?}");
    }
    let nerd = Icons::new(IconSet::Nerd);
    assert_eq!(nerd.playing, "\u{f04b}");
    assert_eq!(nerd.repeat, "\u{f0b6}", "arrows each way, as ⇄");
    assert_eq!(
        nerd.selected,
        Icons::UNICODE.selected,
        "row marks stay Unicode"
    );
}

#[test]
fn color_themes_give_the_bars_and_the_player_their_own_backgrounds() {
    for name in builtin_names() {
        let theme = Theme::builtin(name).unwrap();
        let bg = |key| theme.style(key).bg;
        let (text, bar, panel) = (
            bg(StyleKey::Text),
            bg(StyleKey::Bar),
            bg(StyleKey::PlayerPanel),
        );
        if matches!(name, "default" | "mono") {
            assert_eq!((bar, panel), (None, None), "{name}: the terminal's own");
            continue;
        }
        let (_, file) = BUILTINS
            .iter()
            .find(|(builtin, _)| *builtin == name)
            .unwrap();
        let file: ThemeFile = toml::from_str(file).unwrap();
        assert!(
            file.palette.contains_key("panel"),
            "{name} has a panel color"
        );
        assert!(text.is_some() && bar.is_some() && panel.is_some(), "{name}");
        assert!(
            bar != text && panel != text && panel != bar,
            "{name}: three shades"
        );
        assert_eq!(
            theme.style(StyleKey::Toast).bg,
            None,
            "{name}: toasts on the bar"
        );
    }
}
