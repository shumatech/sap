// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! ID3v2 (the main tag of MP3, AAC, WAV and AIFF files, and one some FLAC files carry) and
//! ID3v1 (beside ID3v2 in old MP3 and AAC files).

use std::borrow::Cow;

use lofty::TextEncoding;
use lofty::id3::v1::{GENRES, Id3v1Tag};
use lofty::id3::v2::{
    Frame, FrameId, Id3v2Tag, Id3v2Version, TextInformationFrame, TimestampFrame, upgrade_v3,
};
use lofty::tag::items::Timestamp;
use lofty::tag::{Accessor as _, ItemKey, TagType};

use super::{JOINED, Key, NativeTag, Numbers, Pair, pair_text};
use crate::tags::normalize;
use crate::tags::other::EDITION;

/// What an ID3v2 frame holds, by lofty's mapping: a text or date frame by its id (a 2.3 id as
/// the 2.4 one it became: `TYER` is `TDRC`), a user text frame (`TXXX`) by its description, which
/// for the edition is `EDITION` in any case.
fn frame_key(frame: &Frame<'_>) -> Option<Key> {
    match frame {
        Frame::UserText(text) if text.description.eq_ignore_ascii_case(EDITION) => {
            Some(Key::Edition)
        }
        Frame::UserText(text) => {
            ItemKey::from_key(TagType::Id3v2, &text.description).map(Key::Item)
        }
        Frame::Text(_) | Frame::Timestamp(_) => {
            let id = frame.id_str();
            ItemKey::from_key(TagType::Id3v2, upgrade_v3(id).unwrap_or(id)).map(Key::Item)
        }
        _ => None,
    }
}

/// ID3v2.3's other parts of the recording date, which `TDRC` stands for in 2.4: they go with a
/// new date.
const RECORDING_PARTS: [&str; 3] = ["TDAT", "TIME", "TRDA"];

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
    fn values(&self, key: Key) -> Vec<String> {
        let mut values = Vec::new();
        let frames: &[Frame<'_>] = self;
        for frame in frames {
            if frame_key(frame) != Some(key) {
                continue;
            }
            match frame {
                Frame::Text(text) => {
                    values.extend(text.value.split(ID3_SEPARATOR).map(str::to_owned));
                }
                Frame::UserText(text) => {
                    values.extend(text.content.split(ID3_SEPARATOR).map(str::to_owned));
                }
                Frame::Timestamp(date) => values.push(date.timestamp.to_string()),
                _ => {}
            }
        }
        values
    }

    fn replace(&mut self, key: Key, values: &[String]) -> bool {
        let Some(name) = key.usual(TagType::Id3v2) else {
            return false;
        };
        let old = self.iter().find_map(|frame| match frame {
            Frame::Text(text) if frame_key(frame) == Some(key) => Some(text.encoding),
            _ => None,
        });
        let recording = key == ItemKey::RecordingDate.into();
        self.retain(|frame| {
            frame_key(frame) != Some(key)
                && !(recording && RECORDING_PARTS.contains(&frame.id_str()))
        });
        if values.is_empty() {
            return true;
        }
        // A date is a timestamp frame, which lofty also writes as 2.3's `TYER` and `TORY`.
        if matches!(key, Key::Item(key) if key.is_timestamp()) {
            let year = values.iter().find_map(|value| normalize::year_of(value));
            let Some(year) = year.and_then(|year| u16::try_from(year).ok()) else {
                return true;
            };
            let timestamp = Timestamp {
                year,
                ..Timestamp::default()
            };
            let id = FrameId::Valid(Cow::Owned(name.to_owned()));
            let frame = TimestampFrame::new(id, TextEncoding::Latin1, timestamp);
            self.insert(Frame::Timestamp(frame));
            return true;
        }
        // Several genres in ID3v2.3 are one value joined with `; `: lofty would write the nulls
        // as `(Rock)Blues`, the form of ID3v1 genre numbers, which other players show as it is.
        let text = if key == ItemKey::Genre.into() && self.original_version() == Id3v2Version::V3 {
            values.join(JOINED)
        } else {
            values.join(&ID3_SEPARATOR.to_string())
        };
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
        let Some(text) = pair_text(numbers) else {
            return;
        };
        let frame = TextInformationFrame::new(id.into_owned(), TextEncoding::Latin1, text);
        self.insert(Frame::Text(frame));
    }
}

/// ID3v1's fixed fields: title, artist and album of 30 bytes each (lofty cuts them to fit), a
/// year, a track number, and a genre from the list of 192.
impl NativeTag for Id3v1Tag {
    fn values(&self, key: Key) -> Vec<String> {
        let Key::Item(key) = key else {
            return Vec::new();
        };
        let value = match key {
            ItemKey::TrackTitle => self.title.clone(),
            ItemKey::TrackArtist => self.artist.clone(),
            ItemKey::AlbumTitle => self.album.clone(),
            ItemKey::Year => self.year.map(|year| year.to_string()),
            ItemKey::Genre => self
                .genre
                .and_then(|genre| GENRES.get(usize::from(genre)))
                .map(|&genre| genre.to_owned()),
            _ => None,
        };
        value.into_iter().collect()
    }

    /// A genre not on the list can't be kept, so the old one goes.
    fn replace(&mut self, key: Key, values: &[String]) -> bool {
        let Key::Item(key) = key else {
            return false;
        };
        let text = (!values.is_empty()).then(|| values.join(JOINED));
        match key {
            ItemKey::TrackTitle => self.title = text,
            ItemKey::TrackArtist => self.artist = text,
            ItemKey::AlbumTitle => self.album = text,
            ItemKey::Year => {
                self.year = values
                    .iter()
                    .find_map(|value| normalize::year_of(value))
                    .and_then(|year| u16::try_from(year).ok());
            }
            ItemKey::Genre => {
                self.genre = values.first().and_then(|genre| {
                    let index = GENRES
                        .iter()
                        .position(|known| known.eq_ignore_ascii_case(genre));
                    index.and_then(|index| u8::try_from(index).ok())
                });
            }
            _ => return false,
        }
        true
    }

    fn numbers(&self, pair: Pair) -> Numbers {
        match pair {
            Pair::Track => (self.track_number.map(u32::from).filter(|&n| n > 0), None),
            Pair::Disc => (None, None),
        }
    }

    /// Only the track number has a place; it's one byte.
    fn set_numbers(&mut self, pair: Pair, (number, _): Numbers) {
        if pair == Pair::Track {
            self.track_number = number.and_then(|number| u8::try_from(number).ok());
        }
    }
}
