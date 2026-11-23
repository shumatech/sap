// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Ports: the traits sap-core's callers implement, so services can be faked in tests.

mod art;
mod clock;
mod inspect;
mod library;
mod playlist;
mod source;

pub use art::{ArtError, ArtProvider};
pub use clock::{Clock, ManualClock, SystemClock};
pub use inspect::{InspectError, Inspector};
pub use library::{
    ArtistNamed, ArtistScope, ArtistUsage, ArtistView, Browse, EditReach, LibraryError,
    LibraryRead, Located, Totals, TrackSet,
};
pub use playlist::{PlaylistRead, PlaylistTracks, PreviewLine, SkippedLine};
pub use source::{
    CancelToken, Capabilities, ChangeToken, Listing, MediaStream, SkipReason, Skipped, SourceError,
    SourceInfo, SourceItem, SourceProvider, StreamOpener,
};
