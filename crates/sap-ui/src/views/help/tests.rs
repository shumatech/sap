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
    out.push_str(&draw(&mut overlay, &world, 80, 18));
    search(&mut overlay, &world, "sel");
    let _ = writeln!(out, "searching");
    out.push_str(&draw(&mut overlay, &world, 80, 12));
    search(&mut overlay, &world, "zzz");
    let _ = writeln!(out, "nothing matches");
    out.push_str(&draw(&mut overlay, &world, 80, 9));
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
