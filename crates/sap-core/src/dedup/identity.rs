// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! When two files are the same track (DESIGN.md §3.10).

use std::time::Duration;

use unicode_normalization::UnicodeNormalization as _;

use crate::model::Track;

/// Durations closer than this count as the same recording.
pub const DURATION_TOLERANCE: Duration = Duration::from_secs(2);

/// Separates the parts of an identity key. It can't survive normalization of tag text.
const SEPARATOR: char = '\u{1F}';

/// What decides whether two files are the same track.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TrackIdentity {
    /// The normalized artist, album and title, then the edition when there is one (DESIGN.md
    /// §3.6, *Editions*), or `None` if the artist, album or title is missing.
    pub key: Option<String>,
    /// The MusicBrainz recording ID.
    pub recording: Option<String>,
    /// The disc number.
    pub disc: Option<u32>,
    /// The track number.
    pub track: Option<u32>,
    /// The length.
    pub duration: Option<Duration>,
}

impl TrackIdentity {
    /// The identity of a track. The artist is the album artist, falling back to the track
    /// artist.
    #[must_use]
    pub fn of(track: &Track) -> Self {
        let parts = [
            track.album_artist_or_artist(),
            track.album.as_deref(),
            track.title.as_deref(),
        ];
        let edition = edition_key(track.edition.as_deref());
        // Without an edition the key is as it was before editions, so stored keys stay valid.
        let key = parts
            .iter()
            .map(|part| part.map(normalize).filter(|part| !part.is_empty()))
            .collect::<Option<Vec<String>>>()
            .map(|mut parts| {
                if !edition.is_empty() {
                    parts.push(edition);
                }
                parts.join(&SEPARATOR.to_string())
            });
        Self {
            key,
            recording: track
                .musicbrainz
                .recording
                .as_deref()
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_ascii_lowercase),
            disc: track.disc_no,
            track: track.track_no,
            duration: track.duration,
        }
    }

    /// Whether two files are the same track: the same encoding of one album's track, in two
    /// files.
    ///
    /// 1. The normalized artist, album, title and edition must match, so a remaster, a
    ///    compilation or a best-of sits beside the original instead of hiding it.
    /// 2. The disc and track numbers must match where both files have them, and the lengths must
    ///    be within [`DURATION_TOLERANCE`] where both are known.
    /// 3. MusicBrainz recording IDs can only tell copies apart: when both files have one, they
    ///    must be equal. Equal IDs alone don't make copies, since a compilation reuses the
    ///    album's recordings.
    /// 4. A file missing its artist, album or title is never a duplicate.
    #[must_use]
    pub fn same_track(&self, other: &Self) -> bool {
        let (Some(a), Some(b)) = (&self.key, &other.key) else {
            return false;
        };
        let agree = |a: Option<u32>, b: Option<u32>| a.zip(b).is_none_or(|(a, b)| a == b);
        let close = self
            .duration
            .zip(other.duration)
            .is_none_or(|(a, b)| a.abs_diff(b) <= DURATION_TOLERANCE);
        let recordings_agree = match (&self.recording, &other.recording) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        };
        a == b
            && agree(self.disc, other.disc)
            && agree(self.track, other.track)
            && close
            && recordings_agree
    }
}

/// Normalizes tag text for comparison: NFKC, lowercase, typographic quotes and dashes folded to
/// ASCII, and whitespace trimmed and collapsed. `Don’t  Stop` and `don't stop` come out the same.
#[must_use]
pub fn normalize(text: &str) -> String {
    let folded: String = text
        .nfkc()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            '‘' | '’' | '‚' | '‛' | '′' | '`' | '´' => '\'',
            '“' | '”' | '„' | '‟' | '″' => '"',
            '‐' | '‑' | '‒' | '–' | '—' | '―' | '−' | '﹘' | '﹣' => '-',
            other => other,
        })
        .collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// An edition as albums and duplicates compare it: normalized, and empty for none.
#[must_use]
pub fn edition_key(edition: Option<&str>) -> String {
    edition.map(normalize).unwrap_or_default()
}

/// Groups copies of the same track: every pair that matches ends up in one group, even through
/// other copies. Returns the groups as indices into `identities`, each in ascending order, ordered
/// by their first index. Copies that match nothing are groups of one.
#[must_use]
pub fn group(identities: &[TrackIdentity]) -> Vec<Vec<usize>> {
    /// The representative of `index`'s group, halving paths on the way.
    fn root(parent: &mut [usize], mut index: usize) -> usize {
        while parent[index] != index {
            parent[index] = parent[parent[index]];
            index = parent[index];
        }
        index
    }
    let mut parent: Vec<usize> = (0..identities.len()).collect();
    for a in 0..identities.len() {
        for b in a + 1..identities.len() {
            if identities[a].same_track(&identities[b]) {
                let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
                parent[ra.max(rb)] = ra.min(rb);
            }
        }
    }
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut slot = vec![usize::MAX; identities.len()];
    for index in 0..identities.len() {
        let root = root(&mut parent, index);
        if slot[root] == usize::MAX {
            slot[root] = groups.len();
            groups.push(Vec::new());
        }
        groups[slot[root]].push(index);
    }
    groups
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::model::{AudioProperties, Codec, Locator};

    fn track(artist: &str, album: &str, title: &str) -> Track {
        let mut track = Track::untagged(
            Locator::File(PathBuf::from("/a.flac")),
            AudioProperties::new(Codec::Flac),
        );
        let text = |value: &str| (!value.is_empty()).then(|| value.to_owned());
        track.artist = text(artist);
        track.album = text(album);
        track.title = text(title);
        track
    }

    fn identity(artist: &str, album: &str, title: &str) -> TrackIdentity {
        TrackIdentity::of(&track(artist, album, title))
    }

    #[test]
    fn normalization() {
        assert_eq!(normalize("Don’t  Stop"), normalize("don't stop"));
        assert_eq!(normalize("  Pink   Floyd\t"), "pink floyd");
        assert_eq!(normalize("“Heroes”"), "\"heroes\"");
        assert_eq!(
            normalize("Paranoid Android – Live"),
            "paranoid android - live"
        );
        // NFKC: full-width letters, ligatures and composed forms.
        assert_eq!(normalize("ＡＢＣ"), "abc");
        assert_eq!(normalize("ﬁre"), "fire");
        assert_eq!(normalize("Cafe\u{301}"), normalize("Café"));
        assert_eq!(normalize("…"), "...");
        assert_eq!(normalize("ÆTHER"), "æther");
    }

    #[test]
    fn tags_decide_without_musicbrainz_ids() {
        let a = identity("Pink Floyd", "The Wall", "Comfortably Numb");
        assert!(a.same_track(&identity("pink floyd", "the wall", "comfortably  numb")));
        assert!(!a.same_track(&identity("Pink Floyd", "Pulse", "Comfortably Numb")));
        assert!(!a.same_track(&identity("Pink Floyd", "The Wall", "Hey You")));
    }

    #[test]
    fn editions_are_never_copies_of_each_other() {
        let original = track("Iron Maiden", "Fear of the Dark", "Wasting Love");
        let mut remaster = original.clone();
        remaster.edition = Some("2015 Remaster".to_owned());
        let mut respelled = original.clone();
        respelled.edition = Some(" 2015  remaster".to_owned());
        let [original, remaster, respelled] =
            [original, remaster, respelled].map(|track| TrackIdentity::of(&track));
        assert!(!original.same_track(&remaster));
        assert!(remaster.same_track(&respelled), "compared normalized");
        assert_eq!(
            original.key.as_deref(),
            Some("iron maiden\u{1f}fear of the dark\u{1f}wasting love"),
            "no edition, no key change"
        );
        assert_eq!(
            remaster.key.as_deref(),
            Some("iron maiden\u{1f}fear of the dark\u{1f}wasting love\u{1f}2015 remaster")
        );

        let recorded = |mut identity: TrackIdentity| {
            identity.recording = Some("4cd1".to_owned());
            identity
        };
        assert!(
            !recorded(original).same_track(&recorded(remaster)),
            "not even with one recording"
        );
    }

    #[test]
    fn the_album_artist_comes_first() {
        let mut compilation = track("Various Artists", "Hits", "Song");
        compilation.album_artist = Some("Various Artists".to_owned());
        compilation.artist = Some("Someone".to_owned());
        let plain = track("Various Artists", "Hits", "Song");
        assert!(TrackIdentity::of(&compilation).same_track(&TrackIdentity::of(&plain)));
    }

    #[test]
    fn missing_tags_never_match() {
        let blank = identity("", "Album", "Title");
        assert_eq!(blank.key, None);
        assert!(!blank.same_track(&blank.clone()));
        assert!(!identity("A", "", "T").same_track(&identity("A", "", "T")));
        assert!(!identity("A", "B", "   ").same_track(&identity("A", "B", "   ")));
    }

    #[test]
    fn numbers_must_agree_where_both_have_them() {
        let mut a = identity("A", "B", "T");
        let mut b = a.clone();
        a.track = Some(3);
        assert!(a.same_track(&b), "only one has a track number");
        b.track = Some(4);
        assert!(!a.same_track(&b));
        b.track = Some(3);
        a.disc = Some(1);
        b.disc = Some(2);
        assert!(!a.same_track(&b));
    }

    #[test]
    fn the_duration_guard() {
        let mut a = identity("A", "B", "T");
        let mut b = a.clone();
        a.duration = Some(Duration::from_secs(300));
        assert!(a.same_track(&b), "only one length is known");
        b.duration = Some(Duration::from_secs(302));
        assert!(a.same_track(&b));
        b.duration = Some(Duration::from_millis(302_001));
        assert!(!a.same_track(&b), "a live version tagged onto the album");
    }

    #[test]
    fn musicbrainz_ids_only_tell_copies_apart() {
        let primus = |album: &str, title: &str, id: &str| {
            let mut identity = identity("Primus", album, title);
            identity.recording = Some(id.to_owned());
            identity
        };
        let cheese = "Sailing the Seas of Cheese";
        let original = primus(cheese, "Tommy the Cat", "r1");
        assert!(original.same_track(&primus(cheese, "Tommy the Cat", "r1")));
        assert!(
            !original.same_track(&primus("They Can’t All Be Zingers", "Tommy the Cat", "r1")),
            "a compilation reuses the album's recording"
        );
        assert!(
            !original.same_track(&primus(cheese, "Tommy", "r1")),
            "retitled"
        );
        assert!(
            !original.same_track(&primus(cheese, "Tommy the Cat", "r2")),
            "same tags, different recordings"
        );
        // With only one ID, the tags decide.
        let mut untagged = original.clone();
        untagged.recording = None;
        assert!(original.same_track(&untagged));

        let mut track = track("", "", "");
        track.musicbrainz.recording = Some(" ID-1 ".to_owned());
        let keyless = TrackIdentity::of(&track);
        assert_eq!(keyless.recording.as_deref(), Some("id-1"));
        assert!(!keyless.same_track(&keyless.clone()), "no tags, no copies");
    }

    #[test]
    fn groups_follow_matches_through_other_copies() {
        let mut ids = vec![
            identity("A", "B", "T"),
            identity("X", "Y", "Z"),
            identity("a", "b", "t"),
            identity("A", "B", "T"),
            identity("Other", "Tags", "Here"),
        ];
        ids[0].duration = Some(Duration::from_secs(300));
        ids[2].duration = Some(Duration::from_secs(301));
        ids[3].duration = Some(Duration::from_secs(303));
        ids[3].recording = Some("r".to_owned());
        ids[4].recording = Some("r".to_owned());
        // 0 and 3 are 3 s apart, but each is close to 2; 4 shares only a recording with 3.
        assert_eq!(group(&ids), vec![vec![0, 2, 3], vec![1], vec![4]]);
        assert_eq!(group(&[]), Vec::<Vec<usize>>::new());
    }
}
