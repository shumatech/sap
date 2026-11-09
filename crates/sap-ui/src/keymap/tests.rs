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
    let own_keys = KeyContext::ALL.iter().filter(|&&context| {
        !matches!(
            context,
            KeyContext::LibraryAlbums | KeyContext::LibraryTracks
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
