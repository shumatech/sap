// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::collections::HashSet;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MediaKeyCode};

use super::*;

fn event(code: KeyCode, modifiers: KeyModifiers) -> Option<KeyChord> {
    KeyChord::from_event(KeyEvent::new(code, modifiers))
}

/// No keys pending.
const NONE: [KeyChord; 0] = [];

fn chord(text: &str) -> KeyChord {
    text.parse().unwrap()
}

#[test]
fn key_events_become_one_chord_each() {
    let none = KeyModifiers::NONE;
    let shift = KeyModifiers::SHIFT;
    let ctrl = KeyModifiers::CONTROL;
    // Legacy terminals send `K` with shift; the kitty protocol can send `k` with shift.
    assert_eq!(event(KeyCode::Char('K'), shift), Some(KeyChord::char('K')));
    assert_eq!(event(KeyCode::Char('k'), shift), Some(KeyChord::char('K')));
    assert_eq!(event(KeyCode::Char('K'), none), Some(KeyChord::char('K')));
    assert_eq!(event(KeyCode::Char('>'), shift), Some(KeyChord::char('>')));
    assert_eq!(event(KeyCode::Char('r'), ctrl), Some(KeyChord::ctrl('r')));
    assert_eq!(
        event(KeyCode::Char('p'), ctrl | shift),
        Some(KeyChord::with_mods(Key::Char('P'), Mods::CTRL))
    );
    assert_eq!(
        event(KeyCode::BackTab, shift),
        Some(KeyChord::shift(Key::Tab))
    );
    assert_eq!(
        event(KeyCode::BackTab, none),
        Some(KeyChord::shift(Key::Tab))
    );
    assert_eq!(
        event(KeyCode::Up, KeyModifiers::ALT),
        Some(KeyChord::alt(Key::Up))
    );
    assert_eq!(event(KeyCode::Up, shift), Some(KeyChord::shift(Key::Up)));
    assert_eq!(event(KeyCode::F(5), none), Some(KeyChord::new(Key::F(5))));
    assert_eq!(event(KeyCode::Media(MediaKeyCode::Play), none), None);
}

#[test]
fn config_text_parses() {
    assert_eq!(chord("ctrl-r"), KeyChord::ctrl('r'));
    assert_eq!(
        chord("Ctrl-R"),
        KeyChord::ctrl('r'),
        "Ctrl letters ignore case"
    );
    assert_eq!(
        chord("ctrl-shift-r"),
        KeyChord::with_mods(Key::Char('R'), Mods::CTRL)
    );
    assert_eq!(chord("alt-up"), KeyChord::alt(Key::Up));
    assert_eq!(chord("ALT-Up"), KeyChord::alt(Key::Up));
    assert_eq!(chord("shift-tab"), KeyChord::shift(Key::Tab));
    assert_eq!(chord("K"), KeyChord::char('K'));
    assert_eq!(chord("shift-k"), KeyChord::char('K'));
    assert_eq!(chord("-"), KeyChord::char('-'));
    assert_eq!(
        chord("alt--"),
        KeyChord::with_mods(Key::Char('-'), Mods::ALT)
    );
    assert_eq!(chord("space"), KeyChord::char(' '));
    assert_eq!(chord("Enter"), KeyChord::new(Key::Enter));
    assert_eq!(chord("pgdn"), KeyChord::new(Key::PageDown));
    assert_eq!(chord("f12"), KeyChord::new(Key::F(12)));
    assert_eq!(chord("f"), KeyChord::char('f'));
    for (text, error) in [
        ("", ChordError::Empty(String::new())),
        ("ctrl-", ChordError::UnknownKey("ctrl-".to_owned())),
        ("shift-1", ChordError::ShiftedSymbol("shift-1".to_owned())),
        ("enterr", ChordError::UnknownKey("enterr".to_owned())),
        ("f25", ChordError::UnknownKey("f25".to_owned())),
    ] {
        assert_eq!(text.parse::<KeyChord>(), Err(error), "{text:?}");
    }
    assert_eq!(
        parse_sequence("g  g"),
        Ok(vec![KeyChord::char('g'), KeyChord::char('g')])
    );
    assert_eq!(parse_sequence(" "), Err(ChordError::Empty(" ".to_owned())));
}

#[test]
fn chords_round_trip_through_config_text() {
    let mut chords: Vec<KeyChord> = Keymap::defaults()
        .bindings()
        .iter()
        .flat_map(|binding| binding.keys.iter().flatten().copied())
        .collect();
    chords.extend([
        KeyChord::with_mods(Key::Char('P'), Mods::CTRL),
        KeyChord::with_mods(Key::Char('-'), Mods::ALT),
        KeyChord::with_mods(Key::Up, Mods::CTRL.with(Mods::ALT).with(Mods::SHIFT)),
        KeyChord::new(Key::F(3)),
        KeyChord::new(Key::Insert),
    ]);
    for chord in chords {
        assert_eq!(chord.to_string().parse(), Ok(chord), "{chord}");
    }
}

#[test]
fn chords_show_long_short_and_in_ascii() {
    let cases = [
        (KeyChord::ctrl('r'), "Ctrl-R", "^R", "Ctrl-R"),
        (
            KeyChord::with_mods(Key::Char('P'), Mods::CTRL),
            "Ctrl-⇧P",
            "^⇧P",
            "Ctrl-Shift-P",
        ),
        (KeyChord::alt(Key::Up), "Alt-↑", "Alt-↑", "Alt-Up"),
        (KeyChord::shift(Key::Down), "⇧↓", "⇧↓", "Shift-Down"),
        (KeyChord::char(' '), "Space", "␣", "Space"),
        (KeyChord::new(Key::Enter), "⏎", "⏎", "Enter"),
        (KeyChord::char('K'), "K", "K", "K"),
        (KeyChord::new(Key::PageDown), "PgDn", "PgDn", "PgDn"),
        (KeyChord::new(Key::F(5)), "F5", "F5", "F5"),
    ];
    for (chord, long, short, ascii) in cases {
        assert_eq!(chord.label(LabelStyle::Long), long);
        assert_eq!(chord.label(LabelStyle::Short), short);
        assert_eq!(chord.label(LabelStyle::Ascii), ascii);
    }
}

fn look(keymap: &Keymap, context: KeyContext, text: &str) -> Lookup {
    keymap.lookup(context, &mut Vec::new(), chord(text))
}

#[test]
fn lookup_goes_from_the_context_through_the_mode_to_global() {
    let keymap = Keymap::defaults();
    let artists = KeyContext::LibraryArtists;
    assert_eq!(
        look(&keymap, artists, "t"),
        Lookup::Action(Action::ToggleArtists)
    );
    assert_eq!(look(&keymap, artists, "a"), Lookup::Action(Action::Append));
    assert_eq!(look(&keymap, artists, "up"), Lookup::Action(Action::Up));
    assert_eq!(
        look(&keymap, artists, "space"),
        Lookup::Action(Action::PlayPause)
    );
    assert_eq!(look(&keymap, artists, "x"), Lookup::Unbound);
    assert_eq!(
        look(&keymap, KeyContext::LibraryAlbums, "t"),
        Lookup::Unbound,
        "only the artists pane"
    );
    assert_eq!(
        look(&keymap, KeyContext::Queue, "K"),
        Lookup::Action(Action::MoveUp)
    );
    assert_eq!(
        look(&keymap, KeyContext::Sources, "a"),
        Lookup::Action(Action::AddSource)
    );
    assert_eq!(
        look(&keymap, KeyContext::SortMenu, "A"),
        Lookup::Action(Action::SortArtistDescending)
    );
    assert_eq!(
        look(&keymap, KeyContext::Confirm, "enter"),
        Lookup::Unbound,
        "only y confirms"
    );
    let binding = keymap
        .binding(KeyContext::LibraryTracks, Action::Up)
        .unwrap();
    assert_eq!(binding.context, KeyContext::List);
    assert_eq!(binding.keys, [vec![chord("up")]]);
    assert_eq!(
        keymap.binding(KeyContext::Queue, Action::ToggleArtists),
        None
    );
}

#[test]
fn text_fields_get_printable_keys() {
    let keymap = Keymap::defaults();
    for context in [
        KeyContext::Filter,
        KeyContext::QuickFindInput,
        KeyContext::Prompt,
        KeyContext::HelpOverlay,
        KeyContext::SavePlaylist,
    ] {
        assert!(context.is_text());
        for typed in ["q", "?", "space", "1", ".", "a", "K"] {
            assert_eq!(look(&keymap, context, typed), Lookup::Unbound, "{typed}");
        }
        assert_eq!(
            look(&keymap, context, "ctrl-r"),
            Lookup::Action(Action::CycleRepeat)
        );
        assert_eq!(
            look(&keymap, context, "ctrl-u"),
            Lookup::Action(Action::ClearLine)
        );
        assert_eq!(
            look(&keymap, context, "enter"),
            Lookup::Action(Action::Submit)
        );
        assert_ne!(look(&keymap, context, "esc"), Lookup::Unbound);
    }
    assert!(!KeyContext::Queue.is_text());
    assert_eq!(
        look(&keymap, KeyContext::Filter, "alt-a"),
        Lookup::Unbound,
        "Alt chords aren't typed, but nothing binds this one"
    );
}

#[test]
fn sequences_wait_for_their_next_key() {
    let mut keymap = Keymap::defaults();
    keymap.bind(
        KeyContext::List,
        Action::Top,
        vec![KeyChord::char('g'), KeyChord::char('g')],
    );
    let queue = KeyContext::Queue;
    let mut pending = Vec::new();
    assert_eq!(
        keymap.lookup(queue, &mut pending, chord("g")),
        Lookup::Pending
    );
    assert_eq!(pending, [chord("g")]);
    assert_eq!(
        keymap.lookup(queue, &mut pending, chord("g")),
        Lookup::Action(Action::Top)
    );
    assert_eq!(pending, NONE);

    // A key that doesn't continue the sequence counts on its own.
    keymap.lookup(queue, &mut pending, chord("g"));
    assert_eq!(
        keymap.lookup(queue, &mut pending, chord("down")),
        Lookup::Action(Action::Down)
    );
    assert_eq!(pending, NONE);
    keymap.lookup(queue, &mut pending, chord("g"));
    assert_eq!(
        keymap.lookup(queue, &mut pending, chord("z")),
        Lookup::Unbound
    );
    assert_eq!(pending, NONE);

    // A nearer context's single key wins over a parent's sequence.
    assert_eq!(
        keymap.lookup(KeyContext::Picker, &mut pending, chord("g")),
        Lookup::Action(Action::GoToPath)
    );
}

/// Every key sequence bound in `context` itself.
fn sequences(keymap: &Keymap, context: KeyContext) -> Vec<(&Vec<KeyChord>, Action)> {
    keymap
        .bindings()
        .iter()
        .filter(|binding| binding.context == context)
        .flat_map(|binding| binding.keys.iter().map(move |keys| (keys, binding.action)))
        .collect()
}

#[test]
fn defaults_dont_conflict_within_a_context() {
    let keymap = Keymap::defaults();
    for &context in KeyContext::ALL {
        let bound = sequences(&keymap, context);
        let mut actions = HashSet::new();
        for binding in keymap.bindings().iter().filter(|b| b.context == context) {
            assert!(
                actions.insert(binding.action),
                "{context:?} binds {:?} twice",
                binding.action
            );
        }
        for (index, (keys, action)) in bound.iter().enumerate() {
            for (other, other_action) in &bound[index + 1..] {
                assert!(
                    !other.starts_with(keys) && !keys.starts_with(other),
                    "{context:?}: {keys:?} ({action:?}) and {other:?} ({other_action:?})"
                );
            }
        }
    }
}

#[test]
fn no_context_hides_what_it_inherits() {
    let keymap = Keymap::defaults();
    for &context in KeyContext::ALL {
        let own = sequences(&keymap, context);
        for ancestor in context.chain().skip(1) {
            for (keys, action) in sequences(&keymap, ancestor) {
                assert!(
                    !own.iter().any(|(mine, _)| *mine == keys),
                    "{context:?} hides {ancestor:?}'s {keys:?} ({action:?})"
                );
            }
        }
    }
}

#[test]
fn defaults_follow_the_keyboard_grammar() {
    let keymap = Keymap::defaults();
    for (keys, action) in sequences(&keymap, KeyContext::Global) {
        if let [chord] = keys.as_slice()
            && let Key::Char(c) = chord.key
            && chord.mods.is_empty()
        {
            assert!(
                !c.is_alphabetic() || c == 'q',
                "a global letter: {c} ({action:?})"
            );
        }
    }
    let legacy = [chord("ctrl-m"), chord("ctrl-i"), chord("ctrl-h")];
    for binding in keymap.bindings() {
        assert!(!binding.about.is_empty(), "{:?}", binding.action);
        assert!(!binding.keys.is_empty(), "{:?}", binding.action);
        for chord in binding.keys.iter().flatten() {
            assert!(
                !legacy.contains(chord),
                "{chord} collides in legacy encoding"
            );
        }
    }
    for &action in Action::ALL {
        assert!(
            keymap
                .bindings()
                .iter()
                .any(|binding| binding.action == action),
            "{action:?} has no key"
        );
    }
    // The albums and tracks panes have no keys of their own, but `[keys]` can give them some.
    // These have only their parents' keys.
    let own_keys = KeyContext::ALL.iter().filter(|&&context| {
        !matches!(
            context,
            KeyContext::LibraryAlbums | KeyContext::LibraryTracks | KeyContext::Errors
        )
    });
    for &context in own_keys {
        assert!(
            !sequences(&keymap, context).is_empty(),
            "{context:?} binds nothing"
        );
    }
}

#[test]
fn names_round_trip() {
    for &action in Action::ALL {
        assert_eq!(Action::from_name(action.name()), Some(action));
    }
    for &context in KeyContext::ALL {
        assert_eq!(KeyContext::from_name(context.name()), Some(context));
        assert_eq!(context.chain().last(), Some(KeyContext::Global));
    }
    assert_eq!(Action::from_name("move_up"), Some(Action::MoveUp));
    assert_eq!(KeyContext::from_name("queue"), Some(KeyContext::Queue));
}

/// The keymap with `preset` and `overrides`, and its warnings.
fn built(preset: Preset, overrides: &[(&str, &[&str])]) -> (Keymap, Vec<String>) {
    Keymap::build(
        preset,
        overrides.iter().map(|(name, keys)| (*name, keys.iter())),
    )
}

/// The checks the defaults pass, for any keymap.
fn assert_consistent(keymap: &Keymap) {
    for &context in KeyContext::ALL {
        let own = sequences(keymap, context);
        for (index, (keys, action)) in own.iter().enumerate() {
            for (other, other_action) in &own[index + 1..] {
                assert!(
                    !other.starts_with(keys) && !keys.starts_with(other),
                    "{context:?}: {keys:?} ({action:?}) and {other:?} ({other_action:?})"
                );
            }
        }
        for ancestor in context.chain().skip(1) {
            for (keys, action) in sequences(keymap, ancestor) {
                assert!(
                    !own.iter().any(|(mine, _)| *mine == keys),
                    "{context:?} hides {ancestor:?}'s {keys:?} ({action:?})"
                );
            }
        }
    }
}

#[test]
fn the_vim_preset_adds_vim_movement() {
    let (keymap, warnings) = built(Preset::Vim, &[]);
    assert_eq!(warnings, Vec::<String>::new());
    assert_consistent(&keymap);
    let queue = KeyContext::Queue;
    assert_eq!(look(&keymap, queue, "j"), Lookup::Action(Action::Down));
    assert_eq!(look(&keymap, queue, "k"), Lookup::Action(Action::Up));
    assert_eq!(
        look(&keymap, queue, "down"),
        Lookup::Action(Action::Down),
        "arrows still work"
    );
    assert_eq!(look(&keymap, queue, "G"), Lookup::Action(Action::Bottom));
    assert_eq!(
        look(&keymap, queue, "ctrl-d"),
        Lookup::Action(Action::PageDown)
    );
    assert_eq!(look(&keymap, queue, "K"), Lookup::Action(Action::MoveUp));
    let mut pending = Vec::new();
    for context in [queue, KeyContext::Picker, KeyContext::LibraryAlbums] {
        assert_eq!(
            keymap.lookup(context, &mut pending, chord("g")),
            Lookup::Pending
        );
        assert_eq!(
            keymap.lookup(context, &mut pending, chord("g")),
            Lookup::Action(Action::Top),
            "{context:?}"
        );
    }
    assert_eq!(
        look(&keymap, KeyContext::Picker, ":"),
        Lookup::Action(Action::GoToPath)
    );
    assert_eq!(
        look(&keymap, KeyContext::Picker, "h"),
        Lookup::Action(Action::ParentDir)
    );
    assert_eq!(
        look(&keymap, KeyContext::Picker, "l"),
        Lookup::Action(Action::EnterDir)
    );
    let artists = KeyContext::LibraryArtists;
    assert_eq!(
        look(&keymap, artists, "h"),
        Lookup::Action(Action::FocusLeft)
    );
    assert_eq!(
        look(&keymap, artists, "l"),
        Lookup::Action(Action::FocusRight)
    );
    assert_eq!(
        look(&keymap, KeyContext::Filter, "j"),
        Lookup::Unbound,
        "typed"
    );
    assert_eq!(
        look(&keymap, KeyContext::Filter, "ctrl-u"),
        Lookup::Action(Action::ClearLine)
    );

    let (standard, warnings) = built(Preset::Standard, &[]);
    assert_eq!(standard, Keymap::defaults());
    assert_eq!(warnings, Vec::<String>::new());
}

#[test]
fn overrides_replace_an_actions_keys() {
    let (keymap, warnings) = built(
        Preset::Standard,
        &[
            ("queue.move_up", &["alt-up"]),
            ("global.next", &[".", ">", "n"]),
            ("global.quit", &[]),
            ("library.tracks.append", &["+"]),
        ],
    );
    let queue = KeyContext::Queue;
    assert_eq!(
        look(&keymap, queue, "alt-up"),
        Lookup::Action(Action::MoveUp)
    );
    assert_eq!(look(&keymap, queue, "K"), Lookup::Unbound);
    assert_eq!(look(&keymap, queue, "n"), Lookup::Action(Action::Next));
    assert_eq!(look(&keymap, queue, "q"), Lookup::Unbound, "unbound");
    assert_eq!(look(&keymap, queue, "ctrl-c"), Lookup::Unbound);
    let tracks = KeyContext::LibraryTracks;
    assert_eq!(look(&keymap, tracks, "+"), Lookup::Action(Action::Append));
    assert_eq!(
        look(&keymap, tracks, "a"),
        Lookup::Action(Action::Append),
        "still the library's"
    );
    assert_eq!(
        look(&keymap, KeyContext::LibraryAlbums, "+"),
        Lookup::Action(Action::VolumeUp)
    );
    let added = keymap.binding(tracks, Action::Append).unwrap();
    assert_eq!(added.context, tracks);
    assert_eq!(added.about, "Add to the end of the queue");
    // Sources and Playlists bind `n` themselves.
    assert_eq!(
        look(&keymap, KeyContext::Sources, "n"),
        Lookup::Action(Action::Rename)
    );
    assert_eq!(
        warnings,
        [
            "[keys] \"global.next\": n does something else in playlists (rename), sources \
          (rename), confirm (cancel), sort (sort_track)"
        ]
    );
}

#[test]
fn an_overridden_key_leaves_the_action_that_had_it() {
    let (keymap, warnings) = built(Preset::Standard, &[("queue.undo", &["K", "u"])]);
    let queue = KeyContext::Queue;
    assert_eq!(look(&keymap, queue, "K"), Lookup::Action(Action::Undo));
    assert_eq!(
        look(&keymap, queue, "alt-up"),
        Lookup::Action(Action::MoveUp)
    );
    assert_eq!(
        keymap.binding(queue, Action::MoveUp).unwrap().keys,
        [vec![chord("alt-up")]]
    );
    assert_eq!(
        warnings,
        ["[keys] \"queue.undo\": K no longer does move_up"]
    );
    assert_consistent(&keymap);
}

#[test]
fn bad_overrides_are_warnings() {
    let (keymap, warnings) = built(
        Preset::Vim,
        &[
            ("queue.fly", &["f"]),
            ("nowhere.next", &["n"]),
            ("next", &["n"]),
            ("queue.sort", &["ctrl-", "S"]),
            ("filter.submit", &["x", "ctrl-s"]),
        ],
    );
    assert_eq!(
        warnings,
        [
            "[keys] \"queue.fly\": unknown context or action",
            "[keys] \"nowhere.next\": unknown context or action",
            "[keys] \"next\": unknown context or action",
            "[keys] \"queue.sort\": unknown key \"ctrl-\"",
            "[keys] \"filter.submit\": \"x\" would be typed into the field",
        ]
    );
    assert_eq!(
        look(&keymap, KeyContext::Queue, "S"),
        Lookup::Action(Action::Sort)
    );
    assert_eq!(look(&keymap, KeyContext::Queue, "s"), Lookup::Unbound);
    assert_eq!(
        look(&keymap, KeyContext::Filter, "ctrl-s"),
        Lookup::Action(Action::Submit)
    );
}

/// A help bar as one line.
fn bar(keymap: &Keymap, context: KeyContext, style: LabelStyle) -> String {
    let items: Vec<String> = keymap
        .help_bar(context, style)
        .iter()
        .map(|item| {
            if item.keys.is_empty() {
                item.label.to_owned()
            } else {
                format!("{} {}", item.keys, item.label)
            }
        })
        .collect();
    items.join("  ")
}

#[test]
fn help_bars_show_the_bound_keys() {
    let keymap = Keymap::defaults();
    let short = LabelStyle::Short;
    // As DESIGN.md §3.5–§3.7 shows them.
    assert_eq!(
        bar(&keymap, KeyContext::Global, short),
        "␣ play/pause  , . prev/next  [ ] seek  - + volume  ^R repeat  ^F full screen  q quit  \
         ? help"
    );
    assert_eq!(
        bar(&keymap, KeyContext::LibraryAlbums, short),
        "⏎ play  a append  A prepend  i play next  Tab filter  / find  w save  e edit  c reveal  \
         v view  ? help"
    );
    assert_eq!(
        bar(&keymap, KeyContext::LibraryArtists, short),
        "⏎ play  a append  A prepend  i play next  Tab filter  / find  t artists  w save  \
         e edit  c reveal  v view  ? help"
    );
    assert_eq!(
        bar(&keymap, KeyContext::Queue, short),
        "⏎ play  d remove  C clear  u undo  ^↑↓ select  Alt↑↓ move  i play next  s sort  w save  \
         c reveal  I info  ? help"
    );
    assert_eq!(
        bar(&keymap, KeyContext::Sources, short),
        "⏎ browse  a add  r rescan  R rescan all  F full rescan  x cancel scan  Alt↑↓ priority  \
         n rename  d remove  ? help"
    );
    assert_eq!(
        bar(&keymap, KeyContext::QuickFindInput, short),
        "type to narrow  ↑↓ move  ⏎ keep filter  Esc clear"
    );
    assert_eq!(
        bar(&keymap, KeyContext::Queue, LabelStyle::Ascii),
        "Enter play  d remove  C clear  u undo  Ctrl-Up Ctrl-Down select  Alt-Up Alt-Down move  \
         i play next  s sort  w save  c reveal  I info  ? help"
    );
    assert_eq!(
        bar(&keymap, KeyContext::LibraryTracks, short),
        "⏎ play  a append  A prepend  i play next  Tab filter  / find  w save  e edit  I info  \
         c reveal  v view  ? help"
    );
    // Every item has its keys by default, but `t artists` outside the artists pane, `e edit`
    // outside the panes, and `I info` outside the tracks pane.
    for &context in KeyContext::ALL {
        let artists = matches!(
            context,
            KeyContext::Library | KeyContext::LibraryAlbums | KeyContext::LibraryTracks
        );
        let edit = context == KeyContext::Library;
        let info = matches!(
            context,
            KeyContext::Library | KeyContext::LibraryAlbums | KeyContext::LibraryArtists
        );
        assert_eq!(
            keymap.help_bar(context, short).len(),
            specs_len(context) - usize::from(artists) - usize::from(edit) - usize::from(info),
            "{context:?}"
        );
    }
    let help = keymap.help_bar(KeyContext::Picker, short);
    assert!(
        help.iter()
            .all(|item| item.priority < u8::MAX || item.label == "help")
    );
}

fn specs_len(context: KeyContext) -> usize {
    // The bars above, counted from their definitions.
    help::spec_count(context)
}

#[test]
fn help_bars_follow_overrides() {
    let (keymap, _) = built(
        Preset::Standard,
        &[
            ("queue.sort", &["S"]),
            ("library.append", &[]),
            ("list.down", &["j", "down"]),
        ],
    );
    let queue = bar(&keymap, KeyContext::Queue, LabelStyle::Short);
    assert!(queue.contains("S sort"), "{queue}");
    let picker = bar(&keymap, KeyContext::Picker, LabelStyle::Short);
    assert!(
        picker.starts_with("↑ j move"),
        "the first key of each: {picker}"
    );
    let library = bar(&keymap, KeyContext::Library, LabelStyle::Short);
    assert!(!library.contains("append"), "{library}");
    // A key a nearer context takes over isn't shown for the action it hides.
    let (keymap, _) = built(Preset::Standard, &[("queue.undo", &["?"])]);
    let queue = bar(&keymap, KeyContext::Queue, LabelStyle::Short);
    assert!(
        queue.contains("? undo") && !queue.contains("help"),
        "{queue}"
    );
}

#[test]
fn the_help_overlay_lists_what_works_here() {
    let keymap = Keymap::defaults();
    let groups = keymap.help_overlay(KeyContext::Queue, LabelStyle::Long);
    let contexts: Vec<_> = groups.iter().map(|group| group.context).collect();
    assert_eq!(
        contexts,
        [KeyContext::Queue, KeyContext::List, KeyContext::Global]
    );
    let row = |groups: &[HelpGroup], action| {
        groups
            .iter()
            .flat_map(|group| &group.rows)
            .find(|row| row.action == action)
            .cloned()
    };
    assert_eq!(
        row(&groups, Action::MoveUp),
        Some(HelpRow {
            keys: "Alt-↑ K".to_owned(),
            about: "Move the selection up",
            action: Action::MoveUp,
        })
    );
    assert_eq!(row(&groups, Action::Quit).unwrap().keys, "q Ctrl-C");
    assert_eq!(row(&groups, Action::Rescan), None, "not a queue key");

    // In a text field the printable global keys don't work, so they aren't listed.
    let groups = keymap.help_overlay(KeyContext::Filter, LabelStyle::Long);
    let contexts: Vec<_> = groups.iter().map(|group| group.context).collect();
    assert_eq!(
        contexts,
        [
            KeyContext::Filter,
            KeyContext::TextInput,
            KeyContext::Global
        ]
    );
    assert_eq!(row(&groups, Action::PlayPause), None);
    assert_eq!(row(&groups, Action::Quit).unwrap().keys, "Ctrl-C");
    assert_eq!(row(&groups, Action::CycleRepeat).unwrap().keys, "Ctrl-R");

    // A key the context takes over is listed once, for what it does here.
    let (keymap, _) = built(Preset::Standard, &[("queue.undo", &["space"])]);
    let groups = keymap.help_overlay(KeyContext::Queue, LabelStyle::Long);
    assert_eq!(row(&groups, Action::Undo).unwrap().keys, "Space");
    assert_eq!(row(&groups, Action::PlayPause), None);

    for &context in KeyContext::ALL {
        assert_ne!(context.title(), "");
    }
}

#[test]
fn no_default_uses_shift_with_a_movement_key() {
    // Terminals keep these for scrollback and selection.
    let movement = [
        Key::Up,
        Key::Down,
        Key::Left,
        Key::Right,
        Key::Home,
        Key::End,
        Key::PageUp,
        Key::PageDown,
    ];
    for binding in Keymap::defaults().bindings() {
        for chord in binding.keys.iter().flatten() {
            assert!(
                !(chord.mods.contains(Mods::SHIFT) && movement.contains(&chord.key)),
                "{:?} in {:?}: {}",
                binding.action,
                binding.context,
                chord.label(LabelStyle::Long)
            );
        }
    }
}

#[test]
fn nothing_deletes_files() {
    // sap deletes no files (DESIGN.md C2): `d` and `Del` do nothing in the Library.
    let keymap = Keymap::defaults();
    for context in [
        KeyContext::LibraryArtists,
        KeyContext::LibraryAlbums,
        KeyContext::LibraryTracks,
    ] {
        for key in ["d", "delete"] {
            assert_eq!(look(&keymap, context, key), Lookup::Unbound, "{key}");
        }
    }
    // Elsewhere they remove from a list.
    let playlists = keymap
        .binding(KeyContext::Playlists, Action::Delete)
        .unwrap();
    assert_eq!(
        playlists.about,
        "Remove an opened playlist from the list (asks first)"
    );
}
