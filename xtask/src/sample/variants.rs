// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The variants derived from the copied albums: transcodes, a second source, retagged copies,
//! artwork layouts and synthetic files for scan performance. Every input is a copy inside the
//! sample library, never a file in the music folder.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};

use super::config::{Variants, artist_of, sort_name};
use super::{Builder, copy_file, id3};
use crate::tools;

pub(super) fn build(builder: &mut Builder, variants: &Variants) -> Result<()> {
    transcodes(builder, variants)?;
    overlap(builder, variants)?;
    retags(builder, variants)?;
    art_layouts(builder, variants)?;
    scale(builder, variants)
}

/// A transcode target in `formats/`.
struct Format {
    dir: &'static str,
    description: &'static str,
    extension: &'static str,
    codec: &'static [&'static str],
    /// Whether the container can hold the embedded cover through ffmpeg.
    art: bool,
    /// Only the first track, to keep the library small.
    one_track: bool,
}

const FORMATS: &[Format] = &[
    Format {
        dir: "flac",
        description: "FLAC 16-bit transcodes.",
        extension: "flac",
        codec: &["-c:a", "flac", "-sample_fmt", "s16"],
        art: true,
        one_track: false,
    },
    Format {
        dir: "flac-24-96",
        description: "FLAC 24-bit/96 kHz upsampled transcode (first track only).",
        extension: "flac",
        codec: &[
            "-c:a",
            "flac",
            "-sample_fmt",
            "s32",
            "-bits_per_raw_sample",
            "24",
            "-ar",
            "96000",
        ],
        art: true,
        one_track: true,
    },
    Format {
        dir: "alac",
        description: "ALAC transcodes.",
        extension: "m4a",
        codec: &["-c:a", "alac", "-sample_fmt", "s16p"],
        art: true,
        one_track: false,
    },
    Format {
        dir: "mp3-320",
        description: "MP3 CBR 320 kbps transcodes.",
        extension: "mp3",
        codec: &["-c:a", "libmp3lame", "-b:a", "320k"],
        art: true,
        one_track: false,
    },
    Format {
        dir: "mp3-v0",
        description: "MP3 VBR (LAME V0) transcodes.",
        extension: "mp3",
        codec: &["-c:a", "libmp3lame", "-q:a", "0"],
        art: true,
        one_track: false,
    },
    Format {
        dir: "opus",
        description: "Opus 160 kbps transcodes (cover file only).",
        extension: "opus",
        codec: &["-c:a", "libopus", "-b:a", "160k"],
        art: false,
        one_track: false,
    },
    Format {
        dir: "vorbis",
        description: "Ogg Vorbis quality 6 transcodes (cover file only).",
        extension: "ogg",
        codec: &["-c:a", "libvorbis", "-q:a", "6"],
        art: false,
        one_track: false,
    },
];

const FLAC: &[&str] = &["-c:a", "flac", "-sample_fmt", "s16"];

fn transcodes(builder: &mut Builder, variants: &Variants) -> Result<()> {
    let album = &variants.transcode;
    for format in FORMATS {
        let dir = builder.tree(&format!("formats/{}", format.dir), format.description)?;
        let limit = if format.one_track { 1 } else { variants.tracks };
        for track in builder.tracks(album, limit)? {
            let output = named(&dir, album, &track, format.extension)?;
            transcode(&track, format.codec, format.art, &output)?;
        }
        copy_cover(builder, album, &dir)?;
    }
    Ok(())
}

fn overlap(builder: &mut Builder, variants: &Variants) -> Result<()> {
    let dir = builder.tree(
        "overlap",
        "A second source with FLAC copies of the first tracks of some albums, for duplicate \
         resolution against music/.",
    )?;
    for album in &variants.overlap {
        for track in builder.tracks(album, variants.tracks)? {
            transcode(&track, FLAC, true, &named(&dir, album, &track, "flac")?)?;
        }
        copy_cover(builder, album, &dir)?;
    }
    Ok(())
}

fn retags(builder: &mut Builder, variants: &Variants) -> Result<()> {
    let tracks = variants.tracks;
    let no_album_artist = ["-metadata", "album_artist="];

    let dir = builder.tree("tags/no-album-artist", "Album artist removed.")?;
    for track in builder.tracks(&variants.retag, tracks)? {
        retag(
            &track,
            &no_album_artist,
            &same_name(&dir, &variants.retag, &track)?,
        )?;
    }

    let dir = builder.tree(
        "tags/compilation-flag",
        "A compilation with the compilation flag and no album artist.",
    )?;
    for track in builder.tracks(&variants.compilation, tracks)? {
        let args = ["-metadata", "album_artist=", "-metadata", "compilation=1"];
        retag(
            &track,
            &args,
            &same_name(&dir, &variants.compilation, &track)?,
        )?;
    }

    let dir = builder.tree(
        "tags/compilation-no-flag",
        "A compilation with neither the compilation flag nor an album artist.",
    )?;
    for track in builder.tracks(&variants.compilation, tracks)? {
        retag(
            &track,
            &no_album_artist,
            &same_name(&dir, &variants.compilation, &track)?,
        )?;
    }

    // ffmpeg can't write MP4 sort tags, so these are FLAC with Vorbis comments.
    let dir = builder.tree("tags/sort", "FLAC with ARTISTSORT and ALBUMARTISTSORT.")?;
    let sort = sort_name(artist_of(&variants.sort)).context("no sort name")?;
    for track in builder.tracks(&variants.sort, tracks)? {
        let output = named(&dir, &variants.sort, &track, "flac")?;
        transcode(&track, FLAC, true, &output)?;
        metaflac(
            &[
                format!("--set-tag=ARTISTSORT={sort}"),
                format!("--set-tag=ALBUMARTISTSORT={sort}"),
            ],
            &output,
        )?;
    }

    let dir = builder.tree(
        "tags/multi-value",
        "FLAC with a second ARTIST value, \"Guest Artist\".",
    )?;
    for track in builder.tracks(&variants.retag, tracks)? {
        let output = named(&dir, &variants.retag, &track, "flac")?;
        transcode(&track, FLAC, true, &output)?;
        metaflac(&["--set-tag=ARTIST=Guest Artist".to_owned()], &output)?;
    }

    let dir = builder.tree("tags/none", "No tags and no embedded art at all.")?;
    for track in builder.tracks(&variants.retag, tracks)? {
        let output = same_name(&dir, &variants.retag, &track)?;
        let args = [
            "-map",
            "0:a",
            "-c",
            "copy",
            "-map_metadata",
            "-1",
            "-fflags",
            "+bitexact",
        ];
        ffmpeg(&track, &args, &output)?;
    }
    Ok(())
}

fn art_layouts(builder: &mut Builder, variants: &Variants) -> Result<()> {
    let album = &variants.retag;
    let tracks = builder.tracks(album, variants.tracks)?;
    let cover = builder.cover(album);

    // (tree, description, keep embedded art, add cover.jpg)
    let layouts = [
        ("art/both", "Embedded art and a cover.jpg.", true, true),
        (
            "art/embedded-only",
            "Embedded art and no cover file.",
            true,
            false,
        ),
        (
            "art/file-only",
            "A cover.jpg and no embedded art.",
            false,
            true,
        ),
        (
            "art/none",
            "Neither embedded art nor a cover file.",
            false,
            false,
        ),
    ];
    for (tree, description, embedded, file) in layouts {
        let dir = builder.tree(tree, description)?;
        for track in &tracks {
            let output = same_name(&dir, album, track)?;
            if embedded {
                copy_file(track, &output)?;
            } else {
                strip_art(track, &[], &output)?;
            }
        }
        if file {
            copy_cover(builder, album, &dir)?;
        }
    }

    let dir = builder.tree(
        "art/multi-disc",
        "Tracks split into CD1/ and CD2/ with disc numbers, no embedded art, and the cover.jpg \
         in the album folder above them.",
    )?;
    let half = tracks.len().div_ceil(2);
    for (index, track) in tracks.iter().enumerate() {
        let disc = if index < half { 1 } else { 2 };
        let output = dir
            .join(album)
            .join(format!("CD{disc}"))
            .join(file_name(track)?);
        strip_art(
            track,
            &["-metadata".into(), format!("disc={disc}/2")],
            &output,
        )?;
    }
    if let Some(cover) = &cover {
        copy_file(cover, &dir.join(album).join("cover.jpg"))?;
    }

    let dir = builder.tree(
        "art/artist-image",
        "An artist.jpg in the artist folder, with the album below it.",
    )?;
    for track in &tracks {
        copy_file(track, &same_name(&dir, album, track)?)?;
    }
    copy_cover(builder, album, &dir)?;
    let artist_image = dir.join(artist_of(album)).join("artist.jpg");
    tools::output(
        "ffmpeg",
        [
            OsStr::new("-nostdin"),
            OsStr::new("-hide_banner"),
            OsStr::new("-loglevel"),
            OsStr::new("error"),
            OsStr::new("-f"),
            OsStr::new("lavfi"),
            OsStr::new("-i"),
            OsStr::new("testsrc2=s=400x400"),
            OsStr::new("-frames:v"),
            OsStr::new("1"),
            OsStr::new("-update"),
            OsStr::new("1"),
            artist_image.as_os_str(),
        ],
    )?;
    Ok(())
}

/// Tracks per synthetic album and albums per synthetic artist.
const PER_GROUP: usize = 10;

fn scale(builder: &mut Builder, variants: &Variants) -> Result<()> {
    let dir = builder.tree(
        "scale/deep",
        "One track at the bottom of a deep folder tree.",
    )?;
    let mut deep = dir;
    for level in 1..=variants.deep_levels {
        deep.push(format!("level-{level:02}"));
    }
    let track = builder.tracks(&variants.retag, 1)?.remove(0);
    copy_file(&track, &deep.join(file_name(&track)?))?;

    let dir = builder.tree(
        "scale/many",
        "Thousands of tiny tagged MP3 files, ten per album and ten albums per artist.",
    )?;
    let base = builder.work_dir()?.join("tiny.mp3");
    tools::output(
        "ffmpeg",
        [
            OsStr::new("-nostdin"),
            OsStr::new("-hide_banner"),
            OsStr::new("-loglevel"),
            OsStr::new("error"),
            OsStr::new("-f"),
            OsStr::new("lavfi"),
            OsStr::new("-i"),
            OsStr::new("sine=frequency=440:sample_rate=22050:duration=0.2"),
            OsStr::new("-ac"),
            OsStr::new("1"),
            OsStr::new("-c:a"),
            OsStr::new("libmp3lame"),
            OsStr::new("-b:a"),
            OsStr::new("32k"),
            OsStr::new("-id3v2_version"),
            OsStr::new("0"),
            base.as_os_str(),
        ],
    )?;
    let audio = std::fs::read(&base)?;
    for index in 0..variants.tiny_files {
        let artist = format!("Artist {:03}", index / (PER_GROUP * PER_GROUP));
        let album = format!("Album {}", index / PER_GROUP % PER_GROUP);
        let track = index % PER_GROUP + 1;
        let title = format!("Track {index:05}");
        let number = format!("{track}/{PER_GROUP}");
        let mut bytes = id3::tag(&[
            ("TIT2", &title),
            ("TPE1", &artist),
            ("TPE2", &artist),
            ("TALB", &album),
            ("TRCK", &number),
        ])?;
        bytes.extend_from_slice(&audio);
        let path = dir
            .join(&artist)
            .join(&album)
            .join(format!("{track:02} {title}.mp3"));
        std::fs::create_dir_all(path.parent().unwrap_or(&dir))?;
        std::fs::write(&path, bytes)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Helpers

/// Runs ffmpeg on one input file.
fn ffmpeg<S: AsRef<OsStr>>(input: &Path, args: &[S], output: &Path) -> Result<()> {
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut all: Vec<&OsStr> = ["-nostdin", "-hide_banner", "-loglevel", "error", "-i"]
        .into_iter()
        .map(OsStr::new)
        .collect();
    all.push(input.as_os_str());
    all.extend(args.iter().map(AsRef::as_ref));
    all.push(output.as_os_str());
    tools::output("ffmpeg", all).with_context(|| format!("couldn't make {}", output.display()))?;
    Ok(())
}

/// Re-encodes the audio, keeping the tags and, when `art` is set, any embedded cover.
fn transcode(input: &Path, codec: &[&str], art: bool, output: &Path) -> Result<()> {
    let mut args: Vec<String> = vec!["-map".into(), "0:a".into()];
    if art {
        args.extend(["-map", "0:v?", "-c:v", "copy"].map(String::from));
    }
    args.extend(codec.iter().map(|&arg| arg.to_owned()));
    args.extend(["-map_metadata".into(), "0".into()]);
    ffmpeg(input, &args, output)
}

/// Copies the streams unchanged and edits the tags. An empty value removes a tag.
fn retag(input: &Path, metadata: &[&str], output: &Path) -> Result<()> {
    let mut args = vec![
        "-map",
        "0:a",
        "-map",
        "0:v?",
        "-c",
        "copy",
        "-map_metadata",
        "0",
    ];
    args.extend_from_slice(metadata);
    ffmpeg(input, &args, output)
}

/// Copies the audio and tags, dropping any embedded cover.
fn strip_art(input: &Path, extra: &[String], output: &Path) -> Result<()> {
    let mut args: Vec<String> = ["-map", "0:a", "-c", "copy", "-map_metadata", "0"]
        .map(String::from)
        .to_vec();
    args.extend_from_slice(extra);
    ffmpeg(input, &args, output)
}

fn metaflac(args: &[String], file: &Path) -> Result<()> {
    let mut all: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    all.push(file.as_os_str());
    tools::output("metaflac", all)?;
    Ok(())
}

/// Copies the album's cover.jpg into the same album folder under `tree`, if it has one.
fn copy_cover(builder: &Builder, album: &str, tree: &Path) -> Result<()> {
    match builder.cover(album) {
        Some(cover) => copy_file(&cover, &tree.join(album).join("cover.jpg")),
        None => Ok(()),
    }
}

fn file_name(track: &Path) -> Result<&OsStr> {
    track
        .file_name()
        .with_context(|| format!("no file name in {}", track.display()))
}

/// `tree/album/<track's file name>`.
fn same_name(tree: &Path, album: &str, track: &Path) -> Result<PathBuf> {
    Ok(tree.join(album).join(file_name(track)?))
}

/// `tree/album/<track's file stem>.<extension>`.
fn named(tree: &Path, album: &str, track: &Path, extension: &str) -> Result<PathBuf> {
    let mut name: OsString = track
        .file_stem()
        .with_context(|| format!("no file name in {}", track.display()))?
        .to_owned();
    name.push(".");
    name.push(extension);
    Ok(tree.join(album).join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_replaces_only_the_last_extension() {
        let path = named(
            Path::new("/t"),
            "A/B",
            Path::new("/m/A/B/01 R.O.C.K. in the U.S.A..m4a"),
            "flac",
        )
        .unwrap();
        assert_eq!(path, Path::new("/t/A/B/01 R.O.C.K. in the U.S.A..flac"));
    }

    #[test]
    fn same_name_keeps_the_file_name() {
        let path = same_name(Path::new("/t"), "A/B", Path::new("/m/A/B/01 x.m4a")).unwrap();
        assert_eq!(path, Path::new("/t/A/B/01 x.m4a"));
        assert!(same_name(Path::new("/t"), "A", Path::new("/")).is_err());
    }

    #[test]
    fn format_directories_are_unique() {
        let mut dirs: Vec<_> = FORMATS.iter().map(|format| format.dir).collect();
        dirs.sort_unstable();
        dirs.dedup();
        assert_eq!(dirs.len(), FORMATS.len());
    }
}
