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
        kind: if value == "on" || value == "off" {
            SettingKind::Toggle
        } else {
            SettingKind::Choice
        },
        unsaved: false,
        note: None,
        choices: Vec::new(),
        hint: None,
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

#[test]
fn edit_keys_ask_for_changes_to_the_setting_under_the_cursor() {
    let mut world = world();
    world.settings[0].kind = SettingKind::Fixed;
    let mut view = view();
    let press = |view: &mut SettingsView, world: &World, action| view.handle(action, &world.ctx());
    let edit = |edit| Handled::Intent(Intent::Setting(edit));
    // The theme can't change here: nothing but undo.
    assert_eq!(
        press(&mut view, &world, Action::NextValue),
        Handled::Consumed
    );
    assert_eq!(
        press(&mut view, &world, Action::Undo),
        edit(SettingEdit::Undo)
    );
    // A choice: the arrows and `r`; `⏎` does nothing yet.
    act(&mut view, &world, &[Action::Down, Action::Down]);
    let key = "ui.progress_style";
    assert_eq!(
        press(&mut view, &world, Action::NextValue),
        edit(SettingEdit::Next(key))
    );
    assert_eq!(
        press(&mut view, &world, Action::PreviousValue),
        edit(SettingEdit::Previous(key))
    );
    assert_eq!(
        press(&mut view, &world, Action::ResetSetting),
        edit(SettingEdit::Reset(key))
    );
    assert_eq!(
        press(&mut view, &world, Action::Activate),
        Handled::Consumed
    );
    // An on/off: `⏎` flips it.
    act(
        &mut view,
        &world,
        &[Action::Down, Action::Down, Action::Down],
    );
    assert_eq!(
        press(&mut view, &world, Action::Activate),
        edit(SettingEdit::Next("ui.inline_help"))
    );

    // Held changes: `●`, and the count in the tab bar.
    assert_eq!(view.status(&world.ctx()), None);
    world.settings[1].unsaved = true;
    world.settings[4].unsaved = true;
    assert_eq!(view.status(&world.ctx()).as_deref(), Some("2 unsaved"));
    let shown = draw(&mut view, &world, 96, 18);
    assert!(
        shown.contains("unicode    ▶ ‖ ■ ⇄") && shown.contains("● ┃"),
        "{shown}"
    );
    let start = shown
        .lines()
        .find(|line| line.contains("Start in"))
        .unwrap();
    assert!(
        start.ends_with("● ┃│"),
        "a held change waiting for the next start shows as held: {start}"
    );
}

#[test]
fn enter_on_a_choice_opens_the_chooser_which_tries_keeps_and_cancels() {
    let mut world = world();
    world.settings[0].choices = ["default", "mono", "nord", "dusk"]
        .iter()
        .map(|&value| Choice {
            value: value.to_owned(),
            detail: (value == "dusk").then(|| "~/.config/sap/themes".to_owned()),
        })
        .collect();
    let mut view = view();
    let press = |view: &mut SettingsView, world: &World, action| view.handle(action, &world.ctx());
    let edit = |edit| Handled::Intent(Intent::Setting(edit));
    assert_eq!(
        press(&mut view, &world, Action::Activate),
        Handled::Consumed
    );
    assert!(view.choosing());
    assert_eq!(view.context(), KeyContext::SettingsChooser);
    let shown = draw(&mut view, &world, 60, 16);
    insta::assert_snapshot!(shown);

    // The cursor starts on the value, `nord`; each move tries the value it reaches.
    assert_eq!(
        press(&mut view, &world, Action::Down),
        edit(SettingEdit::Try("ui.theme", "dusk".to_owned()))
    );
    assert_eq!(
        press(&mut view, &world, Action::Down),
        edit(SettingEdit::Try("ui.theme", "default".to_owned())),
        "wrapping"
    );
    assert_eq!(
        press(&mut view, &world, Action::Back),
        edit(SettingEdit::Try("ui.theme", "nord".to_owned())),
        "Esc puts the value from before back"
    );
    assert!(!view.choosing());

    press(&mut view, &world, Action::Activate);
    press(&mut view, &world, Action::Up);
    assert_eq!(
        press(&mut view, &world, Action::Activate),
        edit(SettingEdit::Keep("ui.theme", "nord".to_owned())),
        "kept, as one change from the value before"
    );
    assert!(!view.choosing());
    assert_eq!(
        press(&mut view, &world, Action::PlayPause),
        Handled::Ignored,
        "global keys pass"
    );

    // An on/off has no chooser: `⏎` flips it.
    act(
        &mut view,
        &world,
        &[
            Action::Down,
            Action::Down,
            Action::Down,
            Action::Down,
            Action::Down,
        ],
    );
    assert_eq!(
        press(&mut view, &world, Action::Activate),
        edit(SettingEdit::Next("ui.inline_help"))
    );
    assert!(!view.choosing());
}

#[test]
fn enter_on_a_duration_types_one_and_says_why_one_is_refused() {
    let mut world = world();
    world.settings[1] = SettingRow {
        kind: SettingKind::Duration,
        ..setting(
            "playback.seek_small",
            "Playback",
            "Seek step",
            "10s",
            Applies::Now,
            Sample::None,
        )
    };
    let mut view = view();
    act(&mut view, &world, &[Action::Down]);
    assert_eq!(
        view.handle(Action::NextValue, &world.ctx()),
        Handled::Intent(Intent::Setting(SettingEdit::Next("playback.seek_small")))
    );
    assert_eq!(
        view.handle(Action::Activate, &world.ctx()),
        Handled::Consumed
    );
    assert_eq!(view.context(), KeyContext::Prompt);
    let shown = draw(&mut view, &world, 80, 18);
    assert!(shown.contains("Like 5s, 1m or 1m 30s"), "{shown}");

    view.handle(Action::ClearLine, &world.ctx());
    typed(&mut view, &world, "soon");
    assert_eq!(view.handle(Action::Submit, &world.ctx()), Handled::Consumed);
    let shown = draw(&mut view, &world, 80, 18);
    assert!(shown.contains("Not a duration: "), "{shown}");
    assert_eq!(view.context(), KeyContext::Prompt, "still open");

    view.handle(Action::ClearLine, &world.ctx());
    typed(&mut view, &world, "90s");
    assert!(
        !draw(&mut view, &world, 80, 18).contains("Not a duration"),
        "gone once edited"
    );
    assert_eq!(
        view.handle(Action::Submit, &world.ctx()),
        Handled::Intent(Intent::Setting(SettingEdit::Set(
            "playback.seek_small",
            "1m 30s".to_owned()
        ))),
        "as the file spells it"
    );
    assert_eq!(view.context(), KeyContext::Settings);

    view.handle(Action::Activate, &world.ctx());
    assert_eq!(view.handle(Action::Back, &world.ctx()), Handled::Consumed);
    assert_eq!(view.context(), KeyContext::Settings, "Esc closes it");
}

/// The Library group with a track command after the last setting, `value` its command.
fn with_command(value: &str) -> World {
    let mut world = world();
    world.settings.push(SettingRow {
        kind: SettingKind::Text,
        hint: Some("e.g. tag \"$path\" · $path $dirname"),
        default: String::new(),
        ..setting(
            "library.track_command",
            "Library",
            "Track command",
            value,
            Applies::Now,
            Sample::None,
        )
    });
    world
}

#[test]
fn a_text_shows_none_or_is_cut_to_fit_and_its_hint_is_in_the_footer() {
    let mut out = String::new();
    let mut view = view();
    act(&mut view, &with_command(""), &[Action::Bottom]);
    let _ = writeln!(out, "no command: none, and the hint above the details");
    out.push_str(&draw(&mut view, &with_command(""), 70, 16));
    let long =
        "rsgain custom --album --tagmode=i --clip-mode=p --true-peak \"$@\" && notify-send done";
    let _ = writeln!(
        out,
        "a long command, cut; the samples don't move over for it"
    );
    out.push_str(&draw(&mut view, &with_command(long), 70, 16));
    let _ = writeln!(out, "below 60 columns: the description only");
    out.push_str(&draw(&mut view, &with_command(long), 50, 12));
    insta::assert_snapshot!(out);
}

#[test]
fn enter_on_a_text_types_it_and_the_arrows_do_nothing() {
    let world = with_command("tag \"$path\"");
    let mut view = view();
    act(&mut view, &world, &[Action::Bottom]);
    for action in [Action::NextValue, Action::PreviousValue] {
        assert_eq!(view.handle(action, &world.ctx()), Handled::Consumed);
    }
    assert_eq!(
        view.handle(Action::ResetSetting, &world.ctx()),
        Handled::Intent(Intent::Setting(SettingEdit::Reset("library.track_command"))),
        "r empties it"
    );
    assert_eq!(
        view.handle(Action::Activate, &world.ctx()),
        Handled::Consumed
    );
    assert_eq!(view.context(), KeyContext::Prompt);
    let shown = draw(&mut view, &world, 80, 18);
    assert!(
        shown.contains("Command ▏tag \"$path\"") && shown.contains("e.g. tag \"$path\" · $path"),
        "holding the command, the hint under it: {shown}"
    );
    typed(&mut view, &world, " && true");
    assert_eq!(
        view.handle(Action::Submit, &world.ctx()),
        Handled::Intent(Intent::Setting(SettingEdit::Set(
            "library.track_command",
            "tag \"$path\" && true".to_owned()
        ))),
        "taken as typed"
    );
    assert_eq!(view.context(), KeyContext::Settings);
}
