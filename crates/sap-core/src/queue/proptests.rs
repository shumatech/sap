// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Property tests for the queue (DESIGN.md §7.2): random sequences of edits, cursor moves,
//! playback and undo, checked against the invariants after every step.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use proptest::prelude::*;

use super::*;
use crate::model::{AudioProperties, Codec, Locator};

#[derive(Debug, Clone)]
enum Action {
    Append(usize),
    Prepend(usize),
    InsertNext(usize),
    Replace(usize),
    RemoveSelected,
    Clear,
    Move(Move),
    Sort(SortKey, bool),
    MoveCursor(isize),
    SetCursor(usize),
    Extend(isize),
    SelectAll,
    ClearSelection,
    Play(usize),
    Advance(RepeatMode, super::Advance),
    MarkMissing(usize),
    Undo,
}

fn action() -> impl Strategy<Value = Action> {
    let moves = prop_oneof![
        Just(Move::Up),
        Just(Move::Down),
        Just(Move::Top),
        Just(Move::Bottom),
        Just(Move::AfterCurrent),
    ];
    let repeat = prop_oneof![
        Just(RepeatMode::Off),
        Just(RepeatMode::All),
        Just(RepeatMode::One)
    ];
    let advance = prop_oneof![Just(super::Advance::Auto), Just(super::Advance::Skip)];
    prop_oneof![
        (0..4_usize).prop_map(Action::Append),
        (0..3_usize).prop_map(Action::Prepend),
        (0..3_usize).prop_map(Action::InsertNext),
        (0..4_usize).prop_map(Action::Replace),
        Just(Action::RemoveSelected),
        Just(Action::Clear),
        moves.prop_map(Action::Move),
        (sort_key(), any::<bool>()).prop_map(|(key, descending)| Action::Sort(key, descending)),
        (-3..=3_isize).prop_map(Action::MoveCursor),
        (0..10_usize).prop_map(Action::SetCursor),
        (-3..=3_isize).prop_map(Action::Extend),
        Just(Action::SelectAll),
        Just(Action::ClearSelection),
        (0..10_usize).prop_map(Action::Play),
        (repeat, advance).prop_map(|(repeat, advance)| Action::Advance(repeat, advance)),
        (0..10_usize).prop_map(Action::MarkMissing),
        Just(Action::Undo),
    ]
}

fn sort_key() -> impl Strategy<Value = SortKey> {
    prop_oneof![
        Just(SortKey::Artist),
        Just(SortKey::Album),
        Just(SortKey::Title),
        Just(SortKey::TrackNumber),
        Just(SortKey::Year),
        Just(SortKey::Genre),
        any::<u64>().prop_map(SortKey::Random),
    ]
}

/// Tracks named by a running counter, so every new track is distinct. Their tags repeat a few
/// values, so sorts have ties to break.
struct Tracks(usize);

impl Tracks {
    fn take(&mut self, count: usize) -> Vec<Arc<Track>> {
        (0..count)
            .map(|_| {
                self.0 += 1;
                let n = self.0;
                let mut track = Track::untagged(
                    Locator::File(PathBuf::from(format!("/t/{n}.flac"))),
                    AudioProperties::new(Codec::Flac),
                );
                let pick = |values: &[&str]| {
                    values
                        .get(n % (values.len() + 1))
                        .map(|value| (*value).to_owned())
                };
                track.artist = pick(&["The Who", "Rush", "rush"]);
                track.album = pick(&["Moving Pictures", "Tommy"]);
                track.genres = pick(&["Rock"]).into_iter().collect();
                track.year =
                    (!n.is_multiple_of(3)).then(|| 1970 + i32::try_from(n % 4).unwrap_or(0));
                track.track_no = (!n.is_multiple_of(5)).then(|| u32::try_from(n % 4).unwrap_or(0));
                Arc::new(track)
            })
            .collect()
    }
}

/// Everything observable about a queue.
#[derive(Debug, Clone, PartialEq)]
struct State {
    entries: Vec<QueueEntry>,
    position: Position,
    selection: Option<Selection>,
}

fn state(queue: &PlayQueue) -> State {
    State {
        entries: queue.entries.clone(),
        position: queue.position,
        selection: queue.selection,
    }
}

/// The tracks, as a sorted multiset of their locators.
fn multiset(entries: &[QueueEntry]) -> Vec<String> {
    let mut tracks: Vec<String> = entries
        .iter()
        .map(|entry| entry.track.locator.to_string())
        .collect();
    tracks.sort();
    tracks
}

fn check_invariants(queue: &PlayQueue) -> Result<(), TestCaseError> {
    // Selections stay in bounds, and exist exactly when there are entries.
    match queue.selection() {
        None => prop_assert!(queue.is_empty()),
        Some(selection) => {
            prop_assert!(selection.anchor < queue.len() && selection.cursor < queue.len());
        }
    }
    // Entry IDs are unique.
    let ids: HashSet<EntryId> = queue.entries().iter().map(|entry| entry.id).collect();
    prop_assert_eq!(ids.len(), queue.len());
    // The position points into the queue.
    match queue.position {
        Position::None => {}
        Position::At(id) => prop_assert!(queue.index_of(id).is_some()),
        Position::Gap(gap) => prop_assert!(gap <= queue.len()),
    }
    // Next and previous only ever name entries in the queue.
    for repeat in [RepeatMode::Off, RepeatMode::All, RepeatMode::One] {
        for advance in [super::Advance::Auto, super::Advance::Skip] {
            if let Some(next) = queue.next_entry(repeat, advance) {
                prop_assert!(queue.get(next).is_some_and(|entry| entry.available));
            }
        }
        if let Previous::Entry(previous) = queue.previous_entry(repeat, Duration::ZERO) {
            prop_assert!(queue.get(previous).is_some_and(|entry| entry.available));
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn invariants_hold(actions in prop::collection::vec(action(), 1..40)) {
        let mut queue = PlayQueue::new();
        let mut tracks = Tracks(0);
        // States before each recorded edit, as undo should bring them back.
        let mut history: Vec<State> = Vec::new();
        for action in actions {
            let before = state(&queue);
            let edit = match action {
                Action::Append(count) => Some(QueueOp::Append(tracks.take(count))),
                Action::Prepend(count) => Some(QueueOp::Prepend(tracks.take(count))),
                Action::InsertNext(count) => Some(QueueOp::InsertNext(tracks.take(count))),
                Action::Replace(count) => Some(QueueOp::Replace(tracks.take(count))),
                Action::RemoveSelected => Some(QueueOp::RemoveSelected),
                Action::Clear => Some(QueueOp::Clear),
                Action::Move(to) => Some(QueueOp::Move(to)),
                Action::Sort(key, descending) => {
                    let mut spec = SortSpec::new(key);
                    spec.descending = descending;
                    Some(QueueOp::Sort(spec))
                }
                _ => None,
            };
            if let Some(edit) = edit {
                let moving = matches!(edit, QueueOp::Move(_) | QueueOp::Sort(_));
                let added = queue.apply(edit);
                for id in &added {
                    prop_assert!(queue.get(*id).is_some());
                }
                if moving {
                    // Moves and sorts keep the same tracks and the same current entry.
                    prop_assert_eq!(multiset(queue.entries()), multiset(&before.entries));
                    prop_assert_eq!(queue.current(), match before.position {
                        Position::At(id) => Some(id),
                        _ => None,
                    });
                }
                // `apply` records an undo snapshot exactly when the entries changed.
                if queue.entries != before.entries {
                    history.push(before);
                    if history.len() > UNDO_LEVELS {
                        history.remove(0);
                    }
                }
            } else {
                match action {
                    Action::MoveCursor(delta) => queue.move_cursor(delta),
                    Action::SetCursor(index) => queue.set_cursor(index),
                    Action::Extend(delta) => queue.extend_selection(delta),
                    Action::SelectAll => queue.select_all(),
                    Action::ClearSelection => queue.clear_selection(),
                    Action::Play(index) => {
                        if let Some(entry) = queue.entries().get(index) {
                            let id = entry.id;
                            queue.set_current(Some(id));
                            // Playback moved, so undo no longer restores the position exactly.
                            history.clear();
                        }
                    }
                    Action::Advance(repeat, advance) => {
                        let next = queue.next_entry(repeat, advance);
                        if next.is_some() {
                            queue.set_current(next);
                            history.clear();
                        }
                    }
                    Action::MarkMissing(index) => {
                        if let Some(entry) = queue.entries().get(index) {
                            let id = entry.id;
                            queue.set_available(id, false);
                            history.clear();
                        }
                    }
                    Action::Undo => {
                        let undone = queue.undo();
                        if let Some(expected) = history.pop() {
                            prop_assert!(undone);
                            // Undo restores the exact previous state.
                            prop_assert_eq!(state(&queue), expected);
                        }
                    }
                    _ => {}
                }
            }
            check_invariants(&queue)?;
        }
    }
}
