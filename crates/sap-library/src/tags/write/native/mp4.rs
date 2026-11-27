// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! MP4 atoms (`.m4a`, `.m4b`).

use std::borrow::Cow;

use lofty::mp4::{Atom, AtomData, AtomIdent, Ilst};
use lofty::tag::{Accessor as _, ItemKey, TagType};

use super::{Key, NativeTag, Numbers, Pair, names};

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
    fn values(&self, key: Key) -> Vec<String> {
        self.into_iter()
            .filter(|atom| names(TagType::Mp4Ilst, &atom_name(atom.ident()), key))
            .flat_map(Atom::data)
            .filter_map(|data| match data {
                AtomData::UTF8(text) | AtomData::UTF16(text) => Some(text.clone()),
                _ => None,
            })
            .collect()
    }

    fn replace(&mut self, key: Key, values: &[String]) -> bool {
        let Some(ident) = key.usual(TagType::Mp4Ilst).and_then(atom_ident) else {
            return false;
        };
        let numbered =
            |atom: &Atom<'_>| key == ItemKey::Genre.into() && *atom.ident() == NUMBERED_GENRE;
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
