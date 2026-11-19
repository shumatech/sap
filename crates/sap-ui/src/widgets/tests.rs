// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::fmt::Write as _;

use ratatui::layout::{Constraint, Position, Rect};

use crate::keymap::{Action, KeyContext, Keymap, LabelStyle};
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
        ("nothing, too narrow for the names", 2, TabStatus::None, 40),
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
        " sap  [1 Library]  2 Queue   3 Playlists   4 Sources               \
         ↻ ~/Music ━━━━━━········ 42%"
    );
}

#[test]
fn clicks_find_the_tab_drawn_there() {
    let theme = Theme::default();
    let icons = Icons::default();
    let area = Rect::new(0, 0, 96, 1);
    // ` sap  [1 Library]  2 Queue   3 Playlists   4 Sources`
    let bar = TabBar::new(&TABS, 0, &theme, &icons);
    assert_eq!(
        bar.tab_areas(area),
        vec![
            (Rect::new(6, 0, 11, 1), 0),
            (Rect::new(18, 0, 9, 1), 1),
            (Rect::new(28, 0, 13, 1), 2),
            (Rect::new(42, 0, 11, 1), 3),
        ]
    );
    // Just the keys, when the names don't fit with the status.
    let bar = TabBar::new(&TABS, 1, &theme, &icons).status(TabStatus::Text("a long status here"));
    let areas = bar.tab_areas(Rect::new(0, 0, 40, 1));
    assert_eq!(
        areas.iter().map(|(rect, _)| rect.width).collect::<Vec<_>>(),
        [3, 9, 3, 3]
    );
    // Cut at the edge, keys only: ` sap  [1 Library]  2   3`; no tabs past it.
    let areas = TabBar::new(&TABS, 0, &theme, &icons).tab_areas(Rect::new(0, 0, 23, 1));
    assert_eq!(
        areas,
        vec![
            (Rect::new(6, 0, 11, 1), 0),
            (Rect::new(18, 0, 3, 1), 1),
            (Rect::new(22, 0, 1, 1), 2)
        ]
    );
    // The picker's breadcrumb is no tab.
    let bar = TabBar::new(&TABS, 3, &theme, &icons).breadcrumb(Some("Add source"));
    assert_eq!(bar.tab_areas(area), Vec::new());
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
        help_text(library, 104),
        " ⏎ play  a append  A prepend  i play next  Tab filter  / find  w save  e edit  c reveal  \
         v view  ? help"
    );
    // `c reveal` (1) goes first, then `v view` and `e edit` (2, the later first), `w save` (3),
    // and `/ find` (4).
    assert_eq!(
        help_text(library, 96),
        " ⏎ play  a append  A prepend  i play next  Tab filter  / find  w save  e edit  v view  \
         ? help"
    );
    assert_eq!(
        help_text(library, 88),
        " ⏎ play  a append  A prepend  i play next  Tab filter  / find  w save  e edit  ? help"
    );
    assert_eq!(
        help_text(library, 80),
        " ⏎ play  a append  A prepend  i play next  Tab filter  / find  w save  ? help"
    );
    assert_eq!(
        help_text(library, 70),
        " ⏎ play  a append  A prepend  i play next  Tab filter  / find  ? help"
    );
    assert_eq!(
        help_text(library, 68),
        " ⏎ play  a append  A prepend  i play next  Tab filter  ? help"
    );
    // Narrow: the top three and help.
    assert_eq!(
        help_text(library, 59),
        " ⏎ play  a append  Tab filter  ? help"
    );
    assert_eq!(help_text(library, 20), " ⏎ play  ? help");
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

/// Presses each key in `keys` (config text, space-separated) in `field`.
fn type_keys(field: &mut TextField, keys: &str) -> Vec<Edit> {
    crate::keymap::parse_sequence(keys)
        .unwrap()
        .into_iter()
        .map(|chord| field.handle(chord))
        .collect()
}

/// The field's text with `|` at the cursor.
fn with_cursor(field: &TextField) -> String {
    let column = field.cursor_column();
    let mut text = String::new();
    let mut at = 0;
    let mut placed = false;
    for grapheme in unicode_segmentation::UnicodeSegmentation::graphemes(field.value(), true) {
        if at == column && !placed {
            text.push('|');
            placed = true;
        }
        text.push_str(grapheme);
        at += sap_core::text::width(grapheme);
    }
    if !placed {
        text.push('|');
    }
    text
}

#[test]
fn text_fields_edit_with_the_usual_keys() {
    let mut field = TextField::new();
    let edits = type_keys(&mut field, "g e n r e = r o c k");
    assert!(edits.iter().all(|edit| *edit == Edit::Changed));
    assert_eq!(with_cursor(&field), "genre=rock|");
    assert_eq!(type_keys(&mut field, "space y e a r"), [Edit::Changed; 5]);
    assert_eq!(with_cursor(&field), "genre=rock year|");
    assert_eq!(type_keys(&mut field, "ctrl-left"), [Edit::Moved]);
    assert_eq!(with_cursor(&field), "genre=rock |year");
    // Word moves stop at punctuation.
    type_keys(&mut field, "alt-left");
    assert_eq!(with_cursor(&field), "genre=|rock year");
    type_keys(&mut field, "left left");
    assert_eq!(with_cursor(&field), "genr|e=rock year");
    type_keys(&mut field, "backspace");
    assert_eq!(with_cursor(&field), "gen|e=rock year");
    type_keys(&mut field, "delete");
    assert_eq!(with_cursor(&field), "gen|=rock year");
    type_keys(&mut field, "home");
    assert_eq!(with_cursor(&field), "|gen=rock year");
    assert_eq!(
        type_keys(&mut field, "backspace left"),
        [Edit::Unchanged; 2]
    );
    type_keys(&mut field, "end");
    assert_eq!(with_cursor(&field), "gen=rock year|");
    type_keys(&mut field, "ctrl-a alt-f");
    assert_eq!(with_cursor(&field), "gen=|rock year", "to the next word");
    type_keys(&mut field, "ctrl-e alt-b ctrl-k");
    assert_eq!(with_cursor(&field), "gen=rock |");
    type_keys(&mut field, "ctrl-y");
    assert_eq!(with_cursor(&field), "gen=rock year|", "put back");
    type_keys(&mut field, "alt-backspace");
    assert_eq!(with_cursor(&field), "gen=rock |");
    type_keys(&mut field, "home alt-d");
    assert_eq!(with_cursor(&field), "|rock ", "up to the next word");

    // Keys that aren't editing keys do nothing.
    assert_eq!(
        type_keys(&mut field, "enter esc up tab ctrl-r f5"),
        [Edit::Unchanged; 6]
    );
    assert_eq!(field.value(), "rock ");
}

#[test]
fn text_fields_take_the_keymaps_actions_and_pastes() {
    // Ctrl-W takes a whole term, and the spaces before the cursor with it.
    let mut field = TextField::with_value("artist=yes year>1970");
    assert_eq!(field.apply(Action::DeleteWord), Edit::Changed);
    assert_eq!(field.value(), "artist=yes ");
    field.set_value("a b  ");
    field.apply(Action::DeleteWord);
    assert_eq!(field.value(), "a ");
    field.set_value("one 日本e\u{301} two");
    type_keys(&mut field, "alt-left left");
    field.apply(Action::DeleteWord);
    assert_eq!(with_cursor(&field), "one | two");
    field.set_value("artist=yes year>1970");
    assert_eq!(field.apply(Action::Next), Edit::Unchanged);
    assert_eq!(field.apply(Action::ClearLine), Edit::Changed);
    assert_eq!(field.value(), "");
    assert_eq!(field.apply(Action::ClearLine), Edit::Unchanged);
    assert_eq!(field.paste("pink\nfloyd\t\u{7}!"), Edit::Changed);
    assert_eq!(field.value(), "pink floyd !");
    assert_eq!(field.paste(""), Edit::Unchanged);
    field.set_value("new");
    assert_eq!(with_cursor(&field), "new|");
    field.clear();
    assert_eq!(field.value(), "");
}

#[test]
fn text_fields_step_over_whole_characters() {
    // Wide, combining and joined characters each move and delete as one.
    let mut field = TextField::with_value("日本e\u{301}👩‍👩‍👧x");
    assert_eq!(field.cursor_column(), 2 + 2 + 1 + 2 + 1);
    type_keys(&mut field, "left left");
    assert_eq!(with_cursor(&field), "日本e\u{301}|👩‍👩‍👧x");
    type_keys(&mut field, "backspace");
    assert_eq!(with_cursor(&field), "日本|👩‍👩‍👧x");
    type_keys(&mut field, "delete");
    assert_eq!(with_cursor(&field), "日本|x");
    type_keys(&mut field, "left backspace");
    assert_eq!(with_cursor(&field), "|本x");
}

#[test]
fn text_fields_scroll_to_keep_the_cursor_in_view() {
    let theme = Theme::default();
    let mut out = String::new();
    let area = Rect::new(0, 0, 10, 1);
    let mut cases = vec![
        ("empty, placeholder", TextField::new()),
        ("fits", TextField::with_value("short")),
        (
            "scrolled to the end",
            TextField::with_value("genre=rock year>=1970"),
        ),
        (
            "wide characters",
            TextField::with_value("日本語のアルバム名"),
        ),
    ];
    let mut start = TextField::with_value("genre=rock year>=1970");
    type_keys(&mut start, "home right right");
    cases.push(("back at the start", start));
    for (label, field) in &cases {
        let cursor = field.cursor_position(area);
        let _ = writeln!(out, "{label}: cursor at {}", cursor.x);
        out.push_str(&snapshot::render(
            field.widget(&theme, "type a filter"),
            10,
            1,
        ));
    }
    insta::assert_snapshot!(out);
    // The cursor always lands inside the field.
    for (_, field) in &cases {
        assert!(field.cursor_position(area).x < area.right());
    }
    assert_eq!(
        TextField::with_value("x").cursor_position(Rect::new(5, 2, 10, 1)),
        Position::new(6, 2)
    );
}

#[test]
fn a_text_fields_marked_span_takes_the_style() {
    let theme = Theme::default();
    let field = TextField::with_value("a yeer>1 b");
    let marked =
        ratatui::style::Style::default().add_modifier(ratatui::style::Modifier::UNDERLINED);
    let mut buf = ratatui::buffer::Buffer::empty(Rect::new(0, 0, 12, 1));
    ratatui::widgets::Widget::render(
        field.widget(&theme, "").marked(2..6, marked),
        buf.area,
        &mut buf,
    );
    let underlined: String = (0..12)
        .filter(|&x| {
            buf[(x, 0)]
                .modifier
                .contains(ratatui::style::Modifier::UNDERLINED)
        })
        .map(|x| buf[(x, 0)].symbol().to_owned())
        .collect();
    assert_eq!(underlined, "yeer");
}

/// The Library's three panes, `focus` focused, with statuses.
fn library_panes(focus: usize) -> Vec<Pane<'static>> {
    [
        ("Artists", "196/318"),
        ("Albums", "8/15"),
        ("Tracks", "5 tracks"),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, (title, status))| Pane::new(title).status(status).focused(index == focus))
    .collect()
}

#[test]
fn pane_frames_give_their_panes_what_the_borders_leave() {
    let theme = Theme::default();
    let area = Rect::new(0, 0, 62, 10);
    let full = PaneFrame::new(library_panes(1), Borders::Full, &theme);
    assert_eq!(
        full.inner(area),
        [
            Rect::new(1, 1, 19, 8),
            Rect::new(22, 1, 18, 8),
            Rect::new(42, 1, 19, 8)
        ],
        "two rows and two columns each"
    );
    let minimal = PaneFrame::new(library_panes(1), Borders::Minimal, &theme);
    assert_eq!(
        minimal.inner(area),
        [
            Rect::new(0, 1, 20, 9),
            Rect::new(21, 1, 20, 9),
            Rect::new(42, 1, 20, 9)
        ],
        "a header row each, and a column between neighbours"
    );
    let one = PaneFrame::new(vec![Pane::new("Queue")], Borders::Minimal, &theme);
    assert_eq!(one.inner(area), [Rect::new(0, 1, 62, 9)]);
    assert_eq!(
        one.inner(Rect::new(0, 0, 10, 0)),
        [Rect::new(0, 0, 10, 0)],
        "no room for a header"
    );
}

#[test]
fn pane_frames() {
    let theme = Theme::default();
    let mut out = String::new();
    for borders in [Borders::Full, Borders::Minimal] {
        for focus in 0..3 {
            let frame = PaneFrame::new(library_panes(focus), borders, &theme);
            let _ = writeln!(out, "{borders:?}, pane {focus} focused");
            out.push_str(&snapshot::render(&frame, 62, 4));
        }
        let _ = writeln!(out, "{borders:?}, one pane");
        let queue = vec![Pane::new("Queue").status("12 tracks · 52:10").focused(true)];
        out.push_str(&snapshot::render(
            &PaneFrame::new(queue, borders, &theme),
            40,
            3,
        ));
        let _ = writeln!(out, "{borders:?}, two panes of set widths");
        let two = vec![
            Pane::new("Playlists")
                .width(Constraint::Length(16))
                .focused(true),
            Pane::new("Tracks").status("3 tracks"),
        ];
        out.push_str(&snapshot::render(
            &PaneFrame::new(two, borders, &theme),
            40,
            3,
        ));
        for width in [44, 30] {
            let _ = writeln!(out, "{borders:?}, a long title and status in {width}");
            let long = vec![
                Pane::new("A Very Long Playlist Name Indeed")
                    .status("1,234 tracks · 3d 4h")
                    .focused(true),
            ];
            out.push_str(&snapshot::render(
                &PaneFrame::new(long, borders, &theme),
                width,
                3,
            ));
        }
        let _ = writeln!(out, "{borders:?}, narrow panes");
        out.push_str(&snapshot::render(
            &PaneFrame::new(library_panes(0), borders, &theme),
            14,
            3,
        ));
        // Quick-find's query; when it's tight the count goes first.
        for width in [40, 26, 16] {
            let _ = writeln!(out, "{borders:?}, a query in {width}");
            let found = vec![
                Pane::new("Albums")
                    .status("6 of 15")
                    .query("/floyd▏")
                    .focused(true),
            ];
            out.push_str(&snapshot::render(
                &PaneFrame::new(found, borders, &theme),
                width,
                3,
            ));
        }
    }
    insta::assert_snapshot!(out);
}

#[test]
fn overlays_center_and_shrink_to_fit() {
    let area = Rect::new(2, 1, 40, 10);
    assert_eq!(super::centered(area, 30, 6), Rect::new(7, 3, 30, 6));
    assert_eq!(super::centered(area, 50, 20), area, "cut to the area");
}
