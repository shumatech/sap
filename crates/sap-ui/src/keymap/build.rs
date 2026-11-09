// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Building a keymap: the defaults, then the preset (`ui.keymap`), then the user's `[keys]`.

use super::action::{Action, KeyContext};
use super::chord::{KeyChord, parse_sequence};
use super::{Binding, Keymap};

/// A set of bindings on top of the defaults (`ui.keymap`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Preset {
    /// The defaults alone.
    #[default]
    Standard,
    /// Vim movement too (A16): `h` `j` `k` `l`, `g g` and `G`, `Ctrl-D` and `Ctrl-U`. The file
    /// picker's "type a path" moves from `g` to `:`, so `g g` works there.
    Vim,
}

/// One change a preset makes.
struct Change {
    context: KeyContext,
    action: Action,
    keys: &'static [&'static str],
    /// Instead of adding to the action's keys.
    replace: bool,
}

const fn add(context: KeyContext, action: Action, keys: &'static [&'static str]) -> Change {
    Change {
        context,
        action,
        keys,
        replace: false,
    }
}

/// The vim preset. The arrows keep working.
const VIM: &[Change] = &[
    add(KeyContext::List, Action::Down, &["j"]),
    add(KeyContext::List, Action::Up, &["k"]),
    add(KeyContext::List, Action::Top, &["g g"]),
    add(KeyContext::List, Action::Bottom, &["G"]),
    add(KeyContext::List, Action::PageDown, &["ctrl-d"]),
    add(KeyContext::List, Action::PageUp, &["ctrl-u"]),
    add(KeyContext::Library, Action::FocusLeft, &["h"]),
    add(KeyContext::Library, Action::FocusRight, &["l"]),
    add(KeyContext::Playlists, Action::FocusRight, &["l"]),
    add(KeyContext::PlaylistPreview, Action::FocusLeft, &["h"]),
    add(KeyContext::Picker, Action::ParentDir, &["h"]),
    add(KeyContext::Picker, Action::EnterDir, &["l"]),
    Change {
        context: KeyContext::Picker,
        action: Action::GoToPath,
        keys: &[":"],
        replace: true,
    },
];

impl Keymap {
    /// The defaults with `preset` and then `overrides` applied. Each override is a `[keys]`
    /// entry: `"context.action"` and its keys (`"alt-up"`, `"g g"`), which replace the action's
    /// keys in that context (none unbinds it). A key taken from another action in the same
    /// context leaves it.
    ///
    /// Returns warnings for what was ignored (unknown contexts, actions and keys) and for keys
    /// that a nearer context hides.
    pub fn build<'a, K>(
        preset: Preset,
        overrides: impl IntoIterator<Item = (&'a str, K)>,
    ) -> (Self, Vec<String>)
    where
        K: IntoIterator,
        K::Item: AsRef<str>,
    {
        let mut keymap = Self::defaults();
        if preset == Preset::Vim {
            for change in VIM {
                let keys = change
                    .keys
                    .iter()
                    .filter_map(|text| parse_sequence(text).ok())
                    .collect();
                keymap.set(change.context, change.action, keys, !change.replace);
            }
        }
        let mut warnings = Vec::new();
        let mut applied = Vec::new();
        for (name, keys) in overrides {
            let Some((context, action)) = parse_name(name) else {
                warnings.push(format!("[keys] \"{name}\": unknown context or action"));
                continue;
            };
            let mut sequences = Vec::new();
            for text in keys {
                let text = text.as_ref();
                match parse_sequence(text) {
                    Ok(keys) if context.is_text() && keys[0].is_printable() => warnings.push(
                        format!("[keys] \"{name}\": \"{text}\" would be typed into the field"),
                    ),
                    Ok(keys) => sequences.push(keys),
                    Err(error) => warnings.push(format!("[keys] \"{name}\": {error}")),
                }
            }
            for keys in &sequences {
                if let Some(taken) = keymap.take(context, keys, action) {
                    warnings.push(format!(
                        "[keys] \"{name}\": {} no longer does {}",
                        show(keys),
                        taken.name()
                    ));
                }
            }
            applied.push((context, action, sequences.clone()));
            keymap.set(context, action, sequences, false);
        }
        for (context, action, sequences) in applied {
            keymap.warn_hidden(context, action, &sequences, &mut warnings);
        }
        (keymap, warnings)
    }

    /// Sets (or with `extend`, adds to) `action`'s keys in `context`. An action left with no keys
    /// is kept, unbound, so it still overrides what `context` inherits.
    fn set(&mut self, context: KeyContext, action: Action, keys: Vec<Vec<KeyChord>>, extend: bool) {
        if let Some(binding) = self
            .bindings
            .iter_mut()
            .find(|binding| binding.context == context && binding.action == action)
        {
            if extend {
                binding.keys.extend(keys);
            } else {
                binding.keys = keys;
            }
            return;
        }
        let about = self
            .bindings
            .iter()
            .find(|binding| binding.action == action)
            .map_or_else(|| action.name(), |binding| binding.about);
        self.bindings.push(Binding {
            context,
            action,
            keys,
            about,
        });
    }

    /// Removes `keys` from whichever other action has them in `context`, and returns that action.
    fn take(&mut self, context: KeyContext, keys: &[KeyChord], except: Action) -> Option<Action> {
        let binding = self.bindings.iter_mut().find(|binding| {
            binding.context == context
                && binding.action != except
                && binding.keys.iter().any(|bound| bound == keys)
        })?;
        binding.keys.retain(|bound| bound != keys);
        Some(binding.action)
    }

    /// Warns about overridden keys that contexts below `context` bind to something else.
    fn warn_hidden(
        &self,
        context: KeyContext,
        action: Action,
        sequences: &[Vec<KeyChord>],
        warnings: &mut Vec<String>,
    ) {
        for keys in sequences {
            let hiders: Vec<String> = self
                .bindings
                .iter()
                .filter(|binding| {
                    binding.context != context
                        && binding.context.chain().any(|parent| parent == context)
                        && binding.action != action
                        && binding.keys.contains(keys)
                })
                .map(|binding| format!("{} ({})", binding.context.name(), binding.action.name()))
                .collect();
            if !hiders.is_empty() {
                warnings.push(format!(
                    "[keys] \"{}.{}\": {} does something else in {}",
                    context.name(),
                    action.name(),
                    show(keys),
                    hiders.join(", ")
                ));
            }
        }
    }
}

/// `"library.artists.append"` → (`library.artists`, `append`).
fn parse_name(name: &str) -> Option<(KeyContext, Action)> {
    let (context, action) = name.rsplit_once('.')?;
    Some((KeyContext::from_name(context)?, Action::from_name(action)?))
}

/// A sequence as written in `[keys]`.
fn show(keys: &[KeyChord]) -> String {
    let parts: Vec<String> = keys.iter().map(ToString::to_string).collect();
    parts.join(" ")
}
