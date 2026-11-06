// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Checks the committed fixtures against their manifest.

use std::collections::HashSet;

use sap_fixtures::{Codec, Manifest, fixtures_dir};

fn manifest() -> Manifest {
    Manifest::load().unwrap_or_else(|error| panic!("couldn't load the manifest: {error}"))
}

#[test]
fn committed_fixtures_match_the_manifest() {
    let problems = manifest().check(&fixtures_dir());
    let report: Vec<String> = problems.iter().map(ToString::to_string).collect();
    assert!(
        problems.is_empty(),
        "tests/fixtures doesn't match its manifest; run `cargo xtask fixtures`:\n{}",
        report.join("\n")
    );
}

#[test]
fn every_supported_codec_has_a_fixture() {
    let codecs: HashSet<Codec> = manifest().audio.iter().map(|f| f.codec).collect();
    for codec in [
        Codec::Flac,
        Codec::Alac,
        Codec::Wav,
        Codec::Aiff,
        Codec::Mp3,
        Codec::Aac,
        Codec::Vorbis,
        Codec::Opus,
    ] {
        assert!(codecs.contains(&codec), "no {codec:?} fixture");
    }
}

#[test]
fn embedded_art_refers_to_a_decodable_image_fixture() {
    let manifest = manifest();
    for audio in &manifest.audio {
        if let Some(art) = &audio.embedded_art {
            let image = manifest
                .image(art)
                .unwrap_or_else(|| panic!("{}: art {art} isn't listed", audio.path));
            assert!(image.decodable, "{}: art {art} doesn't decode", audio.path);
        }
    }
}

#[test]
fn playlist_entries_exist_unless_marked_missing() {
    for playlist in manifest().playlists {
        for missing in &playlist.missing {
            assert!(
                playlist.entries.contains(missing),
                "{}: missing entry {missing} isn't an entry",
                playlist.path
            );
        }
        for entry in &playlist.entries {
            let exists = sap_fixtures::path(entry).is_file();
            let expected = !playlist.missing.contains(entry);
            assert_eq!(exists, expected, "{}: entry {entry}", playlist.path);
        }
    }
}

#[test]
fn lossless_fixtures_record_exact_lengths() {
    for audio in manifest().audio {
        assert_eq!(
            audio.codec.is_lossless(),
            audio.frames.is_some() && audio.bits_per_sample.is_some(),
            "{}",
            audio.path
        );
    }
}
