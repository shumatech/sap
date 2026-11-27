// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The album each of a directory's tracks goes in: the artist it goes under (DESIGN.md §3.6,
//! "Which artist?") and its year (§4.7, *Album identity*).

use std::collections::HashMap;

use sap_core::dedup::{edition_key, normalize};
use sap_core::model::Track;

/// The album artist of a compilation, or of an album whose tracks have different artists and no
/// album artist tag.
pub const VARIOUS_ARTISTS: &str = "Various Artists";

/// The artist an album goes under, with the sort name to use for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlbumArtist {
    /// The name, as written in the tags. Empty when no track says who the artist is.
    pub name: String,
    /// The sort name from the sort tags, if any.
    pub sort_name: Option<String>,
}

impl AlbumArtist {
    fn new(name: &str, sort_name: Option<&String>) -> Self {
        Self {
            name: name.to_owned(),
            sort_name: sort_name.cloned(),
        }
    }

    fn various() -> Self {
        Self::new(VARIOUS_ARTISTS, None)
    }
}

/// The album a track goes in, as its directory says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackAlbum {
    /// The artist the album goes under.
    pub artist: AlbumArtist,
    /// The album's year: its latest track's, since an album comes out no earlier than its
    /// newest song. A compilation's tracks often carry each song's own year.
    pub year: Option<i32>,
}

/// The album of each of `tracks`, which are one directory's tracks (DESIGN.md §3.6, §4.7).
///
/// "The album" is the tracks with the same album title (or, untagged, the directory name) and
/// edition in the same directory, since that's the only grouping available before an album artist
/// is known.
/// Its year is the latest of its tracks' years. For each track, the artist is:
///
/// 1. Its own album artist tag.
/// 2. Otherwise the album's album artist tag, the most common one if several tracks have one, so
///    a track missing the tag stays with its album.
/// 3. Otherwise *Various Artists* if any track has the compilation flag or the tracks' artists
///    differ, and the artist if they agree. Tracks with no artist tag don't count, and an album
///    with no artist at all goes under the empty name.
#[must_use]
pub fn resolve(tracks: &[Track]) -> Vec<TrackAlbum> {
    let mut albums: HashMap<(String, String), Vec<usize>> = HashMap::new();
    for (index, track) in tracks.iter().enumerate() {
        let title = track.display_album().unwrap_or_default();
        let key = (normalize(&title), edition_key(track.edition.as_deref()));
        albums.entry(key).or_default().push(index);
    }
    let mut resolved: Vec<Option<TrackAlbum>> = vec![None; tracks.len()];
    for indices in albums.values() {
        let album: Vec<&Track> = indices.iter().map(|&index| &tracks[index]).collect();
        let fallback = fallback(&album);
        let year = album.iter().filter_map(|track| track.year).max();
        for &index in indices {
            let track = &tracks[index];
            let artist = match &track.album_artist {
                Some(name) => AlbumArtist::new(name, track.sort_album_artist.as_ref()),
                None => fallback.clone(),
            };
            resolved[index] = Some(TrackAlbum { artist, year });
        }
    }
    resolved.into_iter().flatten().collect()
}

/// The album artist for an album's tracks that have no album artist tag.
fn fallback(album: &[&Track]) -> AlbumArtist {
    if let Some(tagged) = most_common(album.iter().filter_map(|track| {
        track
            .album_artist
            .as_deref()
            .map(|name| (name, track.sort_album_artist.as_ref()))
    })) {
        return tagged;
    }
    if album.iter().any(|track| track.compilation) {
        return AlbumArtist::various();
    }
    let mut artists = album.iter().filter_map(|track| {
        track
            .artist
            .as_deref()
            .map(|name| (name, track.sort_artist.as_ref()))
    });
    let Some((first, sort_name)) = artists.next() else {
        return AlbumArtist::new("", None);
    };
    let key = normalize(first);
    if artists.all(|(name, _)| normalize(name) == key) {
        AlbumArtist::new(first, sort_name)
    } else {
        AlbumArtist::various()
    }
}

/// The most common name by normalized spelling, keeping the first spelling and sort name seen.
/// Ties go to the one seen first.
fn most_common<'a>(
    names: impl Iterator<Item = (&'a str, Option<&'a String>)>,
) -> Option<AlbumArtist> {
    let mut counts: Vec<(String, AlbumArtist, usize)> = Vec::new();
    for (name, sort_name) in names {
        let key = normalize(name);
        match counts.iter_mut().find(|(seen, _, _)| *seen == key) {
            Some((_, _, count)) => *count += 1,
            None => counts.push((key, AlbumArtist::new(name, sort_name), 1)),
        }
    }
    let best = counts.iter().map(|(_, _, count)| *count).max()?;
    counts
        .into_iter()
        .find(|(_, _, count)| *count == best)
        .map(|(_, artist, _)| artist)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::track;

    fn names(tracks: &[Track]) -> Vec<String> {
        resolve(tracks)
            .into_iter()
            .map(|album| album.artist.name)
            .collect()
    }

    #[test]
    fn each_edition_in_a_directory_is_its_own_album() {
        let tracks: Vec<Track> = vec![
            track("/m/fotd/1.flac")
                .artist("Iron Maiden")
                .album("Fear of the Dark")
                .year(1992)
                .into(),
            track("/m/fotd/2.flac")
                .artist("Bruce Dickinson")
                .album("Fear of the Dark")
                .edition("2015 Remaster")
                .year(2015)
                .into(),
        ];
        let resolved = resolve(&tracks);
        assert_eq!(resolved[0].year, Some(1992), "not the remaster's year");
        assert_eq!(resolved[1].year, Some(2015));
        assert_eq!(resolved[1].artist.name, "Bruce Dickinson", "its own artist");
    }

    #[test]
    fn the_album_artist_tag_wins() {
        let tracks: Vec<Track> = vec![
            track("/m/ram/1.flac")
                .artist("Daft Punk feat. Pharrell Williams")
                .album_artist("Daft Punk")
                .album("Random Access Memories")
                .into(),
            track("/m/ram/2.flac")
                .artist("Daft Punk")
                .album_artist("Daft Punk")
                .album("Random Access Memories")
                .compilation()
                .into(),
        ];
        assert_eq!(names(&tracks), ["Daft Punk", "Daft Punk"]);
    }

    #[test]
    fn untagged_tracks_follow_their_album() {
        let tracks: Vec<Track> = vec![
            track("/m/a/1.flac")
                .artist("Guest")
                .album_artist("Band")
                .album("A")
                .into(),
            track("/m/a/2.flac").artist("Other").album("A").into(),
            track("/m/a/3.flac")
                .artist("Band")
                .album_artist("band")
                .album("a")
                .into(),
        ];
        assert_eq!(names(&tracks), ["Band", "Band", "band"]);
    }

    #[test]
    fn one_artist_is_the_album_artist() {
        let tracks: Vec<Track> = vec![
            track("/m/nev/1.flac")
                .artist("Nirvana")
                .sort_names("Nirvana", "Nirvana")
                .album("Nevermind")
                .into(),
            track("/m/nev/2.flac")
                .artist("NIRVANA")
                .album("Nevermind")
                .into(),
            track("/m/nev/3.flac").album("Nevermind").into(),
        ];
        let resolved = resolve(&tracks);
        assert!(resolved.iter().all(|album| album.artist.name == "Nirvana"));
        assert_eq!(resolved[0].artist.sort_name.as_deref(), Some("Nirvana"));
    }

    #[test]
    fn different_artists_or_the_flag_make_various_artists() {
        let mixed: Vec<Track> = vec![
            track("/m/now/1.flac").artist("A").album("Now 100").into(),
            track("/m/now/2.flac").artist("B").album("Now 100").into(),
        ];
        assert_eq!(names(&mixed), [VARIOUS_ARTISTS, VARIOUS_ARTISTS]);
        let flagged: Vec<Track> = vec![
            track("/m/hits/1.flac")
                .artist("A")
                .album("Hits")
                .compilation()
                .into(),
            track("/m/hits/2.flac").artist("A").album("Hits").into(),
        ];
        assert_eq!(names(&flagged), [VARIOUS_ARTISTS, VARIOUS_ARTISTS]);
    }

    #[test]
    fn albums_in_one_directory_resolve_separately() {
        let tracks: Vec<Track> = vec![
            track("/m/mixed/1.flac").artist("A").album("One").into(),
            track("/m/mixed/2.flac").artist("B").album("Two").into(),
            track("/m/mixed/3.flac").artist("C").album("Two").into(),
            track("/m/mixed/4.flac").artist("D").into(),
            track("/m/mixed/5.flac").into(),
        ];
        assert_eq!(
            names(&tracks),
            ["A", VARIOUS_ARTISTS, VARIOUS_ARTISTS, "D", "D"]
        );
    }

    #[test]
    fn no_artist_at_all_is_the_empty_name() {
        let tracks: Vec<Track> = vec![track("/m/x/1.flac").into()];
        assert_eq!(names(&tracks), [""]);
        assert_eq!(resolve(&[]), Vec::<TrackAlbum>::new());
    }

    fn years(tracks: &[Track]) -> Vec<Option<i32>> {
        resolve(tracks)
            .into_iter()
            .map(|album| album.year)
            .collect()
    }

    #[test]
    fn an_album_is_dated_by_its_latest_track() {
        let tracks: Vec<Track> = [1986, 1980, 1976, 1986, 1981]
            .into_iter()
            .enumerate()
            .map(|(n, year)| {
                track(&format!("/m/wmw/{n}.m4a"))
                    .artist("AC/DC")
                    .album("Who Made Who")
                    .year(year)
                    .into()
            })
            .chain([track("/m/wmw/5.m4a")
                .artist("AC/DC")
                .album("Who Made Who")
                .into()])
            .collect();
        assert_eq!(years(&tracks), [Some(1986); 6], "an undated track too");
    }

    #[test]
    fn albums_in_one_directory_are_dated_separately() {
        let tracks: Vec<Track> = vec![
            track("/m/x/1.flac").album("One").year(1970).into(),
            track("/m/x/2.flac").album("Two").year(1990).into(),
            track("/m/x/3.flac").album("one").year(1972).into(),
            track("/m/x/4.flac").album("Three").into(),
        ];
        assert_eq!(years(&tracks), [Some(1972), Some(1990), Some(1972), None]);
    }
}
