// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use sap_core::model::{AudioProperties, Codec};

use super::*;

fn track(album_artist: Option<&str>, artist: Option<&str>, credits: &[&str]) -> Track {
    let mut track = Track::untagged(
        Locator::File(PathBuf::from("/music/a.flac")),
        AudioProperties::new(Codec::Flac),
    );
    track.album_artist = album_artist.map(str::to_owned);
    track.artist = artist.map(str::to_owned);
    track.artists = credits.iter().map(|&credit| credit.to_owned()).collect();
    track
}

fn renamed(track: &Track) -> Vec<TagEdit> {
    rename(track, &normalize("Beyonce"), "Beyoncé")
}

#[test]
fn a_rename_replaces_whole_values_equal_by_key() {
    // The album artist and artist, credits in step with the artist.
    let both = track(Some("Beyonce"), Some("beyonce"), &["beyonce"]);
    assert_eq!(
        renamed(&both),
        [
            TagEdit::set(TagField::AlbumArtist, ["Beyoncé"]),
            TagEdit::set(TagField::Artist, ["Beyoncé"]),
        ]
    );
    // One of several values; the others stay, in order.
    let several = track(None, Some("Jay-Z; Beyonce"), &["Jay-Z", "Beyonce"]);
    assert_eq!(
        renamed(&several),
        [TagEdit::set(TagField::Artist, ["Jay-Z", "Beyoncé"])]
    );
    // A credit of its own (`ARTISTS`), apart from the artist as written.
    let credited = track(None, Some("Beyonce feat. Jay-Z"), &["Beyonce", "Jay-Z"]);
    assert_eq!(
        renamed(&credited),
        [TagEdit::set(TagField::Artists, ["Beyoncé", "Jay-Z"])],
        "the joint credit stays"
    );
    // Two spellings become one value.
    let twice = track(None, Some("Beyonce; BEYONCE"), &["Beyonce", "BEYONCE"]);
    assert_eq!(
        renamed(&twice),
        [TagEdit::set(TagField::Artist, ["Beyoncé"])]
    );
    // Nothing to rename.
    assert_eq!(
        renamed(&track(
            Some("Various Artists"),
            Some("Destiny's Child"),
            &[]
        )),
        []
    );
    assert_eq!(renamed(&track(None, None, &[])), []);
}
