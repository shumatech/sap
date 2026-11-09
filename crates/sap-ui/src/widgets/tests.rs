// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::fmt::Write as _;

use crate::keymap::{KeyContext, Keymap, LabelStyle};
use crate::snapshot;
use crate::theme::{Icons, Theme};

use super::*;

fn theme(name: &str) -> Theme {
    Theme::builtin(name).unwrap()
}

const STYLES: [ProgressStyle; 4] = [
    ProgressStyle::Dots,
    ProgressStyle::Line,
    ProgressStyle::Blocks,
    ProgressStyle::Ascii,
];

/// The bar's glyphs alone.
fn glyphs(bar: ProgressBar<'_>, width: u16) -> String {
    let text = snapshot::render(bar, width, 1);
    text.lines().next().unwrap().trim_matches('│').to_owned()
}

#[test]
fn the_knob_moves_one_cell_at_a_time_and_stays_on_the_bar() {
    let theme = Theme::default();
    let bar = |ratio| {
        glyphs(
            ProgressBar::new(ratio, ProgressStyle::Ascii, &theme).knob(true),
            10,
        )
    };
    assert_eq!(bar(0.0), "O---------");
    assert_eq!(bar(0.099), "O---------");
    assert_eq!(bar(0.1), "=O--------");
    assert_eq!(bar(0.5), "=====O----");
    assert_eq!(bar(1.0), "=========O");
    assert_eq!(bar(7.0), "=========O", "clamped");
    assert_eq!(bar(f64::NAN), "O---------");
    let fill = |ratio| glyphs(ProgressBar::new(ratio, ProgressStyle::Ascii, &theme), 10);
    assert_eq!(fill(0.0), "----------");
    assert_eq!(fill(0.38), "====------");
    assert_eq!(fill(1.0), "==========");
    assert_eq!(
        glyphs(
            ProgressBar::new(0.5, ProgressStyle::Dots, &theme).knob(true),
            1
        ),
        "●"
    );
}

#[test]
fn progress_styles() {
    for name in ["default", "mono"] {
        let theme = theme(name);
        let mut out = String::new();
        for style in STYLES {
            for width in [12, 30] {
                for (label, bar) in [
                    ("scan", ProgressBar::new(0.38, style, &theme)),
                    ("playing", ProgressBar::new(0.42, style, &theme).knob(true)),
                    (
                        "paused",
                        ProgressBar::new(0.42, style, &theme)
                            .knob(true)
                            .paused(true),
                    ),
                ] {
                    let _ = writeln!(out, "{style:?} {label} {width}");
                    out.push_str(&snapshot::render(bar, width, 1));
                }
            }
        }
        insta::assert_snapshot!(format!("progress_styles_{name}"), out);
    }
}

const TABS: [Tab<'static>; 4] = [
    Tab {
        key: "1",
        name: "Library",
    },
    Tab {
        key: "2",
        name: "Queue",
    },
    Tab {
        key: "3",
        name: "Playlists",
    },
    Tab {
        key: "4",
        name: "Sources",
    },
];

#[test]
fn tab_bars() {
    let theme = Theme::default();
    let icons = Icons::default();
    let scan = TabStatus::Scan {
        label: "~/Music",
        ratio: Some(0.42),
    };
    let mut out = String::new();
    for (label, active, status, width) in [
        ("scan", 0, scan, 100),
        ("scan, narrower", 0, scan, 70),
        ("scan, short tabs", 0, scan, 60),
        (
            "scan, unknown total",
            1,
            TabStatus::Scan {
                label: "~/Music",
                ratio: None,
            },
            100,
        ),
        (
            "toast",
            1,
            TabStatus::Toast {
                text: "Added 12 tracks to queue",
                error: false,
            },
            100,
        ),
        (
            "error toast",
            3,
            TabStatus::Toast {
                text: "Couldn't decode foo.mp3 — skipped",
                error: true,
            },
            80,
        ),
        ("cramped", 2, scan, 40),
        ("no room for status", 2, scan, 28),
        ("nothing", 0, TabStatus::None, 60),
    ] {
        let _ = writeln!(out, "{label} ({width})");
        let bar = TabBar::new(&TABS, active, &theme, &icons).status(status);
        out.push_str(&snapshot::render(bar, width, 1));
    }
    insta::assert_snapshot!(out);
}

#[test]
fn the_tab_bar_matches_the_mockup() {
    let theme = Theme::default();
    let icons = Icons::default();
    let bar = TabBar::new(&TABS, 0, &theme, &icons).status(TabStatus::Scan {
        label: "~/Music",
        ratio: Some(0.42),
    });
    let text = snapshot::render(bar, 96, 1);
    // DESIGN.md §3.6's first line, as wide as the panes under it.
    assert_eq!(
        text.lines().next().unwrap().trim_matches('│').trim_end(),
        " sap  [1 Library]   2 Queue    3 Playlists    4 Sources            \
         ⟳ ~/Music ━━━━━━········ 42%"
    );
}

/// The help bar's text alone.
fn help_text(context: KeyContext, width: u16) -> String {
    let items = Keymap::defaults().help_bar(context, LabelStyle::Short);
    let theme = Theme::default();
    let text = snapshot::render(HelpBar::new(&items, &theme), width, 1);
    text.lines()
        .next()
        .unwrap()
        .trim_matches('│')
        .trim_end()
        .to_owned()
}

#[test]
fn the_help_bar_drops_the_least_important_items_first() {
    let library = KeyContext::LibraryAlbums;
    assert_eq!(
        help_text(library, 100),
        " ↑↓ move  ←→ pane  ⏎ play  a append  A prepend  i play next  / find  v view  d delete  \
         ? help"
    );
    // `d delete` (1), then `v view` (2), then `A prepend` (3).
    assert_eq!(
        help_text(library, 85),
        " ↑↓ move  ←→ pane  ⏎ play  a append  A prepend  i play next  / find  v view  ? help"
    );
    assert_eq!(
        help_text(library, 70),
        " ↑↓ move  ←→ pane  ⏎ play  a append  i play next  / find  ? help"
    );
    // Narrow: the top three and help.
    assert_eq!(help_text(library, 59), " ↑↓ move  ←→ pane  ⏎ play  ? help");
    assert_eq!(help_text(library, 20), " ↑↓ move  ? help");
    assert_eq!(help_text(library, 8), " ? help", "help always stays");
    assert_eq!(help_text(library, 4), " ? h", "and is cut off last");
    // A tie drops the later item.
    let items = [
        crate::keymap::HelpItem {
            keys: "a".into(),
            label: "one",
            priority: 1,
        },
        crate::keymap::HelpItem {
            keys: "b".into(),
            label: "two",
            priority: 1,
        },
    ];
    let theme = Theme::default();
    let fitting = HelpBar::new(&items, &theme).fitting(7);
    assert_eq!(fitting.len(), 1);
    assert_eq!(fitting[0].label, "one");
}

#[test]
fn help_bars() {
    let keymap = Keymap::defaults();
    let mut out = String::new();
    for name in ["default", "mono"] {
        let theme = theme(name);
        for (context, width) in [
            (KeyContext::Global, 80),
            (KeyContext::Queue, 100),
            (KeyContext::QuickFindInput, 60),
            (KeyContext::Queue, 40),
        ] {
            let items = keymap.help_bar(context, LabelStyle::Short);
            let _ = writeln!(out, "{name} {context:?} ({width})");
            out.push_str(&snapshot::render(HelpBar::new(&items, &theme), width, 1));
        }
    }
    insta::assert_snapshot!(out);
}
