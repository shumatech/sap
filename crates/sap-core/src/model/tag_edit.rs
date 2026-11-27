// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! A change to one of a file's tags, as the tag dialogs make them (DESIGN.md §3.6a, §4.11).

use std::fmt;

/// A tag sap edits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TagField {
    /// The title.
    Title,
    /// The track artist as written (`ARTIST`, ID3 `TPE1`).
    Artist,
    /// The credited artists, when a file keeps them apart from the artist (`ARTISTS`).
    Artists,
    /// The album artist.
    AlbumArtist,
    /// The album title.
    Album,
    /// The release's edition label (`EDITION`; DESIGN.md §3.6, *Editions*).
    Edition,
    /// The genre.
    Genre,
    /// The (original) release year, as the reader takes it from the dates.
    Year,
    /// The track number on its disc.
    TrackNumber,
    /// The number of tracks on the disc.
    TrackTotal,
    /// The disc number.
    DiscNumber,
    /// The number of discs.
    DiscTotal,
}

impl TagField {
    /// Whether the field is a number: one value, a whole number from 1 (up to 9999 for a year).
    #[must_use]
    pub const fn is_number(self) -> bool {
        matches!(
            self,
            Self::Year | Self::TrackNumber | Self::TrackTotal | Self::DiscNumber | Self::DiscTotal
        )
    }

    /// The field's name as the dialogs label it.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Title => "Title",
            Self::Artist => "Artist",
            Self::Artists => "Artists",
            Self::AlbumArtist => "Album artist",
            Self::Album => "Album",
            Self::Edition => "Edition",
            Self::Genre => "Genre",
            Self::Year => "Year",
            Self::TrackNumber => "Track number",
            Self::TrackTotal => "Track total",
            Self::DiscNumber => "Disc number",
            Self::DiscTotal => "Disc total",
        }
    }
}

impl fmt::Display for TagField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// What to do with a field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TagChange {
    /// Set it to these values, in order, replacing what it had. A number field takes one.
    Set(Vec<String>),
    /// Remove it.
    Remove,
}

/// A change to one field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagEdit {
    /// The field.
    pub field: TagField,
    /// What to do with it.
    pub change: TagChange,
}

impl TagEdit {
    /// Sets `field` to `values`.
    #[must_use]
    pub fn set<S: Into<String>>(field: TagField, values: impl IntoIterator<Item = S>) -> Self {
        Self {
            field,
            change: TagChange::Set(values.into_iter().map(Into::into).collect()),
        }
    }

    /// Removes `field`.
    #[must_use]
    pub const fn remove(field: TagField) -> Self {
        Self {
            field,
            change: TagChange::Remove,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_and_labels() {
        assert_eq!(
            TagEdit::set(TagField::Genre, ["Rock", "Blues"]).change,
            TagChange::Set(vec!["Rock".to_owned(), "Blues".to_owned()])
        );
        assert_eq!(TagEdit::remove(TagField::Title).change, TagChange::Remove);
        assert_eq!(TagField::AlbumArtist.to_string(), "Album artist");
        assert!(TagField::DiscTotal.is_number());
        assert!(!TagField::Artists.is_number());
    }
}
