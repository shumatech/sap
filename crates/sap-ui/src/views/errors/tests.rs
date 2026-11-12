// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use ratatui::Terminal;
use ratatui::backend::TestBackend;

use super::*;
use crate::snapshot;
use crate::testing::World;

/// A world with errors reported 5 minutes ago and just now.
fn world() -> World {
    let mut world = World::new();
    world.toasts.error(
        "The scan of NAS stopped: /mnt/nas has no audio files now, so its 4102 tracks were kept \
         (is it mounted?)",
    );
    world
        .toasts
        .tick(Instant::now(), world.wall - Duration::from_mins(5));
    world
        .toasts
        .error("Couldn't play Black Dog — skipped (unsupported codec)");
    world
}

fn draw(view: &mut ErrorsView, world: &World, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| view.render(frame, frame.area(), &world.ctx()))
        .unwrap();
    snapshot::describe(terminal.backend().buffer())
}

#[test]
fn snapshot_error_views() {
    let mut out = String::new();
    let _ = writeln!(out, "none");
    out.push_str(&draw(&mut ErrorsView::new(), &World::new(), 60, 6));
    let world = world();
    let _ = writeln!(out, "newest first, long ones wrapped");
    out.push_str(&draw(&mut ErrorsView::new(), &world, 60, 12));
    let _ = writeln!(out, "too many to show: more below");
    let mut view = ErrorsView::new();
    out.push_str(&draw(&mut view, &world, 60, 8));
    let _ = writeln!(out, "scrolled to the end");
    view.handle(Action::Bottom, &world.ctx());
    out.push_str(&draw(&mut view, &world, 60, 8));
    insta::assert_snapshot!(out);
}

#[test]
fn scrolling_stays_inside_the_text() {
    let world = world();
    let mut view = ErrorsView::new();
    // 6 rows: the keys, and 3 of the 8 lines of text.
    draw(&mut view, &world, 60, 8);
    let ctx = world.ctx();
    let mut scroll = |action| {
        view.handle(action, &ctx);
        view.scroll
    };
    assert_eq!(scroll(Action::Up), 0);
    assert_eq!(scroll(Action::Down), 1);
    assert_eq!(scroll(Action::PageDown), 4);
    assert_eq!(scroll(Action::PageDown), 5, "the last line at the bottom");
    assert_eq!(scroll(Action::Down), 5);
    assert_eq!(scroll(Action::PageUp), 2);
    assert_eq!(scroll(Action::Top), 0);
    assert_eq!(scroll(Action::Bottom), 5);
}

#[test]
fn esc_or_bang_closes_it_and_global_keys_pass_through() {
    let world = world();
    let ctx = world.ctx();
    for close in [Action::Back, Action::ShowErrors] {
        let mut view = ErrorsView::new();
        assert!(!view.is_closed());
        assert_eq!(view.handle(close, &ctx), Handled::Consumed);
        assert!(view.is_closed());
    }
    let mut view = ErrorsView::new();
    assert_eq!(view.handle(Action::PlayPause, &ctx), Handled::Ignored);
    assert_eq!(view.handle(Action::QuickFind, &ctx), Handled::Ignored);
    assert!(!view.is_closed());
    assert_eq!(view.context(), KeyContext::Errors);
}
