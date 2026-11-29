// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! A track's full metadata record, and where it lives.

use std::borrow::Cow;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::ReplayGain;
use super::audio::AudioProperties;
use super::ids::TrackId;
use crate::dedup::normalize;

/// Where a track lives. Tracks are identified by their source and locator, never by a bare
/// path, so that sources other than folders can be added later (DESIGN.md §4.10).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Locator {
    /// A local file.
    File(PathBuf),
}

impl Locator {
    /// The local path, if the track is a file.
    #[must_use]
    pub fn as_path(&self) -> Option<&Path> {
        match self {
            Self::File(path) => Some(path),
        }
    }
}

impl fmt::Display for Locator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(path) => path.display().fmt(f),
        }
    }
}

/// MusicBrainz identifiers from the tags.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct MusicBrainzIds {
    /// The recording: when two files both have one, it decides whether they're duplicates.
    pub recording: Option<String>,
    /// The release (one edition of an album).
    pub release: Option<String>,
    /// The release group (all editions of an album), which identifies an album across sources.
    pub release_group: Option<String>,
}

/// A track's full metadata record. Text fields hold the tags as written; empty tags are `None`.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    /// The library row, or `None` for a file outside the library (a CLI path or playlist entry).
    pub id: Option<TrackId>,
    /// Where the track lives.
    pub locator: Locator,
    /// The title.
    pub title: Option<String>,
    /// The track artist as written, for display: `Daft Punk feat. Pharrell Williams`.
    pub artist: Option<String>,
    /// Each credited artist value, in tag order. Backs the track-artist view and `artist=`.
    pub artists: Vec<String>,
    /// The album artist.
    pub album_artist: Option<String>,
    /// The album title.
    pub album: Option<String>,
    /// The release's edition label, `2015 Remaster` (DESIGN.md §3.6, *Editions*).
    pub edition: Option<String>,
    /// The genres, in tag order, each once (DESIGN.md §3.6, *Genres*).
    pub genres: Vec<String>,
    /// The (original) release year.
    pub year: Option<i32>,
    /// The track number on its disc.
    pub track_no: Option<u32>,
    /// The number of tracks on the disc.
    pub track_total: Option<u32>,
    /// The disc number.
    pub disc_no: Option<u32>,
    /// The number of discs.
    pub disc_total: Option<u32>,
    /// Whether the album has more than one disc, as far as the library knows: one of its tracks
    /// is on disc 2 or later, or its tags say there's more than one. `false` outside the library.
    pub multi_disc: bool,
    /// Whether another album of the album artist has the album's title, as far as the library
    /// knows, so its edition tells them apart (DESIGN.md §3.6, *Editions*). `false` outside the
    /// library.
    pub title_shared: bool,
    /// Whether the album is a compilation.
    pub compilation: bool,
    /// Sort tags: the track artist.
    pub sort_artist: Option<String>,
    /// Sort tags: the album artist.
    pub sort_album_artist: Option<String>,
    /// Sort tags: the album.
    pub sort_album: Option<String>,
    /// Sort tags: the title.
    pub sort_title: Option<String>,
    /// The length, if known.
    pub duration: Option<Duration>,
    /// The encoding.
    pub audio: AudioProperties,
    /// ReplayGain.
    pub replay_gain: ReplayGain,
    /// MusicBrainz identifiers.
    pub musicbrainz: MusicBrainzIds,
}

/// An album's title as shown (DESIGN.md §3.6, *Editions*): with its edition after it in
/// parentheses when `shown`, unless the title already ends with the edition in parentheses or
/// brackets (autotag's expanded editions: `Fear of the Dark (Expanded Edition)`), compared as album
/// identity compares text.
#[must_use]
pub fn with_edition<'a>(title: &'a str, edition: Option<&str>, shown: bool) -> Cow<'a, str> {
    let Some(edition) = edition.filter(|_| shown) else {
        return Cow::Borrowed(title);
    };
    let (title_key, edition_key) = (normalize(title), normalize(edition));
    let ends = [('(', ')'), ('[', ']')]
        .iter()
        .any(|(open, close)| title_key.ends_with(&format!("{open}{edition_key}{close}")));
    if ends {
        Cow::Borrowed(title)
    } else {
        Cow::Owned(format!("{title} ({edition})"))
    }
}

impl Track {
    /// A track with no tags: only where it lives and how it's encoded.
    #[must_use]
    pub fn untagged(locator: Locator, audio: AudioProperties) -> Self {
        Self {
            id: None,
            locator,
            title: None,
            artist: None,
            artists: Vec::new(),
            album_artist: None,
            album: None,
            edition: None,
            genres: Vec::new(),
            year: None,
            track_no: None,
            track_total: None,
            disc_no: None,
            disc_total: None,
            multi_disc: false,
            title_shared: false,
            compilation: false,
            sort_artist: None,
            sort_album_artist: None,
            sort_album: None,
            sort_title: None,
            duration: None,
            audio,
            replay_gain: ReplayGain::default(),
            musicbrainz: MusicBrainzIds::default(),
        }
    }

    /// The disc the track is on, a missing disc number (or 0) counted as disc 1.
    #[must_use]
    pub fn disc(&self) -> u32 {
        self.disc_no.map_or(1, |disc| disc.max(1))
    }

    /// The title to show: the title tag, or else the file name without its extension.
    #[must_use]
    pub fn display_title(&self) -> Cow<'_, str> {
        if let Some(title) = &self.title {
            return Cow::Borrowed(title);
        }
        match &self.locator {
            Locator::File(path) => path.file_stem().map_or_else(
                || Cow::Owned(path.display().to_string()),
                |stem| stem.to_string_lossy(),
            ),
        }
    }

    /// The album to show: the album tag, or else the name of the file's directory.
    #[must_use]
    pub fn display_album(&self) -> Option<Cow<'_, str>> {
        if let Some(album) = &self.album {
            return Some(Cow::Borrowed(album));
        }
        match &self.locator {
            Locator::File(path) => path
                .parent()
                .and_then(Path::file_name)
                .map(|name| name.to_string_lossy()),
        }
    }

    /// The album as shown: [`Track::display_album`] with its edition when `show_editions` is
    /// set or its title is shared ([`with_edition`]).
    #[must_use]
    pub fn shown_album(&self, show_editions: bool) -> Option<Cow<'_, str>> {
        let album = self.display_album()?;
        match self.edition.as_deref() {
            Some(edition) if show_editions || self.title_shared => Some(Cow::Owned(
                with_edition(&album, Some(edition), true).into_owned(),
            )),
            _ => Some(album),
        }
    }

    /// The artist credited with the album: the album artist, falling back to the track artist.
    #[must_use]
    pub fn album_artist_or_artist(&self) -> Option<&str> {
        self.album_artist.as_deref().or(self.artist.as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Codec;

    fn file(path: &str) -> Track {
        Track::untagged(
            Locator::File(PathBuf::from(path)),
            AudioProperties::new(Codec::Flac),
        )
    }

    #[test]
    fn untagged_files_show_their_file_and_directory_names() {
        let track = file("/music/Rush/Moving Pictures/01 Tom Sawyer.flac");
        assert_eq!(track.display_title(), "01 Tom Sawyer");
        assert_eq!(track.display_album().as_deref(), Some("Moving Pictures"));
        assert_eq!(file("/song.flac").display_album(), None);
    }

    #[test]
    fn an_edition_follows_the_title_once() {
        let shown = |title, edition: Option<&str>| with_edition(title, edition, true);
        assert_eq!(
            shown("Fear of the Dark", Some("2015 Remaster")),
            "Fear of the Dark (2015 Remaster)"
        );
        assert_eq!(shown("Fear of the Dark", None), "Fear of the Dark");
        assert_eq!(
            with_edition("Fear of the Dark", Some("2015 Remaster"), false),
            "Fear of the Dark",
            "not shown"
        );
        for title in [
            "Fear of the Dark (Expanded Edition)",
            "Fear of the Dark [Expanded Edition]",
            "Fear of the Dark (expanded  edition) ",
        ] {
            assert_eq!(shown(title, Some("Expanded Edition")), title, "not twice");
        }
        assert_eq!(
            shown("Fear of the Dark (Live)", Some("Expanded Edition")),
            "Fear of the Dark (Live) (Expanded Edition)",
            "another note in parentheses"
        );
        assert!(
            matches!(shown("Fear of the Dark", None), Cow::Borrowed(_)),
            "nothing copied when there's nothing to add"
        );
    }

    #[test]
    fn the_album_shows_its_edition_when_asked_or_when_its_title_is_shared() {
        let mut track = file("/music/Iron Maiden/fotd/1.flac");
        track.album = Some("Fear of the Dark".to_owned());
        assert_eq!(track.shown_album(true).as_deref(), Some("Fear of the Dark"));
        track.edition = Some("2015 Remaster".to_owned());
        assert_eq!(
            track.shown_album(false).as_deref(),
            Some("Fear of the Dark")
        );
        assert_eq!(
            track.shown_album(true).as_deref(),
            Some("Fear of the Dark (2015 Remaster)")
        );
        track.title_shared = true;
        assert_eq!(
            track.shown_album(false).as_deref(),
            Some("Fear of the Dark (2015 Remaster)")
        );
        track.album = None;
        assert_eq!(
            track.shown_album(false).as_deref(),
            Some("fotd (2015 Remaster)"),
            "an untagged album is its directory"
        );
    }

    #[test]
    fn tags_win_over_file_names() {
        let mut track = file("/music/x/01.flac");
        track.title = Some("Tom Sawyer".to_owned());
        track.album = Some("Moving Pictures".to_owned());
        assert_eq!(track.display_title(), "Tom Sawyer");
        assert_eq!(track.display_album().as_deref(), Some("Moving Pictures"));
    }

    #[test]
    fn the_album_artist_falls_back_to_the_track_artist() {
        let mut track = file("/a.flac");
        assert_eq!(track.album_artist_or_artist(), None);
        track.artist = Some("Daft Punk feat. Pharrell Williams".to_owned());
        assert_eq!(
            track.album_artist_or_artist(),
            Some("Daft Punk feat. Pharrell Williams")
        );
        track.album_artist = Some("Daft Punk".to_owned());
        assert_eq!(track.album_artist_or_artist(), Some("Daft Punk"));
    }

    #[test]
    fn locators_display_as_paths() {
        let locator = Locator::File(PathBuf::from("/music/a.flac"));
        assert_eq!(locator.to_string(), "/music/a.flac");
        assert_eq!(locator.as_path(), Some(Path::new("/music/a.flac")));
    }
}
