// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Sorting the queue (C5 and DESIGN.md §3.7's sort menu).
//!
//! Every key sorts first by itself, then by the standard tiebreak chain artist → year → album →
//! disc → track, and entries that still tie keep their order. *Descending* reverses only the key
//! itself, so an album's tracks stay in order. Missing values sort last either way.

use std::cmp::Ordering;

use super::QueueEntry;
use crate::model::Track;
use crate::text::{natural_cmp, without_article};

/// What to sort by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortKey {
    /// The track artist (`a`).
    Artist,
    /// The album (`l`).
    Album,
    /// The title (`t`).
    Title,
    /// Disc and track number (`n`).
    TrackNumber,
    /// The year (`y`).
    Year,
    /// The genre (`g`).
    Genre,
    /// A shuffle (`r`), from a seed so the same seed gives the same order.
    Random(u64),
}

/// A sort: the key, the direction, and how names sort.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SortSpec {
    /// What to sort by.
    pub key: SortKey,
    /// Whether the key sorts high to low (`Shift` + key). Ignored for a shuffle.
    pub descending: bool,
    /// Leading words skipped in names without a sort tag (`library.ignore_articles`).
    pub ignore_articles: Vec<String>,
}

impl SortSpec {
    /// An ascending sort by `key` that skips a leading "The".
    #[must_use]
    pub fn new(key: SortKey) -> Self {
        Self {
            key,
            descending: false,
            ignore_articles: vec!["The".to_owned()],
        }
    }

    /// The same sort, high to low.
    #[must_use]
    pub fn descending(mut self) -> Self {
        self.descending = true;
        self
    }
}

/// One step of a comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Artist,
    Album,
    Title,
    Year,
    Genre,
    Disc,
    Track,
}

/// The standard tiebreaks (C5).
const TIEBREAKS: [Field; 5] = [
    Field::Artist,
    Field::Year,
    Field::Album,
    Field::Disc,
    Field::Track,
];

/// What an entry sorts by, worked out once per sort.
struct Keys {
    artist: Option<String>,
    album: Option<String>,
    title: String,
    year: Option<i32>,
    /// The genres, compared in order so the first leads.
    genres: Vec<String>,
    /// A missing disc number counted as disc 1.
    disc: u32,
    track: Option<u32>,
}

impl Keys {
    fn new(track: &Track, articles: &[String]) -> Self {
        let name = |sort_tag: &Option<String>, name: Option<&str>| {
            sort_tag
                .clone()
                .or_else(|| name.map(|name| without_article(name, articles).to_owned()))
        };
        Self {
            artist: name(
                &track.sort_artist,
                track.artist.as_deref().or(track.album_artist.as_deref()),
            ),
            album: name(&track.sort_album, track.display_album().as_deref()),
            title: track
                .sort_title
                .clone()
                .unwrap_or_else(|| track.display_title().into_owned()),
            year: track.year,
            genres: track.genres.clone(),
            disc: track.disc(),
            track: track.track_no,
        }
    }

    /// Compares one field. Missing values sort last in both directions.
    fn compare(&self, other: &Self, field: Field, descending: bool) -> Ordering {
        fn present<T>(
            a: Option<T>,
            b: Option<T>,
            compare: impl Fn(T, T) -> Ordering,
            descending: bool,
        ) -> Ordering {
            match (a, b) {
                (Some(a), Some(b)) if descending => compare(a, b).reverse(),
                (Some(a), Some(b)) => compare(a, b),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            }
        }
        let text = |a: &Option<String>, b: &Option<String>| {
            present(a.as_deref(), b.as_deref(), natural_cmp, descending)
        };
        match field {
            Field::Artist => text(&self.artist, &other.artist),
            Field::Album => text(&self.album, &other.album),
            Field::Genre => present(
                (!self.genres.is_empty()).then_some(&self.genres),
                (!other.genres.is_empty()).then_some(&other.genres),
                |a, b| {
                    a.iter()
                        .zip(b)
                        .map(|(a, b)| natural_cmp(a, b))
                        .find(|order| order.is_ne())
                        .unwrap_or_else(|| a.len().cmp(&b.len()))
                },
                descending,
            ),
            Field::Title => present(
                Some(&self.title),
                Some(&other.title),
                |a, b| natural_cmp(a, b),
                descending,
            ),
            Field::Year => present(self.year, other.year, |a, b| a.cmp(&b), descending),
            Field::Disc => present(
                Some(self.disc),
                Some(other.disc),
                |a, b| a.cmp(&b),
                descending,
            ),
            Field::Track => present(self.track, other.track, |a, b| a.cmp(&b), descending),
        }
    }
}

/// The key's own fields, which `descending` reverses.
fn primary(key: SortKey) -> &'static [Field] {
    match key {
        SortKey::Artist => &[Field::Artist],
        SortKey::Album => &[Field::Album],
        SortKey::Title => &[Field::Title],
        SortKey::TrackNumber => &[Field::Disc, Field::Track],
        SortKey::Year => &[Field::Year],
        SortKey::Genre => &[Field::Genre],
        SortKey::Random(_) => &[],
    }
}

/// Sorts entries in place. The sort is stable.
pub(crate) fn sort(entries: &mut [QueueEntry], spec: &SortSpec) {
    if let SortKey::Random(seed) = spec.key {
        shuffle(entries, seed);
        return;
    }
    let primary = primary(spec.key);
    let mut keyed: Vec<(Keys, QueueEntry)> = entries
        .iter()
        .map(|entry| {
            (
                Keys::new(&entry.track, &spec.ignore_articles),
                entry.clone(),
            )
        })
        .collect();
    keyed.sort_by(|(a, _), (b, _)| {
        let by_key = primary
            .iter()
            .map(|&field| a.compare(b, field, spec.descending));
        let by_tiebreak = TIEBREAKS
            .iter()
            .filter(|field| !primary.contains(field))
            .map(|&field| a.compare(b, field, false));
        by_key
            .chain(by_tiebreak)
            .find(|order| order.is_ne())
            .unwrap_or(Ordering::Equal)
    });
    for (slot, (_, entry)) in entries.iter_mut().zip(keyed) {
        *slot = entry;
    }
}

/// A Fisher–Yates shuffle driven by `SplitMix64`, so a seed always gives the same order.
fn shuffle<T>(items: &mut [T], seed: u64) {
    let mut state = seed;
    let mut next = || {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    for index in (1..items.len()).rev() {
        let bound = u64::try_from(index + 1).unwrap_or(u64::MAX);
        let pick = usize::try_from(next() % bound).unwrap_or(0);
        items.swap(index, pick);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use proptest::prelude::*;

    use super::*;
    use crate::model::{AudioProperties, Codec, Locator};
    use crate::queue::{PlayQueue, QueueOp, Selection};

    /// A track from `artist|album|year|disc|track|title|genres`, the genres separated by `;`;
    /// empty fields are missing.
    fn track(spec: &str) -> Arc<Track> {
        let fields: Vec<&str> = spec.split('|').collect();
        let text = |index: usize| {
            fields
                .get(index)
                .filter(|field| !field.is_empty())
                .map(|field| (*field).to_owned())
        };
        let number = |index: usize| text(index).and_then(|field| field.parse().ok());
        let mut track = Track::untagged(
            Locator::File(PathBuf::from(format!("/music/{spec}.flac"))),
            AudioProperties::new(Codec::Flac),
        );
        track.artist = text(0);
        track.album = text(1);
        track.year = number(2).and_then(|year: u32| i32::try_from(year).ok());
        track.disc_no = number(3);
        track.track_no = number(4);
        track.title = text(5);
        track.genres = text(6)
            .map(|genres| genres.split(';').map(str::to_owned).collect())
            .unwrap_or_default();
        Arc::new(track)
    }

    fn queue(specs: &[&str]) -> PlayQueue {
        let mut queue = PlayQueue::new();
        queue.apply(QueueOp::Append(
            specs.iter().map(|spec| track(spec)).collect(),
        ));
        queue
    }

    /// The titles in queue order.
    fn titles(queue: &PlayQueue) -> Vec<String> {
        queue
            .entries()
            .iter()
            .map(|entry| entry.track.title.clone().unwrap_or_default())
            .collect()
    }

    fn sorted(specs: &[&str], spec: SortSpec) -> Vec<String> {
        let mut queue = queue(specs);
        queue.apply(QueueOp::Sort(spec));
        titles(&queue)
    }

    const LIBRARY: [&str; 6] = [
        "Rush|Moving Pictures|1981|1|2|Red Barchetta|Rock",
        "Pink Floyd|Wish You Were Here|1975|1|1|Shine On|Progressive Rock",
        "Rush|2112|1976|1|1|2112|Rock",
        "Rush|Moving Pictures|1981|1|1|Tom Sawyer|Rock",
        "The Who|Tommy|1969|2|1|Christmas|Rock",
        "The Who|Tommy|1969|1|3|Amazing Journey|Rock",
    ];

    #[test]
    fn by_artist_then_year_album_disc_track() {
        assert_eq!(
            sorted(&LIBRARY, SortSpec::new(SortKey::Artist)),
            [
                "Shine On",
                "2112",
                "Tom Sawyer",
                "Red Barchetta",
                "Amazing Journey",
                "Christmas"
            ]
        );
    }

    #[test]
    fn a_missing_disc_number_is_disc_1() {
        let tommy = [
            "The Who|Tommy|1969|2|1|Christmas|Rock",
            "The Who|Tommy|1969||5|Sparks|Rock",
            "The Who|Tommy|1969|1|3|Amazing Journey|Rock",
        ];
        assert_eq!(
            sorted(&tommy, SortSpec::new(SortKey::Album)),
            ["Amazing Journey", "Sparks", "Christmas"]
        );
    }

    #[test]
    fn descending_reverses_only_the_key() {
        assert_eq!(
            sorted(&LIBRARY, SortSpec::new(SortKey::Artist).descending()),
            [
                "Amazing Journey",
                "Christmas",
                "2112",
                "Tom Sawyer",
                "Red Barchetta",
                "Shine On"
            ]
        );
        assert_eq!(
            sorted(&LIBRARY, SortSpec::new(SortKey::Year).descending()),
            [
                "Tom Sawyer",
                "Red Barchetta",
                "2112",
                "Shine On",
                "Amazing Journey",
                "Christmas"
            ]
        );
    }

    #[test]
    fn by_each_key() {
        assert_eq!(
            sorted(&LIBRARY, SortSpec::new(SortKey::Album)),
            [
                "2112",
                "Tom Sawyer",
                "Red Barchetta",
                "Amazing Journey",
                "Christmas",
                "Shine On"
            ]
        );
        assert_eq!(
            sorted(&LIBRARY, SortSpec::new(SortKey::Title)),
            [
                "2112",
                "Amazing Journey",
                "Christmas",
                "Red Barchetta",
                "Shine On",
                "Tom Sawyer"
            ]
        );
        assert_eq!(
            sorted(&LIBRARY, SortSpec::new(SortKey::TrackNumber)),
            [
                "Shine On",
                "2112",
                "Tom Sawyer",
                "Red Barchetta",
                "Amazing Journey",
                "Christmas"
            ]
        );
        assert_eq!(
            sorted(&LIBRARY, SortSpec::new(SortKey::Year)),
            [
                "Amazing Journey",
                "Christmas",
                "Shine On",
                "2112",
                "Tom Sawyer",
                "Red Barchetta"
            ]
        );
        assert_eq!(
            sorted(&LIBRARY, SortSpec::new(SortKey::Genre)),
            [
                "Shine On",
                "2112",
                "Tom Sawyer",
                "Red Barchetta",
                "Amazing Journey",
                "Christmas"
            ]
        );
    }

    #[test]
    fn missing_values_sort_last_both_ways() {
        let specs = ["B||2001|||b", "|||||none", "A||1999|||a"];
        assert_eq!(
            sorted(&specs, SortSpec::new(SortKey::Year)),
            ["a", "b", "none"]
        );
        assert_eq!(
            sorted(&specs, SortSpec::new(SortKey::Year).descending()),
            ["b", "a", "none"]
        );
        assert_eq!(
            sorted(&specs, SortSpec::new(SortKey::Artist)),
            ["a", "b", "none"]
        );
    }

    #[test]
    fn several_genres_sort_by_the_first_then_the_next() {
        let specs = [
            "A|||||rock blues|Rock;Blues",
            "A|||||none",
            "A|||||rock|Rock",
            "A|||||metal rock|Metal;Rock",
            "A|||||rock alternative|Rock;Alternative",
        ];
        assert_eq!(
            sorted(&specs, SortSpec::new(SortKey::Genre)),
            [
                "metal rock",
                "rock",
                "rock alternative",
                "rock blues",
                "none"
            ],
            "a genre alone before the same with more after it"
        );
        assert_eq!(
            sorted(&specs, SortSpec::new(SortKey::Genre).descending()),
            [
                "rock blues",
                "rock alternative",
                "rock",
                "metal rock",
                "none"
            ]
        );
    }

    #[test]
    fn names_sort_naturally_without_articles() {
        let specs = [
            "The Who|||||who",
            "Talking Heads|||||heads",
            "the The|||||the the",
            "u2|||||u2",
        ];
        assert_eq!(
            sorted(&specs, SortSpec::new(SortKey::Artist)),
            ["heads", "the the", "u2", "who"]
        );
        let mut keep_the = SortSpec::new(SortKey::Artist);
        keep_the.ignore_articles.clear();
        assert_eq!(sorted(&specs, keep_the), ["heads", "the the", "who", "u2"]);
        let titles = ["||||||", "|||||Track 10", "|||||Track 2"];
        assert_eq!(
            sorted(&titles[1..], SortSpec::new(SortKey::Title)),
            ["Track 2", "Track 10"]
        );
    }

    #[test]
    fn sort_tags_win() {
        let mut queue = queue(&["Prince|||||p", "Bowie|||||b"]);
        let mut prince = (*queue.entries()[0].track).clone();
        prince.sort_artist = Some("Artist Formerly Known As Prince".to_owned());
        let mut copy = PlayQueue::new();
        copy.apply(QueueOp::Append(vec![
            Arc::new(prince),
            Arc::clone(&queue.entries()[1].track),
        ]));
        copy.apply(QueueOp::Sort(SortSpec::new(SortKey::Artist)));
        assert_eq!(titles(&copy), ["p", "b"]);
        queue.apply(QueueOp::Sort(SortSpec::new(SortKey::Artist)));
        assert_eq!(titles(&queue), ["b", "p"]);
    }

    #[test]
    fn only_a_selected_block_is_sorted() {
        let mut queue = queue(&["|||||d", "|||||c", "|||||b", "|||||a"]);
        queue.set_cursor(1);
        queue.extend_selection(2);
        queue.apply(QueueOp::Sort(SortSpec::new(SortKey::Title)));
        assert_eq!(titles(&queue), ["d", "a", "b", "c"]);
        assert_eq!(
            queue.selection(),
            Some(Selection {
                anchor: 1,
                cursor: 3
            })
        );
        // With one row selected, the whole queue is sorted and the cursor follows its entry.
        queue.set_cursor(0);
        queue.apply(QueueOp::Sort(SortSpec::new(SortKey::Title)));
        assert_eq!(titles(&queue), ["a", "b", "c", "d"]);
        assert_eq!(queue.selection(), Some(Selection::at(3)));
    }

    #[test]
    fn the_current_entry_follows_and_undo_restores() {
        let mut queue = queue(&LIBRARY);
        let playing = queue.entries()[3].id;
        queue.set_current(Some(playing));
        queue.apply(QueueOp::Sort(SortSpec::new(SortKey::Title)));
        assert_eq!(queue.current(), Some(playing));
        assert_eq!(queue.current_index(), Some(5));
        assert!(queue.undo());
        assert_eq!(titles(&queue)[0], "Red Barchetta");
        assert_eq!(queue.current_index(), Some(3));
    }

    #[test]
    fn sorting_a_sorted_queue_is_not_an_edit() {
        let mut queue = queue(&["|||||a", "|||||b"]);
        queue.apply(QueueOp::Sort(SortSpec::new(SortKey::Title)));
        assert!(queue.undo(), "the append");
        assert!(!queue.can_undo());
    }

    #[test]
    fn shuffles_are_permutations() {
        let mut queue = queue(&LIBRARY);
        let mut before = titles(&queue);
        queue.apply(QueueOp::Sort(SortSpec::new(SortKey::Random(42))));
        let mut after = titles(&queue);
        assert_ne!(before, after);
        before.sort();
        after.sort();
        assert_eq!(before, after);
    }

    #[test]
    fn a_seed_gives_the_same_shuffle() {
        let mut a: Vec<u32> = (0..20).collect();
        let mut b = a.clone();
        shuffle(&mut a, 7);
        shuffle(&mut b, 7);
        assert_eq!(a, b);
        let mut c: Vec<u32> = (0..20).collect();
        shuffle(&mut c, 8);
        assert_ne!(a, c);
        let mut sorted = a.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..20).collect::<Vec<_>>());
        shuffle(&mut Vec::<u32>::new(), 1);
    }

    proptest! {
        #[test]
        fn sorting_twice_changes_nothing(
            picks in prop::collection::vec(0..LIBRARY.len(), 0..12),
            key in 0..6_usize,
            descending in any::<bool>(),
        ) {
            let keys = [SortKey::Artist, SortKey::Album, SortKey::Title, SortKey::TrackNumber, SortKey::Year, SortKey::Genre];
            let specs: Vec<&str> = picks.iter().map(|&pick| LIBRARY[pick]).collect();
            let mut spec = SortSpec::new(keys[key]);
            spec.descending = descending;
            let mut queue = queue(&specs);
            queue.apply(QueueOp::Sort(spec.clone()));
            let once = titles(&queue);
            queue.apply(QueueOp::Sort(spec));
            prop_assert_eq!(titles(&queue), once);
        }
    }
}
