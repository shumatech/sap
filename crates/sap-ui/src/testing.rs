// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! What the component and screen tests share: a [`ViewCtx`] and what it borrows, and tracks.

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use sap_core::filter::TermKind;
use sap_core::model::{
    AlbumId, AlbumRow, ArtistId, ArtistRow, AudioProperties, BitrateMode, Codec, FilterEntry,
    Locator, PlaylistEntry, PlaylistId, PlaylistInfo, PlaylistKind, SourceRow, Track, TrackId,
    TrackRow,
};
use sap_core::ports::{
    ArtistNamed, ArtistScope, ArtistUsage, ArtistView, Browse, ChangeToken, EditReach,
    LibraryError, LibraryRead, Located, PlaylistRead, PlaylistTracks, Totals, TrackSet,
};
use sap_core::queue::{PlayQueue, QueueOp};
use sap_core::status::{PlayState, PlayerStatus};

use ratatui::layout::Position;

use crate::component::{Scan, TagWrite, UiState, ViewCtx};
use crate::keymap::Keymap;
use crate::theme::{Icons, Theme};
use crate::toast::Toasts;
use crate::widgets::ListState;

/// An album of a [`FakeLibrary`].
#[derive(Debug, Clone)]
struct FakeAlbum {
    id: AlbumId,
    artist: ArtistId,
    title: String,
    year: Option<i32>,
    edition: Option<String>,
}

/// A track of a [`FakeLibrary`].
#[derive(Debug, Clone)]
struct FakeTrack {
    row: TrackRow,
    album: AlbumId,
    /// Who's credited, for the track-artist view.
    artists: Vec<ArtistId>,
}

/// A library in memory, for the Library view's tests: [`FakeLibrary::default`] is empty, and
/// [`FakeLibrary::mockup`] holds the DESIGN.md §3.6 mockups' artists. It sorts the way the real
/// one does, and can be made to fail.
#[derive(Debug, Default)]
pub(crate) struct FakeLibrary {
    artists: Vec<(ArtistId, String)>,
    albums: Vec<FakeAlbum>,
    tracks: Vec<FakeTrack>,
    /// Every read fails while set.
    pub(crate) fail: bool,
    /// How many reads there were.
    pub(crate) reads: Cell<usize>,
    /// The filters remembered, newest first.
    pub(crate) history: Vec<String>,
    /// The sources, in priority order.
    pub(crate) sources: Vec<SourceRow>,
    /// Tracks whose source can't write tags.
    pub(crate) read_only: Vec<TrackId>,
    /// Artists no tag names, as a made-up *Various Artists*.
    pub(crate) made_up: Vec<ArtistId>,
}

/// The format of the mockups' tracks.
pub(crate) fn flac() -> AudioProperties {
    AudioProperties {
        bit_depth: Some(16),
        sample_rate: Some(44_100),
        ..AudioProperties::new(Codec::Flac)
    }
}

impl FakeLibrary {
    /// The mockups' library: five artists, *Daft Punk feat. Pharrell Williams* credited on one
    /// track, and a second copy of *Wish You Were Here*.
    pub(crate) fn mockup() -> Self {
        let mut library = Self::default();
        library.add(
            "Led Zeppelin",
            "Led Zeppelin IV",
            1971,
            &[(1, "Black Dog", 296), (4, "Stairway to Heaven", 482)],
        );
        library.add(
            "Led Zeppelin",
            "Physical Graffiti",
            1975,
            &[(1, "Custard Pie", 253), (8, "Kashmir", 517)],
        );
        library.add(
            "Pink Floyd",
            "Meddle",
            1971,
            &[(1, "One of These Days", 357), (6, "Echoes", 1411)],
        );
        library.add(
            "Pink Floyd",
            "The Dark Side of the Moon",
            1973,
            &[(2, "Breathe (In the Air)", 163), (4, "Time", 413)],
        );
        let wish = library.add(
            "Pink Floyd",
            "Wish You Were Here",
            1975,
            &[
                (1, "Shine On You Crazy Diamond (Parts I–V)", 818),
                (2, "Welcome to the Machine", 451),
                (3, "Have a Cigar", 308),
                (4, "Wish You Were Here", 334),
                (5, "Shine On You Crazy Diamond (Parts VI–IX)", 749),
            ],
        );
        library.tracks[wish + 3].row.alternates = 1;
        for track in &mut library.tracks[wish..wish + 5] {
            track.row.genres = vec!["Progressive Rock".to_owned()];
        }
        library.add(
            "Pink Floyd",
            "Animals",
            1977,
            &[(2, "Dogs", 1023), (4, "Sheep", 620)],
        );
        library.add(
            "Rush",
            "Moving Pictures",
            1981,
            &[(1, "Tom Sawyer", 276), (3, "YYZ", 266)],
        );
        library.add(
            "The Who",
            "Who's Next",
            1971,
            &[(1, "Baba O'Riley", 300), (8, "Won't Get Fooled Again", 512)],
        );
        let lucky = library.add(
            "Daft Punk",
            "Random Access Memories",
            2013,
            &[(1, "Give Life Back to Music", 274), (8, "Get Lucky", 369)],
        );
        let guest = library.artist("Daft Punk feat. Pharrell Williams");
        let track = &mut library.tracks[lucky + 1];
        track.row.artist = Some("Daft Punk feat. Pharrell Williams".to_owned());
        track.artists = vec![guest];
        library
    }

    /// The artist called `name`, added if it's new.
    fn artist(&mut self, name: &str) -> ArtistId {
        if let Some((id, _)) = self.artists.iter().find(|(_, known)| known == name) {
            return *id;
        }
        let id = ArtistId(i64::try_from(self.artists.len()).unwrap_or(i64::MAX) + 1);
        self.artists.push((id, name.to_owned()));
        id
    }

    /// Adds an album of `tracks` (number, title, seconds), returning where its first track is.
    pub(crate) fn add(
        &mut self,
        artist: &str,
        title: &str,
        year: i32,
        tracks: &[(u32, &str, u64)],
    ) -> usize {
        let artist = self.artist(artist);
        let album = AlbumId(i64::try_from(self.albums.len()).unwrap_or(i64::MAX) + 1);
        self.albums.push(FakeAlbum {
            id: album,
            artist,
            title: title.to_owned(),
            year: Some(year),
            edition: None,
        });
        let first = self.tracks.len();
        for &(number, name, seconds) in tracks {
            let id = TrackId(i64::try_from(self.tracks.len()).unwrap_or(i64::MAX) + 1);
            self.tracks.push(FakeTrack {
                row: TrackRow {
                    id,
                    title: name.to_owned(),
                    artist: None,
                    album: title.to_owned(),
                    edition: None,
                    title_shared: false,
                    album_year: Some(year),
                    year: Some(year),
                    genres: Vec::new(),
                    disc_no: None,
                    multi_disc: false,
                    track_no: Some(number),
                    duration: Some(Duration::from_secs(seconds)),
                    audio: flac(),
                    alternates: 0,
                },
                album,
                artists: vec![artist],
            });
        }
        first
    }

    /// Gives the album at `album` (where its first track is, as [`FakeLibrary::add`] returns
    /// it) an edition, on its row and its tracks'.
    pub(crate) fn set_edition(&mut self, album: usize, edition: &str) {
        let id = self.tracks[album].album;
        for fake in self.albums.iter_mut().filter(|fake| fake.id == id) {
            fake.edition = Some(edition.to_owned());
        }
        for track in self.tracks.iter_mut().filter(|track| track.album == id) {
            track.row.edition = Some(edition.to_owned());
        }
    }

    /// Gives the track called `title` a year of its own.
    pub(crate) fn set_year(&mut self, title: &str, year: i32) {
        for track in &mut self.tracks {
            if track.row.title == title {
                track.row.year = Some(year);
            }
        }
    }

    /// Credits the track called `title` to `artist`, shown beside the title as one that isn't
    /// the album artist.
    pub(crate) fn set_artist(&mut self, title: &str, artist: &str) {
        for track in &mut self.tracks {
            if track.row.title == title {
                track.row.artist = Some(artist.to_owned());
            }
        }
    }

    /// Gives the track called `title` this encoding.
    pub(crate) fn set_audio(&mut self, title: &str, audio: &AudioProperties) {
        for track in &mut self.tracks {
            if track.row.title == title {
                track.row.audio = audio.clone();
            }
        }
    }

    /// Gives the track called `title` these genres.
    pub(crate) fn set_genres(&mut self, title: &str, genres: &[&str]) {
        for track in &mut self.tracks {
            if track.row.title == title {
                track.row.genres = genres.iter().map(|&genre| genre.to_owned()).collect();
            }
        }
    }

    /// Puts the track called `title` on `disc`, and marks its album's tracks multi-disc when one
    /// is past disc 1, as the library does.
    pub(crate) fn set_disc(&mut self, title: &str, disc: Option<u32>) {
        let Some(album) = self
            .tracks
            .iter()
            .find(|t| t.row.title == title)
            .map(|t| t.album)
        else {
            return;
        };
        for track in &mut self.tracks {
            if track.row.title == title {
                track.row.disc_no = disc;
            }
        }
        let multi = self
            .tracks
            .iter()
            .any(|track| track.album == album && track.row.disc() > 1);
        for track in &mut self.tracks {
            if track.album == album {
                track.row.multi_disc = multi;
            }
        }
    }

    /// Takes every track's credits away, as if no file had an artist tag.
    pub(crate) fn uncredit(&mut self) {
        for track in &mut self.tracks {
            track.artists.clear();
        }
    }

    /// Removes the album called `title`, and its tracks.
    pub(crate) fn remove_album(&mut self, title: &str) {
        let ids: Vec<AlbumId> = self
            .albums
            .iter()
            .filter(|album| album.title == title)
            .map(|album| album.id)
            .collect();
        self.albums.retain(|album| !ids.contains(&album.id));
        self.tracks.retain(|track| !ids.contains(&track.album));
    }

    fn read(&self) -> Result<(), LibraryError> {
        self.reads.set(self.reads.get() + 1);
        if self.fail {
            Err(LibraryError::new(std::io::Error::other("disk I/O error")))
        } else {
            Ok(())
        }
    }

    /// Whether another album of `id`'s artist has its title, as the library works it out.
    fn title_shared(&self, id: AlbumId) -> bool {
        let album = self.album(id);
        self.albums.iter().any(|other| {
            other.id != id && other.artist == album.artist && other.title == album.title
        })
    }

    fn album(&self, id: AlbumId) -> &FakeAlbum {
        self.albums
            .iter()
            .find(|album| album.id == id)
            .unwrap_or_else(|| panic!("no album {id:?}"))
    }

    fn name(&self, id: ArtistId) -> &str {
        self.artists
            .iter()
            .find(|(known, _)| *known == id)
            .map_or("", |(_, name)| name)
    }

    /// The tracks in `scope`.
    /// The tracks in `scope` that pass `browse`'s filter. Only bare words filter here: a track
    /// passes when its title, album or album artist contains every one, ignoring case.
    fn in_scope<'a>(
        &'a self,
        scope: ArtistScope,
        browse: &'a Browse,
    ) -> impl Iterator<Item = &'a FakeTrack> {
        self.tracks.iter().filter(move |track| {
            let in_scope = match scope {
                ArtistScope::All => true,
                ArtistScope::AlbumArtist(artist) => self.album(track.album).artist == artist,
                ArtistScope::TrackArtist(artist) => track.artists.contains(&artist),
            };
            in_scope && self.passes(track, browse)
        })
    }

    fn passes(&self, track: &FakeTrack, browse: &Browse) -> bool {
        let album = self.album(track.album);
        let text = format!(
            "{} {} {}",
            track.row.title,
            album.title,
            self.name(album.artist)
        )
        .to_lowercase();
        browse.filter.terms.iter().all(|term| match &term.kind {
            TermKind::Word(word) => text.contains(&word.to_lowercase()) != term.negated,
            TermKind::Compare { .. } => true,
        })
    }

    fn set<'a>(&'a self, set: &TrackSet, browse: &'a Browse) -> Vec<&'a FakeTrack> {
        let order = |track: &&FakeTrack| (track.row.disc(), track.row.track_no);
        match set {
            TrackSet::Album { album, artist } => {
                let mut tracks: Vec<&FakeTrack> = self
                    .in_scope(*artist, browse)
                    .filter(|track| track.album == *album)
                    .collect();
                tracks.sort_by_key(order);
                tracks
            }
            TrackSet::AllAlbums(scope) => {
                let mut tracks: Vec<&FakeTrack> = self.in_scope(*scope, browse).collect();
                tracks.sort_by(|a, b| {
                    let (x, y) = (self.album(a.album), self.album(b.album));
                    (x.year, &x.title, order(a)).cmp(&(y.year, &y.title, order(b)))
                });
                tracks
            }
            TrackSet::Tracks(ids) => ids
                .iter()
                .filter_map(|id| self.tracks.iter().find(|track| track.row.id == *id))
                .collect(),
        }
    }
}

/// `name` as it sorts: without a leading "The".
fn sort_name(name: &str) -> String {
    name.strip_prefix("The ").unwrap_or(name).to_lowercase()
}

impl LibraryRead for FakeLibrary {
    fn sources(&self) -> Result<Vec<SourceRow>, LibraryError> {
        self.read()?;
        Ok(self.sources.clone())
    }

    fn artists(&self, view: ArtistView, browse: &Browse) -> Result<Vec<ArtistRow>, LibraryError> {
        self.read()?;
        let mut rows: Vec<ArtistRow> = self
            .artists
            .iter()
            .filter_map(|&(id, ref name)| {
                let scope = match view {
                    ArtistView::Album => ArtistScope::AlbumArtist(id),
                    ArtistView::Track => ArtistScope::TrackArtist(id),
                };
                let tracks: Vec<&FakeTrack> = self.in_scope(scope, browse).collect();
                let mut albums: Vec<AlbumId> = tracks.iter().map(|track| track.album).collect();
                albums.sort_unstable();
                albums.dedup();
                (!tracks.is_empty()).then(|| ArtistRow {
                    id,
                    name: name.clone(),
                    album_count: albums.len() as u64,
                    track_count: tracks.len() as u64,
                    duration: tracks.iter().filter_map(|track| track.row.duration).sum(),
                })
            })
            .collect();
        rows.sort_by_key(|row| sort_name(&row.name));
        Ok(rows)
    }

    fn albums(&self, scope: ArtistScope, browse: &Browse) -> Result<Vec<AlbumRow>, LibraryError> {
        self.read()?;
        let mut rows: Vec<(String, AlbumRow)> = self
            .albums
            .iter()
            .filter_map(|album| {
                let tracks: Vec<&FakeTrack> = self
                    .in_scope(scope, browse)
                    .filter(|track| track.album == album.id)
                    .collect();
                let artist = self.name(album.artist);
                (!tracks.is_empty()).then(|| {
                    let row = AlbumRow {
                        id: album.id,
                        artist: artist.to_owned(),
                        title: album.title.clone(),
                        edition: album.edition.clone(),
                        title_shared: self.title_shared(album.id),
                        year: album.year,
                        track_count: tracks.len() as u64,
                        duration: tracks.iter().filter_map(|track| track.row.duration).sum(),
                    };
                    (sort_name(artist), row)
                })
            })
            .collect();
        // Same-titled albums of a year: no edition first, as the library sorts them.
        if scope == ArtistScope::All {
            rows.sort_by(|(a, x), (b, y)| (a, x.year, &x.edition).cmp(&(b, y.year, &y.edition)));
        } else {
            rows.sort_by(|(_, x), (_, y)| (x.year, &x.edition).cmp(&(y.year, &y.edition)));
        }
        Ok(rows.into_iter().map(|(_, row)| row).collect())
    }

    fn track_rows(&self, set: &TrackSet, browse: &Browse) -> Result<Vec<TrackRow>, LibraryError> {
        self.read()?;
        Ok(self
            .set(set, browse)
            .into_iter()
            .map(|track| TrackRow {
                title_shared: self.title_shared(track.album),
                ..track.row.clone()
            })
            .collect())
    }

    fn tracks(&self, set: &TrackSet, browse: &Browse) -> Result<Vec<Track>, LibraryError> {
        self.read()?;
        Ok(self
            .set(set, browse)
            .into_iter()
            .map(|track| {
                let row = &track.row;
                let album = self.album(track.album);
                let path = format!(
                    "/music/{}/{}/{}.flac",
                    self.name(album.artist),
                    row.album,
                    row.title
                );
                Track {
                    id: Some(row.id),
                    title: Some(row.title.clone()),
                    artist: Some(
                        row.artist
                            .clone()
                            .unwrap_or_else(|| self.name(album.artist).to_owned()),
                    ),
                    album_artist: Some(self.name(album.artist).to_owned()),
                    album: Some(row.album.clone()),
                    edition: row.edition.clone(),
                    title_shared: self.title_shared(track.album),
                    artists: track
                        .artists
                        .iter()
                        .map(|&id| self.name(id).to_owned())
                        .collect(),
                    genres: row.genres.clone(),
                    year: row.year,
                    track_no: row.track_no,
                    disc_no: row.disc_no,
                    duration: row.duration,
                    ..Track::untagged(Locator::File(path.into()), row.audio.clone())
                }
            })
            .collect())
    }

    fn file_state(&self, _locator: &Locator) -> Result<Option<ChangeToken>, LibraryError> {
        self.read()?;
        Ok(None)
    }

    fn filter_history(&self) -> Result<Vec<String>, LibraryError> {
        self.read()?;
        Ok(self.history.clone())
    }

    fn locate(&self, id: TrackId) -> Result<Option<Located>, LibraryError> {
        self.read()?;
        Ok(self
            .tracks
            .iter()
            .find(|track| track.row.id == id)
            .map(|track| Located {
                album_artist: self.album(track.album).artist,
                album: track.album,
                artists: track.artists.clone(),
            }))
    }

    /// A track's copies are its row's alternates.
    fn edit_reach(&self, tracks: &[TrackId]) -> Result<EditReach, LibraryError> {
        self.read()?;
        let found: Vec<&FakeTrack> = self
            .tracks
            .iter()
            .filter(|track| tracks.contains(&track.row.id))
            .collect();
        Ok(EditReach {
            files: found
                .iter()
                .map(|track| 1 + usize::try_from(track.row.alternates).unwrap_or(0))
                .sum(),
            writable: !found.is_empty()
                && found
                    .iter()
                    .all(|track| !self.read_only.contains(&track.row.id)),
        })
    }

    /// The fake has no copies: just the tracks.
    fn with_copies(&self, tracks: &[TrackId]) -> Result<Vec<Track>, LibraryError> {
        self.tracks(&TrackSet::Tracks(tracks.to_vec()), &Browse::default())
    }

    /// Every track under the artist or crediting it names it, unless it's one of `made_up`.
    fn artist_usage(&self, artist: ArtistId) -> Result<ArtistUsage, LibraryError> {
        self.read()?;
        if self.made_up.contains(&artist) {
            return Ok(ArtistUsage::default());
        }
        let naming: Vec<&FakeTrack> = self
            .tracks
            .iter()
            .filter(|track| {
                self.album(track.album).artist == artist || track.artists.contains(&artist)
            })
            .collect();
        Ok(ArtistUsage {
            tracks: naming.len(),
            files: naming
                .iter()
                .map(|track| 1 + usize::try_from(track.row.alternates).unwrap_or(0))
                .sum(),
            writable: naming
                .iter()
                .all(|track| !self.read_only.contains(&track.row.id)),
        })
    }

    fn artist_named(&self, name: &str) -> Result<Option<ArtistNamed>, LibraryError> {
        self.read()?;
        let name = name.trim().to_lowercase();
        Ok(self
            .artists
            .iter()
            .find(|(_, other)| other.to_lowercase() == name)
            .map(|&(id, ref name)| ArtistNamed {
                id,
                name: name.clone(),
                albums: self
                    .albums
                    .iter()
                    .filter(|album| album.artist == id)
                    .count(),
            }))
    }

    fn totals(
        &self,
        view: ArtistView,
        scope: ArtistScope,
        browse: &Browse,
    ) -> Result<Totals, LibraryError> {
        let artists = match scope {
            ArtistScope::All => self.artists(view, browse)?.len() as u64,
            _ => 1,
        };
        let albums = self.albums(scope, browse)?.len() as u64;
        let tracks: Vec<&FakeTrack> = self.in_scope(scope, browse).collect();
        Ok(Totals {
            artists,
            albums,
            tracks: tracks.len() as u64,
            duration: tracks.iter().filter_map(|track| track.row.duration).sum(),
        })
    }
}

/// Playlists in memory, for the Playlists view's tests: each listed with its entries. It can be
/// made to fail, and counts its reads.
#[derive(Debug, Default)]
pub(crate) struct FakePlaylists {
    /// The playlists, in the order listed, with their entries.
    pub(crate) playlists: Vec<(PlaylistInfo, Vec<PlaylistEntry>)>,
    /// Every read fails while set.
    pub(crate) fail: bool,
    /// How many times the list was read.
    pub(crate) lists: Cell<usize>,
    /// How many times a playlist's entries were read.
    pub(crate) previews: Cell<usize>,
    /// The files in the playlist directory that aren't listed, by name.
    pub(crate) unlisted: Vec<(String, PathBuf)>,
    /// The filter playlists' filters, by playlist.
    pub(crate) filters: Vec<(PlaylistId, Vec<FilterEntry>)>,
}

impl FakePlaylists {
    fn read(&self) -> Result<(), LibraryError> {
        if self.fail {
            Err(LibraryError::new(std::io::Error::other("disk I/O error")))
        } else {
            Ok(())
        }
    }

    fn find(&self, playlist: PlaylistId) -> Result<&[PlaylistEntry], LibraryError> {
        self.read()?;
        self.playlists
            .iter()
            .find(|(info, _)| info.id == playlist)
            .map(|(_, entries)| entries.as_slice())
            .ok_or_else(|| LibraryError::new(std::io::Error::other("not found")))
    }
}

impl PlaylistRead for FakePlaylists {
    fn list(&self) -> Result<Vec<PlaylistInfo>, LibraryError> {
        self.lists.set(self.lists.get() + 1);
        self.read()?;
        Ok(self
            .playlists
            .iter()
            .map(|(info, _)| info.clone())
            .collect())
    }

    fn file_named(&self, name: &str, kind: PlaylistKind) -> Option<PathBuf> {
        let listed = self.playlists.iter().find_map(|(info, _)| {
            info.file
                .clone()
                .filter(|_| !info.elsewhere && info.kind == kind && info.name == name)
        });
        listed.or_else(|| {
            self.unlisted
                .iter()
                .find(|(unlisted, path)| {
                    unlisted == name && PlaylistKind::of(path).unwrap_or_default() == kind
                })
                .map(|(_, path)| path.clone())
        })
    }

    fn entries(&self, playlist: PlaylistId) -> Result<Vec<PlaylistEntry>, LibraryError> {
        self.previews.set(self.previews.get() + 1);
        self.find(playlist).map(<[PlaylistEntry]>::to_vec)
    }

    fn filters(&self, playlist: PlaylistId) -> Result<Vec<FilterEntry>, LibraryError> {
        self.previews.set(self.previews.get() + 1);
        self.find(playlist)?;
        Ok(self
            .filters
            .iter()
            .find(|(id, _)| *id == playlist)
            .map(|(_, filters)| filters.clone())
            .unwrap_or_default())
    }

    fn tracks(&self, playlist: PlaylistId) -> Result<PlaylistTracks, LibraryError> {
        let tracks: Vec<Option<Track>> = self
            .find(playlist)?
            .iter()
            .map(|entry| {
                let mut track = Track::untagged(
                    Locator::File(PathBuf::from(format!("/music/{}.flac", entry.title))),
                    flac(),
                );
                track.id = entry.track;
                track.title = Some(entry.title.clone());
                track.artist.clone_from(&entry.artist);
                track.duration = entry.duration;
                Some(track)
            })
            .collect();
        Ok(PlaylistTracks {
            starts: (0..tracks.len()).collect(),
            tracks,
            skipped: Vec::new(),
        })
    }
}

/// Everything a [`ViewCtx`] borrows.
pub(crate) struct World {
    pub(crate) queue: PlayQueue,
    pub(crate) status: PlayerStatus,
    pub(crate) theme: Theme,
    pub(crate) icons: Icons,
    pub(crate) keymap: Keymap,
    pub(crate) ui: UiState,
    pub(crate) library: FakeLibrary,
    pub(crate) library_version: u64,
    pub(crate) playlists: FakePlaylists,
    pub(crate) playlists_version: u64,
    /// The time views see.
    pub(crate) now: Instant,
    /// The date and time views see.
    pub(crate) wall: SystemTime,
    /// The scans under way.
    pub(crate) scans: Vec<Scan>,
    /// Tag edits being written.
    pub(crate) tag_write: Option<TagWrite>,
    /// The toast showing, and the errors so far.
    pub(crate) toasts: Toasts,
    /// What Settings shows.
    pub(crate) settings: Vec<crate::views::SettingRow>,
    /// `library.track_command`.
    pub(crate) track_command: String,
    /// `library.album_command`.
    pub(crate) album_command: String,
}

impl World {
    pub(crate) fn new() -> Self {
        Self {
            queue: PlayQueue::new(),
            status: PlayerStatus::default(),
            theme: Theme::default(),
            icons: Icons::default(),
            keymap: Keymap::defaults(),
            ui: UiState::default(),
            library: FakeLibrary::default(),
            library_version: 0,
            playlists: FakePlaylists::default(),
            playlists_version: 0,
            now: Instant::now(),
            wall: SystemTime::UNIX_EPOCH + Duration::from_hours(500_000),
            scans: Vec::new(),
            tag_write: None,
            toasts: Toasts::default(),
            settings: Vec::new(),
            track_command: String::new(),
            album_command: String::new(),
        }
    }

    /// With two tracks queued and the first playing.
    pub(crate) fn playing() -> Self {
        let mut world = Self::new();
        let mut track = Track::untagged(
            Locator::File("/music/Rush/Moving Pictures/01 Tom Sawyer.flac".into()),
            AudioProperties::new(Codec::Flac),
        );
        track.title = Some("Tom Sawyer".into());
        track.artist = Some("Rush".into());
        track.album = Some("Moving Pictures".into());
        track.year = Some(1981);
        track.track_no = Some(1);
        let other = Track {
            title: Some("Red Barchetta".into()),
            ..track.clone()
        };
        let ids = world
            .queue
            .apply(QueueOp::Append(vec![Arc::new(track), Arc::new(other)]));
        world.play(0, Duration::from_secs(62));
        world.status.entry = Some(ids[0]);
        world.status.duration = Some(Duration::from_secs(276));
        world
    }

    /// With the §3.7 mockup's twelve tracks queued and nothing playing.
    pub(crate) fn queued() -> Self {
        let mut world = Self::new();
        world.queue.apply(QueueOp::Append(
            queue_tracks().into_iter().map(Arc::new).collect(),
        ));
        world
    }

    /// Plays the entry at `index`, `position` in.
    pub(crate) fn play(&mut self, index: usize, position: Duration) {
        let entry = &self.queue.entries()[index];
        let (id, duration) = (entry.id, entry.track.duration);
        self.queue.set_current(Some(id));
        self.status = PlayerStatus {
            state: PlayState::Playing,
            entry: Some(id),
            position,
            duration,
            volume: 80,
            muted: false,
        };
    }

    pub(crate) fn ctx(&self) -> ViewCtx<'_> {
        ViewCtx {
            queue: &self.queue,
            status: &self.status,
            playing: self.status.entry.and_then(|id| self.queue.get(id)),
            library: &self.library,
            library_version: self.library_version,
            playlists: &self.playlists,
            playlists_version: self.playlists_version,
            theme: &self.theme,
            icons: &self.icons,
            keymap: &self.keymap,
            ui: &self.ui,
            art: None,
            now: self.now,
            wall: self.wall,
            scans: &self.scans,
            tag_write: self.tag_write,
            toasts: &self.toasts,
            settings: &self.settings,
            commands: crate::intent::Commands {
                track: &self.track_command,
                album: &self.album_command,
            },
            version: "0.1.0 (1a2b3c4-dirty)",
        }
    }
}

/// The §3.7 mockup's queue.
pub(crate) fn queue_tracks() -> Vec<Track> {
    let flac = flac();
    let mp3 = AudioProperties {
        bitrate_kbps: Some(245),
        bitrate_mode: BitrateMode::Variable,
        sample_rate: Some(44_100),
        ..AudioProperties::new(Codec::Mp3)
    };
    let album = |artist: &str, album: &str, year: i32, genre: &str, audio: &AudioProperties| {
        let (artist, album, genre, audio) = (
            artist.to_owned(),
            album.to_owned(),
            genre.to_owned(),
            audio.clone(),
        );
        move |number: u32, title: &str, seconds: u64| {
            let path = format!("/music/{artist}/{album}/{number:02} {title}.flac");
            Track {
                title: Some(title.to_owned()),
                artist: Some(artist.clone()),
                album: Some(album.clone()),
                year: Some(year),
                genres: vec![genre.clone()],
                track_no: Some(number),
                duration: Some(Duration::from_secs(seconds)),
                ..Track::untagged(Locator::File(path.into()), audio.clone())
            }
        }
    };
    let floyd = album(
        "Pink Floyd",
        "The Dark Side of the Moon",
        1973,
        "Progressive Rock",
        &mp3,
    );
    let rush = album("Rush", "Moving Pictures", 1981, "Rock", &flac);
    let zeppelin = album("Led Zeppelin", "Physical Graffiti", 1975, "Rock", &flac);
    let houses = album("Led Zeppelin", "Houses of the Holy", 1973, "Rock", &flac);
    let parsons = album(
        "The Alan Parsons Project",
        "Eye in the Sky",
        1982,
        "Progressive Rock",
        &flac,
    );
    vec![
        floyd(1, "Speak to Me", 73),
        floyd(2, "Breathe (In the Air)", 163),
        floyd(3, "On the Run", 216),
        floyd(4, "Time", 413),
        rush(1, "Tom Sawyer", 276),
        rush(2, "Red Barchetta", 370),
        rush(3, "YYZ", 266),
        rush(4, "Limelight", 261),
        zeppelin(2, "Kashmir", 517),
        zeppelin(5, "Ten Years Gone", 392),
        houses(2, "The Song Remains the Same (missing)", 329),
        parsons(1, "Sirius / Eye in the Sky", 385),
    ]
}

/// A cell of the row at `position` in `list`, as its last draw put it: the first, scanning
/// down then across. Panics when it wasn't drawn.
pub(crate) fn row_cell(list: &ListState, position: usize) -> Position {
    (0..120)
        .flat_map(|y| (0..240).map(move |x| Position::new(x, y)))
        .find(|&at| list.row_at(at) == Some(position))
        .unwrap_or_else(|| panic!("row {position} isn't drawn"))
}
