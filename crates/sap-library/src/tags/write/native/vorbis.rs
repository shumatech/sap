// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Vorbis comments (FLAC, Ogg Vorbis, Opus): named items, each value its own comment.

use lofty::ogg::tag::VorbisComments;
use lofty::tag::{ItemKey, TagType};

use super::{NativeTag, Numbers, Pair, listed_numbers, names, set_listed_numbers};

impl NativeTag for VorbisComments {
    fn values(&self, key: ItemKey) -> Vec<String> {
        self.items()
            .filter(|(name, _)| names(TagType::VorbisComments, name, key))
            .map(|(_, value)| value.to_owned())
            .collect()
    }

    /// The new values go where the first old one was, under its name as written (`title`
    /// stays lowercase), so the comments keep their order and spelling.
    fn replace(&mut self, key: ItemKey, values: &[String]) -> bool {
        let Some(usual) = key.map_key(TagType::VorbisComments) else {
            return false;
        };
        let mut kept = Vec::new();
        let mut first = None;
        for (item, value) in self.take_items() {
            if names(TagType::VorbisComments, &item, key) {
                first.get_or_insert((kept.len(), item));
            } else {
                kept.push((item, value));
            }
        }
        let (at, name) = first.unwrap_or_else(|| (kept.len(), usual.to_owned()));
        let new = values.iter().map(|value| (name.clone(), value.clone()));
        kept.splice(at..at, new);
        for (item, value) in kept {
            self.push(item, value);
        }
        true
    }

    fn numbers(&self, pair: Pair) -> Numbers {
        listed_numbers(self, pair)
    }

    fn set_numbers(&mut self, pair: Pair, numbers: Numbers) {
        set_listed_numbers(self, TagType::VorbisComments, pair, numbers);
    }
}
