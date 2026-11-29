// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The domain model: IDs, tracks, encodings, artwork keys, list rows and what a file holds.

mod audio;
mod file_info;
mod ids;
mod replay_gain;
mod rows;
mod tag_edit;
mod track;

pub use audio::{AacProfile, AudioProperties, BitrateMode, Channels, Codec};
pub use file_info::{
    Container, FileInfo, InfoField, OtherItem, OtherValue, PictureInfo, PictureKind, TagFormat,
};
pub use ids::{AlbumId, ArtistId, PlaylistId, SourceId, TrackId};
pub use replay_gain::{AppliedGain, GainMode, GainSource, ReplayGain};
pub use rows::{
    AlbumRow, ArtKey, ArtistRow, FilterEntry, GenericArt, PlaylistEntry, PlaylistInfo,
    PlaylistKind, SourceRow, SourceStatus, TrackRow,
};
pub use tag_edit::{TagChange, TagEdit, TagField};
pub use track::{Locator, MusicBrainzIds, Track, with_edition};
