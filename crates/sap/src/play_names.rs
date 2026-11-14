// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Playlists by name on the command line (DESIGN.md §3.16 *Playlist names*): `sap "Road Trip"`
//! and `-p Rock` find a listed playlist by the name the Playlists view shows, its file's name
//! without the extension.
//!
//! The name matches exactly, else ignoring case and accents, as sap's searches do. A name
//! ending in a playlist's extension (`Rock.flt`) matches only that kind, by its name without
//! it. A name that matches more than one playlist is refused, naming their files.

use std::path::{Path, PathBuf};

use sap_core::model::PlaylistKind;
use sap_core::text::fold;
use sap_ui::views::tilde;

/// Why a name found no playlist to play.
#[derive(Debug, PartialEq, Eq)]
pub enum Unmatched {
    /// No listed playlist is called that.
    Nothing,
    /// More than one is: their files.
    Many(Vec<PathBuf>),
}

/// The file of the playlist `name` names among the listed `files`.
///
/// # Errors
///
/// No playlist is called `name`, or more than one is.
pub fn find<'a>(name: &str, files: &'a [PathBuf]) -> Result<&'a Path, Unmatched> {
    let (wanted, kind) = match PlaylistKind::of(Path::new(name)) {
        Some(kind) => (
            name.rsplit_once('.').map_or(name, |(stem, _)| stem),
            Some(kind),
        ),
        None => (name, None),
    };
    let candidates: Vec<(&Path, String)> = files
        .iter()
        .filter(|file| kind.is_none() || PlaylistKind::of(file) == kind)
        .filter_map(|file| {
            let stem = file.file_stem()?.to_string_lossy().into_owned();
            Some((file.as_path(), stem))
        })
        .collect();
    let exact: Vec<&Path> = candidates
        .iter()
        .filter(|(_, stem)| stem == wanted)
        .map(|(file, _)| *file)
        .collect();
    if !exact.is_empty() {
        return one(exact);
    }
    let wanted = fold(wanted);
    one(candidates
        .iter()
        .filter(|(_, stem)| fold(stem) == wanted)
        .map(|(file, _)| *file)
        .collect())
}

fn one(found: Vec<&Path>) -> Result<&Path, Unmatched> {
    match found[..] {
        [] => Err(Unmatched::Nothing),
        [file] => Ok(file),
        _ => Err(Unmatched::Many(
            found.into_iter().map(Path::to_path_buf).collect(),
        )),
    }
}

/// What's said when `name` found no playlist: as an ITEM (`item`) that's no file or folder
/// either, or as a `-p` name. Files are shown under `home` with `~`.
#[must_use]
pub fn unmatched_text(name: &str, item: bool, unmatched: &Unmatched, home: &Path) -> String {
    match unmatched {
        Unmatched::Nothing if item => format!("{name}: no such file, folder or playlist"),
        Unmatched::Nothing => format!("{name}: no playlist is called that"),
        Unmatched::Many(files) => {
            let files: Vec<String> = files.iter().map(|file| tilde(file, home)).collect();
            let hint = if PlaylistKind::of(Path::new(name)).is_some() {
                "give the file"
            } else {
                "give the file, or the name with its extension"
            };
            format!(
                "{name}: {} playlists are called that ({}); {hint}",
                files.len(),
                files.join(", ")
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(paths: &[&str]) -> Vec<PathBuf> {
        paths.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn a_name_matches_exactly_before_ignoring_case() {
        let listed = files(&[
            "/p/Road Trip.m3u8",
            "/p/rock.m3u",
            "/p/ROCK.flt",
            "/p/Björk.m3u",
        ]);
        assert_eq!(
            find("Road Trip", &listed),
            Ok(Path::new("/p/Road Trip.m3u8"))
        );
        assert_eq!(
            find("road trip", &listed),
            Ok(Path::new("/p/Road Trip.m3u8"))
        );
        assert_eq!(
            find("rock", &listed),
            Ok(Path::new("/p/rock.m3u")),
            "exact first"
        );
        assert_eq!(
            find("Rock", &listed),
            Err(Unmatched::Many(files(&["/p/rock.m3u", "/p/ROCK.flt"]))),
            "two that match ignoring case"
        );
        assert_eq!(find("bjork", &listed), Ok(Path::new("/p/Björk.m3u")));
        assert_eq!(
            find("Road", &listed),
            Err(Unmatched::Nothing),
            "the whole name"
        );
        assert_eq!(find("Rock", &[]), Err(Unmatched::Nothing), "nothing listed");
    }

    #[test]
    fn two_kinds_or_two_folders_are_refused_and_an_extension_picks_a_kind() {
        let listed = files(&[
            "/p/Rock.m3u8",
            "/p/Rock.flt",
            "/p/Jazz.m3u",
            "/elsewhere/Jazz.m3u",
            "/p/Mr. Big.m3u",
        ]);
        assert_eq!(
            find("Rock", &listed),
            Err(Unmatched::Many(files(&["/p/Rock.m3u8", "/p/Rock.flt"])))
        );
        assert_eq!(find("Rock.flt", &listed), Ok(Path::new("/p/Rock.flt")));
        assert_eq!(find("rock.FLT", &listed), Ok(Path::new("/p/Rock.flt")));
        assert_eq!(
            find("Rock.m3u", &listed),
            Ok(Path::new("/p/Rock.m3u8")),
            "m3u and m3u8 are one kind"
        );
        assert_eq!(
            find("Jazz.m3u", &listed),
            Err(Unmatched::Many(files(&[
                "/p/Jazz.m3u",
                "/elsewhere/Jazz.m3u"
            ])))
        );
        assert_eq!(find("Jazz.flt", &listed), Err(Unmatched::Nothing));
        assert_eq!(
            find("Mr. Big", &listed),
            Ok(Path::new("/p/Mr. Big.m3u")),
            "not an extension"
        );
    }

    #[test]
    fn what_is_said_when_a_name_finds_nothing_to_play() {
        let home = Path::new("/home/me");
        assert_eq!(
            unmatched_text("Rok", true, &Unmatched::Nothing, home),
            "Rok: no such file, folder or playlist"
        );
        assert_eq!(
            unmatched_text("Rok", false, &Unmatched::Nothing, home),
            "Rok: no playlist is called that"
        );
        let many = Unmatched::Many(files(&[
            "/home/me/Music/Playlists/Rock.m3u8",
            "/home/me/Music/Playlists/Rock.flt",
        ]));
        assert_eq!(
            unmatched_text("Rock", true, &many, home),
            "Rock: 2 playlists are called that (~/Music/Playlists/Rock.m3u8, \
             ~/Music/Playlists/Rock.flt); give the file, or the name with its extension"
        );
        let many = Unmatched::Many(files(&["/home/me/Jazz.m3u", "/srv/Jazz.m3u"]));
        assert_eq!(
            unmatched_text("Jazz.m3u", false, &many, home),
            "Jazz.m3u: 2 playlists are called that (~/Jazz.m3u, /srv/Jazz.m3u); give the file"
        );
    }
}
