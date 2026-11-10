// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::fmt::Write as _;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};
use ratatui::widgets::{StatefulWidget, Widget};

use super::*;
use crate::keymap::parse_sequence;
use crate::snapshot;
use crate::theme::{Icons, StyleKey, Theme};
use crate::widgets::RichList;

/// A one-line row: its name, with quick-find's matches highlighted.
struct Name(&'static str);

impl ListRow for Name {
    fn height(&self) -> u16 {
        1
    }

    fn render(&self, area: Rect, buf: &mut Buffer, context: &super::super::RowContext<'_>) {
        let base = context.theme.style(StyleKey::Text);
        let matched = context.theme.style(StyleKey::ListMatch);
        highlighted(self.0, context.highlights, base, matched).render(area, buf);
    }

    fn search_text(&self) -> &str {
        self.0
    }
}

const ARTISTS: [Name; 9] = [
    Name("Fleet Foxes"),
    Name("Fleetwood Mac"),
    Name("Florence + the Machine"),
    Name("Flying Lotus"),
    Name("Pink Floyd"),
    Name("Queen"),
    Name("Radiohead"),
    Name("The Flaming Lips"),
    Name("Wolf Alice"),
];

/// Types `keys` (config text) into quick-find.
fn type_in(find: &mut QuickFind, keys: &str, rows: &[Name], state: &mut ListState) {
    for chord in parse_sequence(keys).unwrap() {
        find.handle(chord, rows, state);
    }
}

/// The names shown.
fn shown(find: &QuickFind, rows: &[Name]) -> Vec<&'static str> {
    find.matches()
        .unwrap()
        .iter()
        .map(|&row| rows[row].0)
        .collect()
}

/// A query typed into a fresh quick-find.
fn search(rows: &[Name], query: &str) -> Vec<&'static str> {
    let mut find = QuickFind::new();
    let mut state = ListState::default();
    find.open(rows, &mut state);
    find.paste(query, rows, &mut state);
    shown(&find, rows)
}

#[test]
fn typing_narrows_the_list_best_match_first() {
    let mut find = QuickFind::new();
    let mut state = ListState::default();
    assert!(!find.is_open());
    assert_eq!(find.matches(), None);
    assert_eq!((find.label(), find.count()), (None, None));
    find.open(&ARTISTS, &mut state);
    assert!(find.is_open() && find.is_typing());
    assert_eq!(
        find.matches().unwrap().len(),
        9,
        "an empty query shows everything"
    );
    let status = |find: &QuickFind| (find.label().unwrap(), find.count().unwrap());
    assert_eq!(status(&find), ("/▏".into(), "9 of 9".into()));
    type_in(&mut find, "f l", &ARTISTS, &mut state);
    let found = shown(&find, &ARTISTS);
    assert_eq!(found.len(), 7, "{found:?}");
    assert!(!found.contains(&"Queen") && !found.contains(&"Radiohead"));
    assert!(found.contains(&"Wolf Alice"), "f…l: fuzzy");
    assert_eq!(
        found.last(),
        Some(&"Wolf Alice"),
        "a scattered match scores lowest"
    );
    assert_eq!(status(&find), ("/fl▏".into(), "7 of 9".into()));
    type_in(&mut find, "o y", &ARTISTS, &mut state);
    assert_eq!(shown(&find, &ARTISTS), ["Pink Floyd"]);
    type_in(&mut find, "backspace backspace", &ARTISTS, &mut state);
    assert_eq!(
        shown(&find, &ARTISTS).len(),
        7,
        "a shorter query searches everything again"
    );
    find.keep();
    assert!(find.is_open() && !find.is_typing());
    assert_eq!(status(&find), ("/fl".into(), "7 of 9".into()));
}

#[test]
fn ties_keep_list_order() {
    let rows = [Name("ab x"), Name("ab y"), Name("ab z"), Name("nothing")];
    assert_eq!(search(&rows, "ab"), ["ab x", "ab y", "ab z"]);
}

#[test]
fn queries_use_fzf_syntax_smart_case_and_fold_accents() {
    let rows = [
        Name("Björk"),
        Name("Bjork Tribute"),
        Name("The Bee Gees"),
        Name("Pink Floyd"),
    ];
    assert_eq!(
        search(&rows, "bjork"),
        ["Björk", "Bjork Tribute"],
        "accents fold"
    );
    assert_eq!(
        search(&rows, "björk"),
        ["Björk"],
        "unless the query has them"
    );
    assert_eq!(
        search(&rows, "BJ"),
        Vec::<&str>::new(),
        "capitals match exactly"
    );
    assert_eq!(search(&rows, "Bj"), ["Björk", "Bjork Tribute"]);
    assert_eq!(search(&rows, "^the"), ["The Bee Gees"], "prefix");
    assert_eq!(search(&rows, "'floyd"), ["Pink Floyd"], "exact");
    assert_eq!(
        search(&rows, "!bjork"),
        ["The Bee Gees", "Pink Floyd"],
        "negated"
    );
    assert_eq!(search(&rows, "e !gees"), ["Bjork Tribute"], "terms combine");
    // Extending a negated term matches more, so it searches everything again.
    let mut find = QuickFind::new();
    let mut state = ListState::default();
    find.open(&rows, &mut state);
    find.paste("!b", &rows, &mut state);
    assert_eq!(shown(&find, &rows), ["Pink Floyd"]);
    find.paste("j", &rows, &mut state);
    assert_eq!(shown(&find, &rows), ["The Bee Gees", "Pink Floyd"]);
}

#[test]
fn highlights_are_grapheme_positions() {
    let mut find = QuickFind::new();
    let mut state = ListState::default();
    let rows = [
        Name("Pink Floyd"),
        Name("日本のアルバム"),
        Name("Café Tacvba"),
    ];
    find.open(&rows, &mut state);
    assert_eq!(
        find.highlights("Pink Floyd"),
        Vec::<u32>::new(),
        "nothing typed"
    );
    find.paste("fl", &rows, &mut state);
    assert_eq!(find.highlights("Pink Floyd"), [5, 6]);
    find.close(&mut state);
    find.open(&rows, &mut state);
    find.paste("アル", &rows, &mut state);
    assert_eq!(find.highlights("日本のアルバム"), [3, 4]);
    find.close(&mut state);
    find.open(&rows, &mut state);
    find.paste("et", &rows, &mut state);
    // `é` written as `e` and a combining accent is one grapheme (nucleo-matcher would count
    // bytes here).
    assert_eq!(find.highlights("Cafe\u{301} Tacvba"), [3, 5]);
    assert_eq!(find.highlights("Café Tacvba"), [3, 5]);
}

#[test]
fn highlighted_lines_split_at_the_matches() {
    let base = Style::new().fg(Color::Blue);
    let lit = Style::new().add_modifier(Modifier::UNDERLINED);
    let line = highlighted("Pink Floyd", &[5, 6], base, lit);
    let spans: Vec<(&str, Style)> = line
        .spans
        .iter()
        .map(|span| (span.content.as_ref(), span.style))
        .collect();
    assert_eq!(
        spans,
        [("Pink ", base), ("Fl", base.patch(lit)), ("oyd", base)]
    );
    let line = highlighted("日本e\u{301}x", &[0, 2], base, lit);
    let parts: Vec<&str> = line
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert_eq!(parts, ["日", "本", "e\u{301}", "x"]);
    assert_eq!(highlighted("", &[], base, lit).spans.len(), 1);
    assert_eq!(highlighted("all", &[0, 1, 2], base, lit).spans.len(), 1);
}

#[test]
fn the_cursor_follows_the_search_and_comes_back_to_its_entry() {
    let mut find = QuickFind::new();
    let mut state = ListState::default();
    state.select(5, ARTISTS.len());
    find.open(&ARTISTS, &mut state);
    assert_eq!(state.cursor(), 5, "opening keeps the cursor");
    type_in(&mut find, "l", &ARTISTS, &mut state);
    assert_eq!(state.cursor(), 0, "the best match");
    state.down(find.matches().unwrap().len());
    let chosen = find.matches().unwrap()[1];
    find.keep();
    find.close(&mut state);
    assert!(!find.is_open() && find.query().value().is_empty());
    assert_eq!(state.cursor(), chosen, "closing lands on the entry found");
    assert_eq!(
        find.row_at(&state),
        Some(chosen),
        "closed: the cursor is the row"
    );
    // Opening again starts a new search.
    find.open(&ARTISTS, &mut state);
    assert_eq!(find.matches().unwrap().len(), 9);

    // The rows change underneath: the cursor stays on its entry.
    type_in(&mut find, "f l", &ARTISTS, &mut state);
    let fewer = [
        Name("Fleet Foxes"),
        Name("Pink Floyd"),
        Name("Queen"),
        Name("Fleetwood Mac"),
    ];
    let floyd = find
        .matches()
        .unwrap()
        .iter()
        .position(|&row| ARTISTS[row].0 == "Pink Floyd")
        .unwrap();
    state.select(floyd, 7);
    let name = ARTISTS[find.row_at(&state).unwrap()].0;
    let keep = fewer.iter().position(|row| row.0 == name);
    find.rows_changed(&fewer, &mut state, keep);
    assert_eq!(fewer[find.row_at(&state).unwrap()].0, "Pink Floyd");
    // An entry that went away: the best match.
    find.rows_changed(&fewer, &mut state, None);
    assert_eq!(state.cursor(), 0);
    assert_eq!(find.matches().unwrap().len(), 3);
}

#[test]
fn narrowed_lists() {
    let icons = Icons::default();
    let mut out = String::new();
    for name in ["default", "mono"] {
        let theme = Theme::builtin(name).unwrap();
        let mut find = QuickFind::new();
        let mut state = ListState::default();
        find.open(&ARTISTS, &mut state);
        find.paste("fl", &ARTISTS, &mut state);
        state.down(7);
        let highlights = |row: usize| find.highlights(ARTISTS[row].0);
        let list = RichList::new(&ARTISTS, &theme, &icons)
            .focused(true)
            .view(find.matches().unwrap())
            .highlights(&highlights);
        let mut buffer = Buffer::empty(Rect::new(0, 0, 26, 8));
        list.render(buffer.area, &mut buffer, &mut state);
        let _ = writeln!(
            out,
            "{name}: {} {}",
            find.label().unwrap(),
            find.count().unwrap()
        );
        out.push_str(&snapshot::describe(&buffer));
    }
    insta::assert_snapshot!(out);
}
