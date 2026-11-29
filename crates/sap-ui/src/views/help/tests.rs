// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::fmt::Write as _;

use ratatui::Terminal;
use ratatui::backend::TestBackend;

use super::*;
use crate::keymap::parse_sequence;
use crate::snapshot;
use crate::testing::World;

/// Types `text` into the search.
fn search(overlay: &mut HelpOverlay, world: &World, text: &str) {
    for c in text.chars() {
        overlay.key(KeyChord::char(c), &world.ctx());
    }
}

fn draw(overlay: &mut HelpOverlay, world: &World, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| overlay.render(frame, frame.area(), &world.ctx()))
        .unwrap();
    snapshot::describe(terminal.backend().buffer())
}

fn abouts(overlay: &HelpOverlay) -> Vec<&'static str> {
    overlay
        .matches
        .iter()
        .map(|&(group, row)| overlay.groups[group].rows[row].about)
        .collect()
}

#[test]
fn snapshot_help_overlays() {
    let world = World::new();
    let mut out = String::new();
    let mut overlay = HelpOverlay::new(KeyContext::Queue, &world.ctx());
    let _ = writeln!(out, "the queue's keys, then the lists' and the global ones");
    out.push_str(&draw(&mut overlay, &world, 80, 20));
    search(&mut overlay, &world, "sel");
    let _ = writeln!(out, "searching");
    out.push_str(&draw(&mut overlay, &world, 80, 14));
    search(&mut overlay, &world, "zzz");
    let _ = writeln!(out, "nothing matches");
    out.push_str(&draw(&mut overlay, &world, 80, 11));
    insta::assert_snapshot!(out);
}

#[test]
fn every_word_of_the_search_must_match_keys_or_what_they_do() {
    let world = World::new();
    let mut overlay = HelpOverlay::new(KeyContext::Queue, &world.ctx());
    let all = overlay.matches.len();
    assert!(
        all > 20,
        "the queue's, the lists' and the global keys: {all}"
    );
    search(&mut overlay, &world, "SELECT all");
    assert_eq!(abouts(&overlay), ["Select all"]);
    overlay.search.clear();
    overlay.narrow();
    // Keys match too.
    search(&mut overlay, &world, "ctrl-r");
    assert_eq!(abouts(&overlay), ["Repeat: off → all → one"]);
}

#[test]
fn the_cursor_wraps_and_enter_runs_what_it_is_on() {
    let world = World::new();
    let ctx = world.ctx();
    let mut overlay = HelpOverlay::new(KeyContext::Queue, &ctx);
    search(&mut overlay, &world, "volume");
    assert_eq!(abouts(&overlay), ["Volume up", "Volume down"]);
    assert_eq!(overlay.highlighted(), Some(Action::VolumeUp));
    overlay.handle(Action::Up, &ctx);
    assert_eq!(
        overlay.highlighted(),
        Some(Action::VolumeDown),
        "up from the first"
    );
    overlay.handle(Action::Down, &ctx);
    assert_eq!(
        overlay.highlighted(),
        Some(Action::VolumeUp),
        "down from the last"
    );
    assert_eq!(overlay.take_outcome(), None);
    overlay.handle(Action::Submit, &ctx);
    assert_eq!(
        overlay.take_outcome(),
        Some(HelpOutcome::Run(Action::VolumeUp))
    );

    // With nothing matching, Enter does nothing; Esc closes.
    search(&mut overlay, &world, "zzz");
    overlay.handle(Action::Submit, &ctx);
    assert_eq!(overlay.take_outcome(), None);
    overlay.handle(Action::Back, &ctx);
    assert_eq!(overlay.take_outcome(), Some(HelpOutcome::Closed));
}

#[test]
fn editing_keys_edit_the_search() {
    let world = World::new();
    let ctx = world.ctx();
    let mut overlay = HelpOverlay::new(KeyContext::Library, &ctx);
    search(&mut overlay, &world, "next track");
    assert_eq!(abouts(&overlay), ["Next track"]);
    let clear = parse_sequence("ctrl-u").unwrap()[0];
    let crate::keymap::Lookup::Action(action) =
        ctx.keymap
            .lookup(KeyContext::HelpOverlay, &mut Vec::new(), clear)
    else {
        panic!("ctrl-u is bound in the search");
    };
    assert_eq!(overlay.handle(action, &ctx), Handled::Consumed);
    assert_eq!(overlay.search.value(), "");
    // An action that isn't an edit is left for the global keys.
    assert_eq!(overlay.handle(Action::CycleRepeat, &ctx), Handled::Ignored);
    assert_eq!(overlay.under(), KeyContext::Library);
}

/// `help.key`'s color is often the selection's background, so on the cursor's row the keys take
/// the row's colors.
#[test]
fn the_cursor_rows_keys_show_in_every_theme() {
    for name in crate::theme::builtin_names() {
        let mut world = World::new();
        world.theme = crate::theme::Theme::builtin(name).unwrap();
        let mut overlay = HelpOverlay::new(KeyContext::Queue, &world.ctx());
        let mut terminal = Terminal::new(TestBackend::new(60, 12)).unwrap();
        terminal
            .draw(|frame| overlay.render(frame, frame.area(), &world.ctx()))
            .unwrap();
        let buf = terminal.backend().buffer();
        let area = buf.area;
        let (x, row) = (0..area.height)
            .flat_map(|y| (0..area.width).map(move |x| (x, y)))
            .find(|&at| buf[at].symbol() == "▌")
            .expect("a cursor row");
        let selected = world.theme.style(StyleKey::ListSelected);
        // The first key's cell, after the gutter's margin.
        let key = &buf[(x + 4, row)];
        assert_ne!(key.symbol(), " ", "{name}");
        assert!(key.modifier.contains(Modifier::BOLD), "{name}");
        if let Some(bg) = selected.bg {
            assert_eq!(key.bg, bg, "{name}");
            assert_ne!(
                key.fg, bg,
                "{name}: the key's text is the background's color"
            );
        }
        assert_eq!(
            key.fg,
            selected.fg.unwrap_or(ratatui::style::Color::Reset),
            "{name}"
        );
    }
}

#[test]
fn ctrl_t_is_listed_only_with_a_command_set() {
    let mut world = World::new();
    let listed = |world: &World, context| {
        HelpOverlay::new(context, &world.ctx())
            .groups
            .iter()
            .flat_map(|group| &group.rows)
            .any(|row| row.action == Action::RunCommand)
    };
    assert!(!listed(&world, KeyContext::TagForm));
    assert!(!listed(&world, KeyContext::RenameArtist));
    world.album_command = "rsgain custom -a -s i \"$@\"".to_owned();
    assert!(listed(&world, KeyContext::TagForm));
    assert!(listed(&world, KeyContext::RenameArtist));
    assert!(!listed(&world, KeyContext::Prompt), "not in other prompts");
}
