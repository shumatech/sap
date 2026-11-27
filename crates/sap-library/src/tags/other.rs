// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! What lofty's generic tag drops, read from each format's own tag: the edition (DESIGN.md §3.6,
//! *Editions*) and File info's *Other tags* (§3.6c), the items no other row shows.

use lofty::ape::ApeTag;
use lofty::id3::v2::{Frame, Id3v2Tag, Id3v2Version};
use lofty::iff::wav::RiffInfoList;
use lofty::mp4::{Atom, AtomData, AtomIdent, Ilst};
use lofty::ogg::tag::VorbisComments;
use lofty::tag::{ItemKey, ItemValue, TagType};
use sap_core::model::{OtherItem, OtherValue};

use super::normalize::clean;

/// The owner of the `UFID` frame MusicBrainz's recording ID is in, which File info shows.
const MUSICBRAINZ_UFID_OWNER: &str = "http://musicbrainz.org";

/// The edition's name: a Vorbis comment, an APE item, an ID3v2 `TXXX` description, and an MP4
/// freeform atom's name, as autotag writes them. Matched ignoring case.
pub(super) const EDITION: &str = "EDITION";

/// The `mean` of the MP4 freeform atom the edition is in.
pub(super) const ITUNES_MEAN: &str = "com.apple.iTunes";

/// A file's tags in their formats' own forms, for what lofty's generic tags leave out.
#[derive(Debug, Default)]
pub(super) struct OwnTags {
    pub(super) id3v2: Option<Id3v2Tag>,
    pub(super) vorbis: Option<VorbisComments>,
    pub(super) ilst: Option<Ilst>,
    pub(super) ape: Option<ApeTag>,
    pub(super) riff: Option<RiffInfoList>,
}

impl OwnTags {
    /// Vorbis comments alone, as an Ogg file has.
    pub(super) fn vorbis(comments: &VorbisComments) -> Self {
        Self {
            vorbis: Some(comments.clone()),
            ..Self::default()
        }
    }

    /// The ID3v2 tag's version.
    pub(super) fn id3v2_version(&self) -> Option<Id3v2Version> {
        self.id3v2.as_ref().map(Id3v2Tag::original_version)
    }

    /// The Vorbis comments' vendor string: what wrote them.
    pub(super) fn vendor(&self) -> Option<&str> {
        self.vorbis
            .as_ref()
            .map(VorbisComments::vendor)
            .filter(|vendor| !vendor.trim().is_empty())
    }

    /// The edition: the first value, trimmed, of the first tag in `order` that has one.
    pub(super) fn edition(&self, order: &[TagType]) -> Option<String> {
        order.iter().find_map(|tag_type| match tag_type {
            TagType::Id3v2 => self.id3v2.as_ref().and_then(id3v2_edition),
            TagType::VorbisComments => self.vorbis.as_ref().and_then(|comments| {
                first(
                    comments
                        .items()
                        .filter(|(key, _)| key.eq_ignore_ascii_case(EDITION))
                        .map(|(_, value)| value),
                )
            }),
            TagType::Mp4Ilst => self.ilst.as_ref().and_then(ilst_edition),
            TagType::Ape => self.ape.as_ref().and_then(|tag| {
                first(tag.into_iter().filter_map(|item| match item.value() {
                    ItemValue::Text(text) if item.key().eq_ignore_ascii_case(EDITION) => {
                        Some(text.as_str())
                    }
                    _ => None,
                }))
            }),
            _ => None,
        })
    }

    /// The items whose keys `shown` doesn't take, from each tag in `order` (the order fields
    /// are read in): each key once, with every value it has, and a value repeated in another
    /// tag once.
    pub(super) fn items(
        &self,
        order: &[TagType],
        shown: impl Fn(ItemKey) -> bool,
    ) -> Vec<OtherItem> {
        let mut items = Items {
            items: Vec::new(),
            shown: &shown,
        };
        for tag_type in order {
            match tag_type {
                TagType::Id3v2 => self.id3v2.iter().for_each(|tag| items.id3v2(tag)),
                TagType::VorbisComments => self.vorbis.iter().for_each(|tag| items.vorbis(tag)),
                TagType::Mp4Ilst => self.ilst.iter().for_each(|tag| items.ilst(tag)),
                TagType::Ape => self.ape.iter().for_each(|tag| items.ape(tag)),
                TagType::RiffInfo => self.riff.iter().for_each(|tag| items.riff(tag)),
                _ => {}
            }
        }
        items.items
    }
}

/// The items gathered so far.
struct Items<'a, F> {
    items: Vec<OtherItem>,
    shown: &'a F,
}

impl<F: Fn(ItemKey) -> bool> Items<'_, F> {
    /// Whether a tag of `tag_type` maps `key` to a field File info shows.
    fn is_shown(&self, tag_type: TagType, key: &str) -> bool {
        ItemKey::from_key(tag_type, key).is_some_and(self.shown)
    }

    /// A text item; values separated by NULs (ID3v2.4) are several.
    fn text(&mut self, key: &str, value: &str) {
        for value in value.split('\0').filter_map(clean) {
            let existing = self
                .items
                .iter_mut()
                .find_map(|item| match &mut item.value {
                    OtherValue::Text(values) if item.key == key => Some(values),
                    _ => None,
                });
            match existing {
                Some(values) if values.contains(&value) => {}
                Some(values) => values.push(value),
                None => self.items.push(OtherItem {
                    key: key.to_owned(),
                    value: OtherValue::Text(vec![value]),
                }),
            }
        }
    }

    /// An item that isn't text, with its size when known.
    fn binary(&mut self, key: &str, bytes: Option<usize>) {
        let item = OtherItem {
            key: key.to_owned(),
            value: OtherValue::Binary(bytes),
        };
        if !self.items.contains(&item) {
            self.items.push(item);
        }
    }

    /// ID3v2 frames: a `TXXX` or `WXXX` under its description, a comment or lyrics with a
    /// description under it (lofty maps them all to the one field), any other under its ID.
    /// Pictures are shown as the cover.
    fn id3v2(&mut self, tag: &Id3v2Tag) {
        for frame in tag {
            let id = frame.id_str();
            match frame {
                Frame::Picture(_) => {}
                Frame::UserText(frame) if is_edition(&frame.description) => {}
                Frame::UserText(frame) => {
                    let key = described(&frame.description, id);
                    if !self.is_shown(TagType::Id3v2, key) {
                        self.text(key, &frame.content);
                    }
                }
                Frame::UserUrl(frame) => {
                    let key = described(&frame.description, id);
                    if !self.is_shown(TagType::Id3v2, key) {
                        self.text(key, &frame.content);
                    }
                }
                Frame::Comment(frame) if !frame.description.is_empty() => {
                    self.text(&frame.description, &frame.content);
                }
                Frame::UnsynchronizedText(frame) if !frame.description.is_empty() => {
                    self.text(&frame.description, &frame.content);
                }
                Frame::UniqueFileIdentifier(frame) if frame.owner == MUSICBRAINZ_UFID_OWNER => {}
                _ if self.is_shown(TagType::Id3v2, id) => {}
                Frame::Text(frame) => self.text(id, &frame.value),
                Frame::Url(frame) => self.text(id, frame.url()),
                Frame::Timestamp(frame) => self.text(id, &frame.timestamp.to_string()),
                Frame::KeyValue(frame) => {
                    for (key, value) in frame.key_value_pairs.iter() {
                        self.text(id, &format!("{key}: {value}"));
                    }
                }
                Frame::Popularimeter(frame) => {
                    self.text(id, &format!("{} of 255", frame.rating));
                }
                Frame::UniqueFileIdentifier(frame) => {
                    let key = format!("{id}:{}", frame.owner);
                    match std::str::from_utf8(&frame.identifier) {
                        Ok(text) => self.text(&key, text),
                        Err(_) => self.binary(&key, Some(frame.identifier.len())),
                    }
                }
                Frame::Private(frame) => {
                    self.binary(
                        &format!("{id}:{}", frame.owner),
                        Some(frame.private_data.len()),
                    );
                }
                Frame::Binary(frame) => self.binary(id, Some(frame.data.len())),
                _ => self.binary(id, None),
            }
        }
    }

    /// Vorbis comments, by name. Pictures are kept apart from them.
    fn vorbis(&mut self, comments: &VorbisComments) {
        for (key, value) in comments.items() {
            if !is_edition(key) && !self.is_shown(TagType::VorbisComments, key) {
                self.text(key, value);
            }
        }
    }

    /// MP4 atoms: a freeform one by its name (`iTunSMPB`), any other by its four letters.
    fn ilst(&mut self, ilst: &Ilst) {
        for atom in ilst {
            let (lofty_key, key) = match atom.ident() {
                AtomIdent::Fourcc(fourcc) => {
                    // lofty reads the letters as Latin-1, so `©nam` keeps its `©`.
                    let key: String = fourcc.iter().map(|&byte| char::from(byte)).collect();
                    (key.clone(), key)
                }
                AtomIdent::Freeform { mean, name } if is_itunes_edition(mean, name) => continue,
                AtomIdent::Freeform { mean, name } => {
                    (format!("----:{mean}:{name}"), name.to_string())
                }
            };
            if self.is_shown(TagType::Mp4Ilst, &lofty_key) {
                continue;
            }
            for data in atom.data() {
                match data {
                    AtomData::UTF8(text) | AtomData::UTF16(text) => self.text(&key, text),
                    AtomData::SignedInteger(number) => self.text(&key, &number.to_string()),
                    AtomData::UnsignedInteger(number) => self.text(&key, &number.to_string()),
                    AtomData::Bool(flag) => self.text(&key, if *flag { "yes" } else { "no" }),
                    AtomData::Picture(_) => {}
                    AtomData::Unknown { data, .. } => self.binary(&key, Some(data.len())),
                }
            }
        }
    }

    /// APE items. Pictures (`Cover Art (Front)`) are shown as the cover.
    fn ape(&mut self, tag: &ApeTag) {
        for item in tag {
            let key = item.key();
            if key.to_ascii_lowercase().starts_with("cover art")
                || is_edition(key)
                || self.is_shown(TagType::Ape, key)
            {
                continue;
            }
            match item.value() {
                ItemValue::Text(text) | ItemValue::Locator(text) => self.text(key, text),
                ItemValue::Binary(data) => self.binary(key, Some(data.len())),
            }
        }
    }

    /// RIFF `INFO` items, by their four letters.
    fn riff(&mut self, list: &RiffInfoList) {
        for (key, value) in list {
            if !self.is_shown(TagType::RiffInfo, key) {
                self.text(key, value);
            }
        }
    }
}

/// Whether a key or description names the edition.
fn is_edition(key: &str) -> bool {
    key.eq_ignore_ascii_case(EDITION)
}

/// Whether an MP4 freeform atom is the edition.
fn is_itunes_edition(mean: &str, name: &str) -> bool {
    mean == ITUNES_MEAN && is_edition(name)
}

/// The first of `values` with text, trimmed; values separated by NULs (ID3v2.4) are several.
fn first<'a>(values: impl IntoIterator<Item = &'a str>) -> Option<String> {
    values
        .into_iter()
        .flat_map(|value| value.split('\0'))
        .find_map(clean)
}

/// An ID3v2 tag's edition, from its `TXXX:EDITION` frames.
fn id3v2_edition(tag: &Id3v2Tag) -> Option<String> {
    first(tag.into_iter().filter_map(|frame| match frame {
        Frame::UserText(frame) if is_edition(&frame.description) => Some(&*frame.content),
        _ => None,
    }))
}

/// An MP4 tag's edition, from its `----:com.apple.iTunes:EDITION` atoms.
fn ilst_edition(ilst: &Ilst) -> Option<String> {
    first(
        ilst.into_iter()
            .filter(|atom| {
                matches!(atom.ident(), AtomIdent::Freeform { mean, name }
                    if is_itunes_edition(mean, name))
            })
            .flat_map(Atom::data)
            .filter_map(|data| match data {
                AtomData::UTF8(text) | AtomData::UTF16(text) => Some(text.as_str()),
                _ => None,
            }),
    )
}

/// A user frame's key: its description, or its ID when it has none.
fn described<'a>(description: &'a str, id: &'a str) -> &'a str {
    if description.is_empty() {
        id
    } else {
        description
    }
}
