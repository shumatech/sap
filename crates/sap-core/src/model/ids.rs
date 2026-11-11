// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Database row IDs, one type per table so they can't be mixed up.

use std::fmt;

macro_rules! row_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub i64);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }
    };
}

row_id!(
    /// A row in `tracks`: one audio file.
    TrackId
);
row_id!(
    /// A row in `albums`: one album, merged across sources.
    AlbumId
);
row_id!(
    /// A row in `artists`.
    ArtistId
);
row_id!(
    /// A row in `sources`.
    SourceId
);
row_id!(
    /// A row in `playlists`.
    PlaylistId
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_display_as_their_number() {
        assert_eq!(TrackId(42).to_string(), "42");
        assert!(AlbumId(1) < AlbumId(2));
    }
}
