// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! What `Ctrl-T` runs in a tag dialog (DESIGN.md §3.6b): the dialog's tracks with their other
//! copies, then one run of the track command for each file, or one of the album command for each
//! directory of each album, with the values a run gets as environment variables.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use sap_core::model::{AlbumId, AlbumRow, Track, TrackId};
use sap_core::ports::{ArtistScope, Browse, LibraryError, LibraryRead, TrackSet};
use sap_core::text::{count_noun, natural_cmp};
use sap_ui::views::tilde;

/// The variables a run gets, in the order they're set (DESIGN.md §3.6b). Those a run has no
/// value for are unset, so none is taken from sap's own environment.
pub(crate) const VARIABLES: [&str; 8] = [
    "path",
    "filename",
    "dirname",
    "title",
    "artist",
    "album",
    "albumartist",
    "year",
];

/// What a tag dialog is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommandTarget {
    /// *Edit track*'s track.
    Track(TrackId),
    /// *Edit album*'s album: all of its tracks.
    Album(AlbumId),
    /// *Rename artist*'s artist, as the Artists view lists it: an album artist's albums, or a
    /// track artist's tracks.
    Artist(ArtistScope),
}

/// The commands set in the config, empty for none.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Commands<'a> {
    /// `library.track_command`.
    pub track: &'a str,
    /// `library.album_command`.
    pub album: &'a str,
}

impl Commands<'_> {
    /// The command `Ctrl-T` runs on `target`, and whether it's the album command: an album or
    /// artist takes the album command first; a track takes only the track command.
    fn pick(&self, target: CommandTarget) -> Option<(&str, bool)> {
        let set = |command: &str| !command.trim().is_empty();
        match target {
            CommandTarget::Track(_) => set(self.track).then_some((self.track, false)),
            CommandTarget::Album(_) | CommandTarget::Artist(_) if set(self.album) => {
                Some((self.album, true))
            }
            CommandTarget::Album(_) | CommandTarget::Artist(_) => {
                set(self.track).then_some((self.track, false))
            }
        }
    }

    /// Whether `Ctrl-T` would run anything on `target`.
    pub(crate) fn apply(&self, target: CommandTarget) -> bool {
        self.pick(target).is_some()
    }
}

/// One run of a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Run {
    /// Where it runs, and its `$dirname`.
    pub directory: PathBuf,
    /// Its `"$@"`: the track's file, or the album's files in the directory in disc and track
    /// order.
    pub files: Vec<PathBuf>,
    /// Each of [`VARIABLES`], with its value or `None` to unset it.
    pub env: Vec<(&'static str, Option<OsString>)>,
    /// What the line before it says, after the count: the file, or the directory and how many
    /// files.
    pub label: String,
}

/// Everything `Ctrl-T` runs, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommandPlan {
    /// The command, for `sh -c`.
    pub command: String,
    /// The runs.
    pub runs: Vec<Run>,
    /// The dialog's tracks, each with its copies counted once.
    pub tracks: usize,
    /// Their files, copies included.
    pub files: usize,
    /// The directories the files are in.
    pub directories: usize,
}

/// An album's values for the album command.
#[derive(Debug, Clone, Default)]
struct AlbumValues {
    title: String,
    artist: String,
    year: Option<i32>,
}

impl From<&AlbumRow> for AlbumValues {
    fn from(row: &AlbumRow) -> Self {
        Self {
            title: row.title.clone(),
            artist: row.artist.clone(),
            year: row.year,
        }
    }
}

impl CommandPlan {
    /// What `Ctrl-T` runs on `target` with `commands`, read from `library`; `None` when no
    /// command applies or there's nothing to run on. Labels show paths under `home` with `~`.
    ///
    /// # Errors
    ///
    /// The library can't be read.
    pub(crate) fn new(
        target: CommandTarget,
        commands: Commands<'_>,
        library: &dyn LibraryRead,
        home: &Path,
    ) -> Result<Option<Self>, LibraryError> {
        let Some((command, per_directory)) = commands.pick(target) else {
            return Ok(None);
        };
        let mut plan = Self {
            command: command.to_owned(),
            runs: Vec::new(),
            tracks: 0,
            files: 0,
            directories: 0,
        };
        let mut directories = HashSet::new();
        for (album, tracks) in albums(target, library)? {
            let ids: Vec<TrackId> = tracks.iter().filter_map(|track| track.id).collect();
            plan.tracks += ids.len();
            let files = library
                .with_copies(&ids)?
                .into_iter()
                .filter(|track| track.locator.as_path().is_some());
            for (directory, files) in by_directory(files) {
                plan.files += files.len();
                directories.insert(directory.clone());
                if per_directory {
                    plan.runs.push(album_run(&directory, &files, &album, home));
                } else {
                    plan.runs
                        .extend(files.iter().map(|track| track_run(track, home)));
                }
            }
        }
        plan.directories = directories.len();
        Ok((!plan.runs.is_empty()).then_some(plan))
    }
}

/// `target`'s albums, each with its values and its tracks as the dialog has them (the preferred
/// copies). A track's album values aren't needed: it gets the track command.
fn albums(
    target: CommandTarget,
    library: &dyn LibraryRead,
) -> Result<Vec<(AlbumValues, Vec<Track>)>, LibraryError> {
    let browse = Browse::default();
    match target {
        CommandTarget::Track(track) => {
            let tracks = library.tracks(&TrackSet::Tracks(vec![track]), &browse)?;
            Ok(vec![(AlbumValues::default(), tracks)])
        }
        CommandTarget::Album(album) => {
            let set = TrackSet::Album {
                album,
                artist: ArtistScope::All,
            };
            let tracks = library.tracks(&set, &browse)?;
            let values = album_values(album, &tracks, library)?;
            Ok(vec![(values, tracks)])
        }
        CommandTarget::Artist(scope) => library
            .albums(scope, &browse)?
            .iter()
            .map(|row| {
                let set = TrackSet::Album {
                    album: row.id,
                    artist: scope,
                };
                Ok((AlbumValues::from(row), library.tracks(&set, &browse)?))
            })
            .collect(),
    }
}

/// `album`'s values as the Library shows them, found under its album artist; its first track's
/// tags if it isn't there.
fn album_values(
    album: AlbumId,
    tracks: &[Track],
    library: &dyn LibraryRead,
) -> Result<AlbumValues, LibraryError> {
    let Some(first) = tracks.first() else {
        return Ok(AlbumValues::default());
    };
    if let Some(located) = first.id.map(|id| library.locate(id)).transpose()?.flatten() {
        let scope = ArtistScope::AlbumArtist(located.album_artist);
        if let Some(row) = library
            .albums(scope, &Browse::default())?
            .iter()
            .find(|row| row.id == album)
        {
            return Ok(AlbumValues::from(row));
        }
    }
    Ok(AlbumValues {
        title: first.album.clone().unwrap_or_default(),
        artist: first.album_artist.clone().unwrap_or_default(),
        year: first.year,
    })
}

/// `tracks` by directory, the directories in natural order and each one's tracks in disc and
/// track order.
fn by_directory(tracks: impl Iterator<Item = Track>) -> Vec<(PathBuf, Vec<Track>)> {
    let mut directories: BTreeMap<PathBuf, Vec<Track>> = BTreeMap::new();
    for track in tracks {
        let directory = path(&track)
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        directories.entry(directory).or_default().push(track);
    }
    let mut directories: Vec<(PathBuf, Vec<Track>)> = directories.into_iter().collect();
    directories.sort_by(|(a, _), (b, _)| natural_path_cmp(a, b));
    for (_, tracks) in &mut directories {
        tracks.sort_by(|a, b| {
            let key = |track: &Track| (track.disc(), track.track_no.is_none(), track.track_no);
            key(a)
                .cmp(&key(b))
                .then_with(|| natural_path_cmp(path(a), path(b)))
        });
    }
    directories
}

fn natural_path_cmp(a: &Path, b: &Path) -> Ordering {
    natural_cmp(&a.to_string_lossy(), &b.to_string_lossy())
}

/// A track's file; only files are planned.
fn path(track: &Track) -> &Path {
    track.locator.as_path().unwrap_or_else(|| Path::new(""))
}

/// A tag's value, set and empty when the tags don't have it.
fn value(tag: Option<&str>) -> OsString {
    tag.unwrap_or_default().into()
}

/// A year, empty when there's none.
fn year(year: Option<i32>) -> OsString {
    year.map(|year| year.to_string()).unwrap_or_default().into()
}

/// The track command's run on `track`'s file.
fn track_run(track: &Track, home: &Path) -> Run {
    let path = path(track);
    let directory = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let values = [
        Some(path.as_os_str().to_owned()),
        Some(path.file_name().unwrap_or_default().to_owned()),
        Some(directory.as_os_str().to_owned()),
        Some(value(track.title.as_deref())),
        Some(value(track.artist.as_deref())),
        Some(value(track.album.as_deref())),
        Some(value(track.album_artist.as_deref())),
        Some(year(track.year)),
    ];
    Run {
        files: vec![path.to_owned()],
        env: VARIABLES.into_iter().zip(values).collect(),
        label: tilde(path, home),
        directory,
    }
}

/// The album command's run on `album`'s `files` in `directory`.
fn album_run(directory: &Path, files: &[Track], album: &AlbumValues, home: &Path) -> Run {
    let values = [
        None,
        None,
        Some(directory.as_os_str().to_owned()),
        None,
        None,
        Some(album.title.clone().into()),
        Some(album.artist.clone().into()),
        Some(year(album.year)),
    ];
    let count = u64::try_from(files.len()).unwrap_or(u64::MAX);
    Run {
        directory: directory.to_owned(),
        files: files.iter().map(|track| path(track).to_owned()).collect(),
        env: VARIABLES.into_iter().zip(values).collect(),
        label: format!(
            "{} · {}",
            tilde(directory, home),
            count_noun(count, "file", "files")
        ),
    }
}

#[cfg(test)]
mod tests;
