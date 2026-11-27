// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Editing one field in a file's own tag type, leaving every other item as lofty read it.
//!
//! A field is found by lofty's own key mapping ([`ItemKey::from_key`]), the one the reader goes
//! through, so every name a format gives it is found: ID3's `TPE2` and `TXXX:ALBUMARTIST` are both
//! the album artist. A new value goes in under the format's usual name ([`ItemKey::map_key`]).
//!
//! The edition has no key of lofty's: [`Key::Edition`] finds it by the names the reader reads
//! (`EDITION`, a `TXXX` of that description, the iTunes freeform atom).
//!
//! The main tag of each format ([`vorbis`], [`id3`] for ID3v2, [`mp4`]) and the tags some files
//! carry beside it ([`id3`] for ID3v1, [`other`] for APE, RIFF INFO and AIFF text chunks) all edit
//! the same way. A tag that keeps one value per name gets several joined with `; `.

mod id3;
mod mp4;
mod other;
mod vorbis;

use lofty::tag::{ItemKey, TagType};

use crate::tags::normalize;
use crate::tags::other::EDITION;

/// A field as a tag finds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Key {
    /// One lofty maps.
    Item(ItemKey),
    /// The edition (DESIGN.md §3.6, *Editions*).
    Edition,
}

impl From<ItemKey> for Key {
    fn from(key: ItemKey) -> Self {
        Self::Item(key)
    }
}

impl Key {
    /// The name a new item gets in a tag of `tag_type`, if it has a place for the field.
    fn usual(self, tag_type: TagType) -> Option<&'static str> {
        match self {
            Self::Item(key) => key.map_key(tag_type),
            Self::Edition => edition_name(tag_type),
        }
    }
}

/// The edition's name in a tag of `tag_type`: an ID3v2 one is a `TXXX` description, an MP4 one a
/// freeform atom as lofty's mapping spells them.
fn edition_name(tag_type: TagType) -> Option<&'static str> {
    // `----:{ITUNES_MEAN}:{EDITION}`.
    const ITUNES_EDITION: &str = "----:com.apple.iTunes:EDITION";
    match tag_type {
        TagType::VorbisComments | TagType::Ape | TagType::Id3v2 => Some(EDITION),
        TagType::Mp4Ilst => Some(ITUNES_EDITION),
        _ => None,
    }
}

/// Which number and total.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pair {
    /// The track number and the number of tracks.
    Track,
    /// The disc number and the number of discs.
    Disc,
}

/// A number and its total; either may be missing.
pub(super) type Numbers = (Option<u32>, Option<u32>);

/// A file's own tag, edited one field at a time.
pub(super) trait NativeTag {
    /// Every value of the items `key` names, in order.
    fn values(&self, key: Key) -> Vec<String>;

    /// Replaces every item `key` names with `values`, or removes them when there are none.
    /// `false` when the format has no place for `key`.
    fn replace(&mut self, key: Key, values: &[String]) -> bool;

    /// The number and total, as the reader sees them.
    fn numbers(&self, pair: Pair) -> Numbers;

    /// Writes the number and total, as the format keeps them.
    fn set_numbers(&mut self, pair: Pair, numbers: Numbers);
}

/// How a tag that keeps one value per name holds several.
const JOINED: &str = "; ";

/// The keys a pair is kept under where the two are separate.
const fn keys(pair: Pair) -> (ItemKey, ItemKey) {
    match pair {
        Pair::Track => (ItemKey::TrackNumber, ItemKey::TrackTotal),
        Pair::Disc => (ItemKey::DiscNumber, ItemKey::DiscTotal),
    }
}

/// Whether a format's name for an item is `key`'s: lofty maps it to `key`, or it's `key`'s own
/// name. The second catches a name lofty gives two keys (APE's `Track` is the number and the
/// total), which its reverse lookup maps to only one. The edition's names match ignoring case.
fn names(tag_type: TagType, name: &str, key: Key) -> bool {
    let own = key
        .usual(tag_type)
        .is_some_and(|own| own.eq_ignore_ascii_case(name));
    match key {
        Key::Item(key) => own || ItemKey::from_key(tag_type, name) == Some(key),
        Key::Edition => own,
    }
}

/// A pair in a tag of named items (Vorbis comments, APE, RIFF INFO): `3/12` in the number's
/// item, and a separate total's item, which wins, as in the reader.
fn listed_numbers<T: NativeTag>(tag: &T, pair: Pair) -> Numbers {
    let (number, total) = keys(pair);
    let (number, written) = tag
        .values(number.into())
        .first()
        .map_or((None, None), |value| normalize::number_pair(value));
    let total = tag
        .values(total.into())
        .first()
        .and_then(|value| normalize::number_of(value))
        .or(written);
    (number, total)
}

/// Writes a pair into a tag of named items: in one item as `n/N` where the format names both
/// the same (APE's `Track`), otherwise each in its own.
fn set_listed_numbers<T: NativeTag>(tag: &mut T, tag_type: TagType, pair: Pair, numbers: Numbers) {
    let (number_key, total_key) = keys(pair);
    let text = |value: Option<u32>| value.map(|n| n.to_string()).into_iter().collect::<Vec<_>>();
    if number_key.map_key(tag_type) == total_key.map_key(tag_type) {
        tag.replace(
            number_key.into(),
            &pair_text(numbers).into_iter().collect::<Vec<_>>(),
        );
    } else {
        tag.replace(number_key.into(), &text(numbers.0));
        tag.replace(total_key.into(), &text(numbers.1));
    }
}

/// A pair as one text: `n/N`, `n`, or `0/N` for a total without a number, as lofty writes it.
fn pair_text(numbers: Numbers) -> Option<String> {
    match numbers {
        (Some(number), Some(total)) => Some(format!("{number}/{total}")),
        (Some(number), None) => Some(number.to_string()),
        (None, Some(total)) => Some(format!("0/{total}")),
        (None, None) => None,
    }
}
