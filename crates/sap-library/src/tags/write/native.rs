// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Editing one field in a file's own tag type, leaving every other item as lofty read it.
//!
//! A field is found by lofty's own key mapping ([`ItemKey::from_key`]), the one the reader goes
//! through, so every name a format gives it is found: ID3's `TPE2` and `TXXX:ALBUMARTIST` are both
//! the album artist. A new value goes in under the format's usual name ([`ItemKey::map_key`]).

use std::borrow::Cow;

use lofty::TextEncoding;
use lofty::id3::v2::{Frame, FrameId, Id3v2Tag, TextInformationFrame};
use lofty::mp4::{Atom, AtomData, AtomIdent, Ilst};
use lofty::ogg::tag::VorbisComments;
use lofty::tag::{Accessor as _, ItemKey, TagType};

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
    /// `false` when the format has no name for `key`.
    fn replace(&mut self, key: ItemKey, values: &[String]) -> bool;

    /// The number and total, as the reader sees them.
    fn numbers(&self, pair: Pair) -> Numbers;

    /// Writes the number and total, as the format keeps them.
    fn set_numbers(&mut self, pair: Pair, numbers: Numbers);
}

/// The keys a pair is kept under where the two are separate.
const fn keys(pair: Pair) -> (ItemKey, ItemKey) {
    match pair {
        Pair::Track => (ItemKey::TrackNumber, ItemKey::TrackTotal),
        Pair::Disc => (ItemKey::DiscNumber, ItemKey::DiscTotal),
    }
}

/// Whether a format's name for an item is `key`'s.
fn names(tag_type: TagType, name: &str, key: ItemKey) -> bool {
    ItemKey::from_key(tag_type, name) == Some(key)
}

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

    /// `TRACKNUMBER=3/12` holds both; a separate `TRACKTOTAL` wins, as in the reader.
    fn numbers(&self, pair: Pair) -> Numbers {
        let (number, total) = keys(pair);
        let (number, written) = self
            .values(number)
            .first()
            .map_or((None, None), |value| normalize::number_pair(value));
        let total = self
            .values(total)
            .first()
            .and_then(|value| normalize::number_of(value))
            .or(written);
        (number, total)
    }

    fn set_numbers(&mut self, pair: Pair, (number, total): Numbers) {
        let (number_key, total_key) = keys(pair);
        let text =
            |value: Option<u32>| value.map(|n| n.to_string()).into_iter().collect::<Vec<_>>();
        self.replace(number_key, &text(number));
        self.replace(total_key, &text(total));
    }
}

/// What an ID3v2 frame holds, by lofty's mapping: a text frame by its id, a user text frame
/// (`TXXX`) by its description.
fn frame_key(frame: &Frame<'_>) -> Option<ItemKey> {
    match frame {
        Frame::UserText(text) => ItemKey::from_key(TagType::Id3v2, &text.description),
        Frame::Text(_) => ItemKey::from_key(TagType::Id3v2, frame.id_str()),
        _ => None,
    }
}

/// ID3v2.4 separates the values of one frame with a null; lofty writes 2.3's the same way.
const ID3_SEPARATOR: char = '\0';

/// The encoding for a new text frame: the old frame's, when the text still fits it; otherwise
/// Latin-1 when the text fits, which every reader takes, or else UTF-16, which 2.3 and 2.4 both
/// have.
fn encoding(old: Option<TextEncoding>, text: &str) -> TextEncoding {
    let latin = text.chars().all(|c| u32::from(c) <= 0xFF);
    match old {
        Some(TextEncoding::Latin1) | None if latin => TextEncoding::Latin1,
        Some(TextEncoding::Latin1) | None => TextEncoding::UTF16,
        Some(old) => old,
    }
}

impl NativeTag for Id3v2Tag {
    fn values(&self, key: ItemKey) -> Vec<String> {
        let mut values = Vec::new();
        let frames: &[Frame<'_>] = self;
        for frame in frames {
            let text = match frame {
                Frame::Text(text) if frame_key(frame) == Some(key) => &text.value,
                Frame::UserText(text) if frame_key(frame) == Some(key) => &text.content,
                _ => continue,
            };
            values.extend(text.split(ID3_SEPARATOR).map(str::to_owned));
        }
        values
    }

    fn replace(&mut self, key: ItemKey, values: &[String]) -> bool {
        let Some(name) = key.map_key(TagType::Id3v2) else {
            return false;
        };
        let old = self.iter().find_map(|frame| match frame {
            Frame::Text(text) if frame_key(frame) == Some(key) => Some(text.encoding),
            _ => None,
        });
        self.retain(|frame| frame_key(frame) != Some(key));
        if values.is_empty() {
            return true;
        }
        let text = values.join(&ID3_SEPARATOR.to_string());
        // A name that isn't a frame id (`ARTISTS`) is a user text frame's description.
        match FrameId::new(name.to_owned()) {
            Ok(id @ FrameId::Valid(_)) if name.starts_with('T') && name != "TXXX" => {
                let encoding = encoding(old, &text);
                self.insert(Frame::Text(TextInformationFrame::new(id, encoding, text)));
            }
            _ => {
                let _ = self.insert_user_text(name.to_owned(), text);
            }
        }
        true
    }

    fn numbers(&self, pair: Pair) -> Numbers {
        let (number, total) = match pair {
            Pair::Track => (self.track(), self.track_total()),
            Pair::Disc => (self.disk(), self.disk_total()),
        };
        (number.filter(|&n| n > 0), total.filter(|&n| n > 0))
    }

    /// `TRCK` and `TPOS` hold both, `n/N`; a total without a number is `0/N`, as lofty writes it.
    fn set_numbers(&mut self, pair: Pair, numbers: Numbers) {
        let id = match pair {
            Pair::Track => "TRCK",
            Pair::Disc => "TPOS",
        };
        let id = FrameId::Valid(Cow::Borrowed(id));
        let _ = self.remove(&id).count();
        let text = match numbers {
            (Some(number), Some(total)) => format!("{number}/{total}"),
            (Some(number), None) => number.to_string(),
            (None, Some(total)) => format!("0/{total}"),
            (None, None) => return,
        };
        let frame = TextInformationFrame::new(id.into_owned(), TextEncoding::Latin1, text);
        self.insert(Frame::Text(frame));
    }
}

/// An MP4 atom's name as lofty's mapping spells it: `©nam`, or `----:mean:name` for a freeform
/// atom.
fn atom_name(ident: &AtomIdent<'_>) -> String {
    match ident {
        AtomIdent::Fourcc(fourcc) => fourcc.iter().map(|&byte| char::from(byte)).collect(),
        AtomIdent::Freeform { mean, name } => format!("----:{mean}:{name}"),
    }
}

/// The atom a mapped name stands for.
fn atom_ident(name: &str) -> Option<AtomIdent<'static>> {
    if let Some(freeform) = name.strip_prefix("----:") {
        let (mean, name) = freeform.split_once(':')?;
        return Some(AtomIdent::Freeform {
            mean: Cow::Owned(mean.to_owned()),
            name: Cow::Owned(name.to_owned()),
        });
    }
    let bytes: Vec<u8> = name
        .chars()
        .map(|c| u8::try_from(c).ok())
        .collect::<Option<_>>()?;
    Some(AtomIdent::Fourcc(bytes.try_into().ok()?))
}

/// The old numbered genre atom, which other players read as the genre too.
const NUMBERED_GENRE: AtomIdent<'static> = AtomIdent::Fourcc(*b"gnre");

impl NativeTag for Ilst {
    fn values(&self, key: ItemKey) -> Vec<String> {
        self.into_iter()
            .filter(|atom| names(TagType::Mp4Ilst, &atom_name(atom.ident()), key))
            .flat_map(Atom::data)
            .filter_map(|data| match data {
                AtomData::UTF8(text) | AtomData::UTF16(text) => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    fn replace(&mut self, key: ItemKey, values: &[String]) -> bool {
        let Some(ident) = key.map_key(TagType::Mp4Ilst).and_then(atom_ident) else {
            return false;
        };
        let numbered = |atom: &Atom<'_>| key == ItemKey::Genre && *atom.ident() == NUMBERED_GENRE;
        self.retain(|atom| {
            !names(TagType::Mp4Ilst, &atom_name(atom.ident()), key) && !numbered(atom)
        });
        let data = values.iter().cloned().map(AtomData::UTF8).collect();
        if let Some(atom) = Atom::from_collection(ident, data) {
            self.insert(atom);
        }
        true
    }

    fn numbers(&self, pair: Pair) -> Numbers {
        let (number, total) = match pair {
            Pair::Track => (self.track(), self.track_total()),
            Pair::Disc => (self.disk(), self.disk_total()),
        };
        (number.filter(|&n| n > 0), total.filter(|&n| n > 0))
    }

    /// `trkn` and `disk` hold both, a missing one as 0.
    fn set_numbers(&mut self, pair: Pair, (number, total): Numbers) {
        match pair {
            Pair::Track => {
                self.remove_track();
                if let Some(number) = number {
                    self.set_track(number);
                }
                if let Some(total) = total {
                    self.set_track_total(total);
                }
            }
            Pair::Disc => {
                self.remove_disk();
                if let Some(number) = number {
                    self.set_disk(number);
                }
                if let Some(total) = total {
                    self.set_disk_total(total);
                }
            }
        }
    }
}
