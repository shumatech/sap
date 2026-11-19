// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Editing one field in a file's own tag type, leaving every other item as lofty read it.
//!
//! A field is found by lofty's own key mapping ([`ItemKey::from_key`]), the one the reader goes
//! through, so every name a format gives it is found: ID3's `TPE2` and `TXXX:ALBUMARTIST` are both
//! the album artist. A new value goes in under the format's usual name ([`ItemKey::map_key`]).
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
    fn values(&self, key: ItemKey) -> Vec<String>;

    /// Replaces every item `key` names with `values`, or removes them when there are none.
    /// `false` when the format has no place for `key`.
    fn replace(&mut self, key: ItemKey, values: &[String]) -> bool;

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
/// total), which its reverse lookup maps to only one.
fn names(tag_type: TagType, name: &str, key: ItemKey) -> bool {
    ItemKey::from_key(tag_type, name) == Some(key)
        || key
            .map_key(tag_type)
            .is_some_and(|own| own.eq_ignore_ascii_case(name))
}

/// A pair in a tag of named items (Vorbis comments, APE, RIFF INFO): `3/12` in the number's
/// item, and a separate total's item, which wins, as in the reader.
fn listed_numbers<T: NativeTag>(tag: &T, pair: Pair) -> Numbers {
    let (number, total) = keys(pair);
    let (number, written) = tag
        .values(number)
        .first()
        .map_or((None, None), |value| normalize::number_pair(value));
    let total = tag
        .values(total)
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
            number_key,
            &pair_text(numbers).into_iter().collect::<Vec<_>>(),
        );
    } else {
        tag.replace(number_key, &text(numbers.0));
        tag.replace(total_key, &text(numbers.1));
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
