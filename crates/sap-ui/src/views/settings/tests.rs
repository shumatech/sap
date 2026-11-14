// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::fmt::Write as _;

use ratatui::Terminal;
use ratatui::backend::TestBackend;

use super::*;
use crate::keymap::KeyChord;
use crate::mouse::{Mouse, MouseKind};
use crate::snapshot;
use crate::testing::{World, row_cell};

fn setting(
    key: &'static str,
    group: &'static str,
    label: &'static str,
    value: &str,
    applies: Applies,
    sample: Sample,
) -> SettingRow {
    SettingRow {
        key,
        group,
        label,
        value: value.to_owned(),
        default: value.to_owned(),
        description: format!("What {label} does, as the config file says."),
        applies,
        sample,
    }
}

/// Eight settings in four groups.
fn world() -> World {
    let mut world = World::new();
    let now = Applies::Now;
    world.settings = vec![
        setting("ui.theme", "Appearance", "Theme", "nord", now, Sample::None),
        setting(
            "ui.icons",
            "Appearance",
            "Icons",
            "unicode",
            now,
            Sample::Icons,
        ),
        setting(
            "ui.progress_style",
            "Appearance",
            "Progress bars",
            "dots",
            now,
            Sample::Progress,
        ),
        setting(
            "player.layout",
            "Player",
            "Layout",
            "last",
            now,
            Sample::Text("compact now".to_owned()),
        ),
        setting(
            "ui.start",
            "Inline player",
            "Start in",
            "last",
            Applies::NextStart,
            Sample::None,
        ),
        setting(
            "ui.inline_help",
            "Inline player",
            "Help bar",
            "on",
            now,
            Sample::None,
        ),
        setting(
            "library.enter",
            "Library",
            "⏎ in the Library",
            "replace",
            now,
            Sample::None,
        ),
        setting(
            "library.prefer_embedded_art",
            "Library",
            "Prefer embedded art",
            "off",
            Applies::NextRescan,
            Sample::None,
        ),
    ];
    world
}

fn view() -> SettingsView {
    SettingsView::new("~/.config/sap/config.toml".to_owned())
}

fn draw(view: &mut SettingsView, world: &World, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| view.render(frame, frame.area(), &world.ctx()))
        .unwrap();
    snapshot::describe(terminal.backend().buffer())
}

fn act(view: &mut SettingsView, world: &World, actions: &[Action]) {
    for &action in actions {
        view.handle(action, &world.ctx());
    }
}

fn typed(view: &mut SettingsView, world: &World, text: &str) {
    for c in text.chars() {
        assert_eq!(view.key(KeyChord::char(c), &world.ctx()), Handled::Consumed);
    }
}

fn selected(view: &SettingsView, world: &World) -> &'static str {
    view.selected(&world.ctx())
        .map_or("", |setting| setting.key)
}

#[test]
fn snapshot_settings() {
    let mut out = String::new();
    let mut world = world();
    let mut view = view();
    act(
        &mut view,
        &world,
        &[Action::Down, Action::Down, Action::Down, Action::Down],
    );
    let _ = writeln!(out, "full borders, on a next-start setting");
    out.push_str(&draw(&mut view, &world, 96, 18));
    world.ui.borders = Borders::Minimal;
    let _ = writeln!(out, "minimal borders");
    out.push_str(&draw(&mut view, &world, 96, 16));
    world.ui.borders = Borders::Full;
    let _ = writeln!(out, "below 60 columns: no samples, a one-row footer");
    out.push_str(&draw(&mut view, &world, 50, 16));
    let _ = writeln!(out, "too short for the footer");
    out.push_str(&draw(&mut view, &world, 96, 7));
    insta::assert_snapshot!(out);
}

#[test]
fn the_cursor_moves_over_settings_only_and_wraps() {
    let world = world();
    let mut view = view();
    assert_eq!(selected(&view, &world), "ui.theme");
    act(
        &mut view,
        &world,
        &[Action::Down, Action::Down, Action::Down],
    );
    assert_eq!(selected(&view, &world), "player.layout", "past a heading");
    act(
        &mut view,
        &world,
        &[Action::Up, Action::Up, Action::Up, Action::Up],
    );
    assert_eq!(
        selected(&view, &world),
        "library.prefer_embedded_art",
        "wrapped"
    );
    act(&mut view, &world, &[Action::Top]);
    assert_eq!(selected(&view, &world), "ui.theme");
    act(&mut view, &world, &[Action::Bottom]);
    assert_eq!(selected(&view, &world), "library.prefer_embedded_art");

    // A click on a heading takes the setting under it.
    let _ = draw(&mut view, &world, 96, 18);
    let layout = row_cell(&view.list, 3);
    let heading = Position::new(layout.x, layout.y);
    let click = Mouse {
        kind: MouseKind::Press,
        at: heading,
    };
    assert_eq!(view.mouse(click, &world.ctx()), Handled::Consumed);
    assert_eq!(selected(&view, &world), "player.layout");
}

#[test]
fn quick_find_matches_labels_values_and_keys() {
    let world = world();
    let find = |text: &str| {
        let mut view = view();
        act(&mut view, &world, &[Action::QuickFind]);
        assert_eq!(view.context(), KeyContext::QuickFindInput);
        typed(&mut view, &world, text);
        let shown: Vec<&str> = view
            .find
            .matches()
            .unwrap()
            .iter()
            .map(|&row| world.settings[row].key)
            .collect();
        (shown, selected(&view, &world))
    };
    assert_eq!(find("start in"), (vec!["ui.start"], "ui.start"), "a label");
    assert_eq!(find("unicode"), (vec!["ui.icons"], "ui.icons"), "a value");
    assert_eq!(
        find("progress_style"),
        (vec!["ui.progress_style"], "ui.progress_style"),
        "a key"
    );

    // `⏎` keeps the narrowing; `Esc` shows them all, the cursor where it was.
    let mut view = view();
    act(&mut view, &world, &[Action::QuickFind]);
    typed(&mut view, &world, "embedded");
    act(&mut view, &world, &[Action::Submit]);
    assert_eq!(view.context(), KeyContext::Settings);
    let narrowed = draw(&mut view, &world, 96, 10);
    assert!(narrowed.contains("1 of 8"), "{narrowed}");
    assert!(
        !narrowed.contains("Library\n"),
        "no headings while narrowed"
    );
    act(&mut view, &world, &[Action::Back]);
    assert_eq!(selected(&view, &world), "library.prefer_embedded_art");
    assert_eq!(view.find.matches(), None);
}

#[test]
fn nothing_to_show_draws_an_empty_list() {
    let world = World::new();
    let mut view = view();
    let shown = draw(&mut view, &world, 80, 10);
    assert!(shown.contains("0/0"), "{shown}");
    assert_eq!(view.selected(&world.ctx()), None);
    act(&mut view, &world, &[Action::Down, Action::Up]);
}
