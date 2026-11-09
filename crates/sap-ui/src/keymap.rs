// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Keys to actions (DESIGN.md §3.1, §3.3, §4.4 `keymap`).
//!
//! A key press becomes a [`KeyChord`]; the [`Keymap`] looks it up in the focused component's
//! [`KeyContext`], then in each parent up to [`KeyContext::Global`], and gives the [`Action`] it
//! finds. In a text field, printable keys aren't looked up at all: they go to the field.
//!
//! A binding is one chord or a short sequence (vim's `g g`). The caller keeps the keys pressed so
//! far between lookups.
//!
//! [`Keymap::build`] starts from the defaults, applies the `vim` [`Preset`] if chosen, then the
//! user's `[keys]`. The help bar ([`Keymap::help_bar`]) and the help overlay
//! ([`Keymap::help_overlay`]) are generated from the result.

mod action;
mod build;
mod chord;
mod defaults;
mod help;
#[cfg(test)]
mod tests;

pub use action::{Action, KeyContext};
pub use build::Preset;
pub use chord::{ChordError, Key, KeyChord, LabelStyle, Mods, parse_sequence};
pub use help::{HelpGroup, HelpItem, HelpRow};

/// An action's keys in one context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    /// Where it applies (and in the contexts below it).
    pub context: KeyContext,
    /// What it runs.
    pub action: Action,
    /// The keys, each a chord or a sequence. The first is the one help shows first.
    pub keys: Vec<Vec<KeyChord>>,
    /// What it does there.
    pub about: &'static str,
}

/// What a key press came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lookup {
    /// Run this.
    Action(Action),
    /// The start of a sequence: wait for the next key.
    Pending,
    /// Nothing is bound. In a text field, a printable key is typed.
    Unbound,
}

/// The bindings for every context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keymap {
    bindings: Vec<Binding>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self::defaults()
    }
}

/// How `keys` matched one context's bindings.
enum Found {
    Action(Action),
    Prefix,
}

impl Keymap {
    /// The default bindings.
    #[must_use]
    pub fn defaults() -> Self {
        let bindings = defaults::DEFAULTS
            .iter()
            .map(|default| Binding {
                context: default.context,
                action: default.action,
                keys: default.keys.iter().map(|&chord| vec![chord]).collect(),
                about: default.about,
            })
            .collect();
        Self { bindings }
    }

    /// Every binding, grouped by context.
    #[must_use]
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    /// The binding for `action` that `context` uses: its own, else the nearest parent's.
    #[must_use]
    pub fn binding(&self, context: KeyContext, action: Action) -> Option<&Binding> {
        context.chain().find_map(|context| {
            self.bindings
                .iter()
                .find(|binding| binding.context == context && binding.action == action)
        })
    }

    /// Looks up `chord` in `context`, after the keys in `pending` (the start of a sequence).
    /// `pending` is updated: it holds the keys so far while a sequence is incomplete, and is empty
    /// otherwise. A key that doesn't continue a sequence is looked up on its own.
    pub fn lookup(
        &self,
        context: KeyContext,
        pending: &mut Vec<KeyChord>,
        chord: KeyChord,
    ) -> Lookup {
        if pending.is_empty() && chord.is_printable() && context.is_text() {
            return Lookup::Unbound;
        }
        pending.push(chord);
        match self.find(context, pending) {
            Some(Found::Action(action)) => {
                pending.clear();
                Lookup::Action(action)
            }
            Some(Found::Prefix) => Lookup::Pending,
            None if pending.len() > 1 => {
                pending.clear();
                self.lookup(context, pending, chord)
            }
            None => {
                pending.clear();
                Lookup::Unbound
            }
        }
    }

    /// The nearest context that binds `keys`, or a sequence starting with them.
    fn find(&self, context: KeyContext, keys: &[KeyChord]) -> Option<Found> {
        for context in context.chain() {
            let mut prefix = false;
            for binding in self.bindings.iter().filter(|b| b.context == context) {
                for sequence in &binding.keys {
                    if sequence == keys {
                        return Some(Found::Action(binding.action));
                    }
                    prefix |= sequence.len() > keys.len() && sequence.starts_with(keys);
                }
            }
            if prefix {
                return Some(Found::Prefix);
            }
        }
        None
    }

    /// Adds `keys` for `action` in `context`, after any it has.
    #[cfg(test)]
    pub(crate) fn bind(&mut self, context: KeyContext, action: Action, keys: Vec<KeyChord>) {
        match self
            .bindings
            .iter_mut()
            .find(|binding| binding.context == context && binding.action == action)
        {
            Some(binding) => binding.keys.push(keys),
            None => self.bindings.push(Binding {
                context,
                action,
                keys: vec![keys],
                about: "",
            }),
        }
    }
}
