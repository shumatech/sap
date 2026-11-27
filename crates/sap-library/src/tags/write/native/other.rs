// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Tags some files carry beside their main one: APE (old MP3s), RIFF INFO (WAV) and AIFF's text
//! chunks. Each keeps one value per name.

use lofty::ape::{ApeItem, ApeTag};
use lofty::iff::aiff::AiffTextChunks;
use lofty::iff::wav::RiffInfoList;
use lofty::tag::{ItemKey, ItemValue, TagType};

use super::{JOINED, Key, NativeTag, Numbers, Pair, listed_numbers, names, set_listed_numbers};

impl NativeTag for ApeTag {
    fn values(&self, key: Key) -> Vec<String> {
        self.into_iter()
            .filter(|item| names(TagType::Ape, item.key(), key))
            .filter_map(|item| item.value().text())
            .map(str::to_owned)
            .collect()
    }

    fn replace(&mut self, key: Key, values: &[String]) -> bool {
        let Some(name) = key.usual(TagType::Ape) else {
            return false;
        };
        let old: Vec<String> = (&*self)
            .into_iter()
            .filter(|item| names(TagType::Ape, item.key(), key))
            .map(|item| item.key().to_owned())
            .collect();
        for item in old {
            self.remove(&item);
        }
        if !values.is_empty()
            && let Ok(item) = ApeItem::new(name.to_owned(), ItemValue::Text(values.join(JOINED)))
        {
            self.insert(item);
        }
        true
    }

    fn numbers(&self, pair: Pair) -> Numbers {
        listed_numbers(self, pair)
    }

    fn set_numbers(&mut self, pair: Pair, numbers: Numbers) {
        set_listed_numbers(self, TagType::Ape, pair, numbers);
    }
}

impl NativeTag for RiffInfoList {
    fn values(&self, key: Key) -> Vec<String> {
        self.into_iter()
            .filter(|(name, _)| names(TagType::RiffInfo, name, key))
            .map(|(_, value)| value.clone())
            .collect()
    }

    fn replace(&mut self, key: Key, values: &[String]) -> bool {
        let Some(name) = key.usual(TagType::RiffInfo) else {
            return false;
        };
        let old: Vec<String> = (&*self)
            .into_iter()
            .filter(|(item, _)| names(TagType::RiffInfo, item, key))
            .map(|(item, _)| item.clone())
            .collect();
        for item in old {
            let _ = self.remove(&item);
        }
        if !values.is_empty() {
            self.insert(name.to_owned(), values.join(JOINED));
        }
        true
    }

    fn numbers(&self, pair: Pair) -> Numbers {
        listed_numbers(self, pair)
    }

    fn set_numbers(&mut self, pair: Pair, numbers: Numbers) {
        set_listed_numbers(self, TagType::RiffInfo, pair, numbers);
    }
}

/// AIFF's text chunks name the title (`NAME`) and the artist (`AUTH`), and nothing else sap edits.
impl NativeTag for AiffTextChunks {
    fn values(&self, key: Key) -> Vec<String> {
        let value = match key {
            Key::Item(ItemKey::TrackTitle) => &self.name,
            Key::Item(ItemKey::TrackArtist) => &self.author,
            _ => return Vec::new(),
        };
        value.iter().cloned().collect()
    }

    fn replace(&mut self, key: Key, values: &[String]) -> bool {
        let text = (!values.is_empty()).then(|| values.join(JOINED));
        match key {
            Key::Item(ItemKey::TrackTitle) => self.name = text,
            Key::Item(ItemKey::TrackArtist) => self.author = text,
            _ => return false,
        }
        true
    }

    fn numbers(&self, _: Pair) -> Numbers {
        (None, None)
    }

    fn set_numbers(&mut self, _: Pair, _: Numbers) {}
}
