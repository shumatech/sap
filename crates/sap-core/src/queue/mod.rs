// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The play queue (DESIGN.md §3.7 and §4.4).
//!
//! Every edit is a [`QueueOp`] applied by [`PlayQueue::apply`], which records an undo snapshot.
//! Entries have IDs that never change, so the current entry stays the same entry through moves,
//! inserts and removals. The queue also answers what plays next or previously under each
//! [`RepeatMode`], skipping entries whose file is missing.
//!
//! The Queue view's cursor and block selection live here too, as positions that every edit keeps
//! in bounds and undo restores.

mod selection;
mod sort;

#[cfg(test)]
mod proptests;

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

pub use selection::Selection;
pub use sort::{SortKey, SortSpec};

use crate::model::{Track, TrackId};

/// How many edits can be undone (DESIGN.md §3.7).
pub const UNDO_LEVELS: usize = 50;

/// *Previous* restarts the track instead once more than this has played (A5).
pub const PREVIOUS_RESTARTS_AFTER: Duration = Duration::from_secs(3);

/// A queue entry's identity, unique within its queue for the queue's lifetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntryId(u64);

impl EntryId {
    /// Its number, for a media controller that names entries (MPRIS's track ids).
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// One entry in the queue. The same track can be queued more than once, as different entries.
#[derive(Debug, Clone)]
pub struct QueueEntry {
    /// The entry's identity.
    pub id: EntryId,
    /// The track.
    pub track: Arc<Track>,
    /// Whether the file can be played. Missing files are shown with `!` and skipped (A19).
    pub available: bool,
}

impl PartialEq for QueueEntry {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && Arc::ptr_eq(&self.track, &other.track)
            && self.available == other.available
    }
}

/// What happens at the end of a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RepeatMode {
    /// Stop at the end of the queue.
    #[default]
    Off,
    /// Start again from the top after the last entry.
    All,
    /// Play the current track again.
    One,
}

impl RepeatMode {
    /// The next mode for `Ctrl-R`: off → all → one → off.
    #[must_use]
    pub fn cycle(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }
}

/// Where to move the selected block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Move {
    /// One row up.
    Up,
    /// One row down.
    Down,
    /// To the top.
    Top,
    /// To the bottom.
    Bottom,
    /// To play right after the current entry (`i`).
    AfterCurrent,
}

/// An undoable edit.
#[derive(Debug, Clone)]
pub enum QueueOp {
    /// Add to the end.
    Append(Vec<Arc<Track>>),
    /// Add to the beginning.
    Prepend(Vec<Arc<Track>>),
    /// Add right after the current entry ("play next", A2), or at the beginning if nothing is
    /// current.
    InsertNext(Vec<Arc<Track>>),
    /// Replace everything, as loading a playlist does.
    Replace(Vec<Arc<Track>>),
    /// Remove the selected block.
    RemoveSelected,
    /// Remove everything.
    Clear,
    /// Move the selected block.
    Move(Move),
    /// Sort the selected block, or the whole queue when one row is selected.
    Sort(SortSpec),
}

/// Why the queue is moving on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Advance {
    /// The track ended. [`RepeatMode::One`] plays it again.
    Auto,
    /// The user asked for the next track. It moves on even under [`RepeatMode::One`], wrapping
    /// like [`RepeatMode::All`].
    Skip,
}

/// What *previous* should do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Previous {
    /// Start the current track again.
    Restart,
    /// Play this entry.
    Entry(EntryId),
    /// Nothing to go back to.
    Nothing,
}

/// Where playback is in the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
enum Position {
    /// Nothing from this queue has played.
    #[default]
    None,
    /// The current entry.
    At(EntryId),
    /// The current entry was removed from just before this index. Playback continues from here.
    Gap(usize),
}

#[derive(Debug, Clone)]
struct Snapshot {
    entries: Vec<QueueEntry>,
    position: Position,
    selection: Option<Selection>,
    /// The position right after the edit, to tell whether playback moved since.
    position_after: Position,
}

/// The play queue.
#[derive(Debug, Clone, Default)]
pub struct PlayQueue {
    entries: Vec<QueueEntry>,
    position: Position,
    selection: Option<Selection>,
    next_id: u64,
    undo: VecDeque<Snapshot>,
}

impl PlayQueue {
    /// An empty queue.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The entries in play order.
    #[must_use]
    pub fn entries(&self) -> &[QueueEntry] {
        &self.entries
    }

    /// How many entries there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the queue is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The entry with this ID.
    #[must_use]
    pub fn get(&self, id: EntryId) -> Option<&QueueEntry> {
        self.index_of(id).map(|index| &self.entries[index])
    }

    /// The position of the entry with this ID.
    #[must_use]
    pub fn index_of(&self, id: EntryId) -> Option<usize> {
        self.entries.iter().position(|entry| entry.id == id)
    }

    /// The current entry: the one playing, or last played.
    #[must_use]
    pub fn current(&self) -> Option<EntryId> {
        match self.position {
            Position::At(id) => Some(id),
            Position::None | Position::Gap(_) => None,
        }
    }

    /// Whether playback is somewhere in the queue: at the current entry, or where a removed one
    /// was.
    #[must_use]
    pub fn is_started(&self) -> bool {
        self.position != Position::None
    }

    /// The current entry's position.
    #[must_use]
    pub fn current_index(&self) -> Option<usize> {
        self.current().and_then(|id| self.index_of(id))
    }

    /// Makes an entry current, as playing it does. `None` means nothing from the queue is
    /// playing. Returns `false`, changing nothing, if there's no such entry.
    pub fn set_current(&mut self, id: Option<EntryId>) -> bool {
        match id {
            None => self.position = Position::None,
            Some(id) if self.index_of(id).is_some() => self.position = Position::At(id),
            Some(_) => return false,
        }
        true
    }

    /// Marks an entry's file as present or missing. Not an edit: it isn't undone.
    pub fn set_available(&mut self, id: EntryId, available: bool) {
        if let Some(index) = self.index_of(id) {
            self.entries[index].available = available;
        }
    }

    /// Every library track the queue holds, in its entries and in its undo history, each once.
    #[must_use]
    pub fn track_ids(&self) -> Vec<TrackId> {
        let held = self.undo.iter().flat_map(|snapshot| &snapshot.entries);
        let ids: BTreeSet<TrackId> = self
            .entries
            .iter()
            .chain(held)
            .filter_map(|entry| entry.track.id)
            .collect();
        ids.into_iter().collect()
    }

    /// Swaps in the library's newer reading of its tracks, by id: in every entry, and in the undo
    /// history so an undo brings back the new tags too. A track that's the same, or that `tracks`
    /// doesn't have, stays as it was. Not an edit: nothing moves, and it isn't undone. Returns
    /// whether anything changed.
    pub fn refresh(&mut self, tracks: &HashMap<TrackId, Arc<Track>>) -> bool {
        let held = self
            .undo
            .iter_mut()
            .flat_map(|snapshot| &mut snapshot.entries);
        let mut changed = false;
        for entry in self.entries.iter_mut().chain(held) {
            let Some(newer) = entry.track.id.and_then(|id| tracks.get(&id)) else {
                continue;
            };
            if !Arc::ptr_eq(&entry.track, newer) && *entry.track != **newer {
                entry.track = Arc::clone(newer);
                changed = true;
            }
        }
        changed
    }

    /// The cursor and block selection, or `None` when the queue is empty.
    #[must_use]
    pub fn selection(&self) -> Option<Selection> {
        self.selection
    }

    /// Applies an edit, recording an undo snapshot if anything changed. Returns the IDs of the
    /// entries it added, in order.
    pub fn apply(&mut self, op: QueueOp) -> Vec<EntryId> {
        let entries = self.entries.clone();
        let (position, selection) = (self.position, self.selection);
        let added = match op {
            QueueOp::Append(tracks) => self.insert(self.entries.len(), tracks, false),
            QueueOp::Prepend(tracks) => self.insert(0, tracks, true),
            QueueOp::InsertNext(tracks) => {
                let index = match self.position {
                    Position::None => 0,
                    Position::At(id) => self.index_of(id).map_or(0, |index| index + 1),
                    Position::Gap(gap) => gap,
                };
                self.insert(index, tracks, false)
            }
            QueueOp::Replace(tracks) => {
                self.entries.clear();
                self.position = Position::None;
                self.selection = None;
                self.insert(0, tracks, false)
            }
            QueueOp::RemoveSelected => {
                self.remove_selected();
                Vec::new()
            }
            QueueOp::Clear => {
                if let Position::At(_) | Position::Gap(_) = self.position {
                    self.position = Position::Gap(0);
                }
                self.entries.clear();
                self.selection = None;
                Vec::new()
            }
            QueueOp::Move(to) => {
                self.move_selected(to);
                Vec::new()
            }
            QueueOp::Sort(spec) => {
                self.sort(&spec);
                Vec::new()
            }
        };
        if self.entries == entries {
            // An edit that changes no entries, such as replacing an empty queue with nothing or
            // moving the top row up, changes nothing else either.
            self.position = position;
            self.selection = selection;
        } else {
            if self.undo.len() == UNDO_LEVELS {
                self.undo.pop_front();
            }
            self.undo.push_back(Snapshot {
                entries,
                position,
                selection,
                position_after: self.position,
            });
        }
        added
    }

    /// Undoes the last edit. Returns `false` if there was nothing to undo.
    ///
    /// The queue and the selection come back exactly as they were. So does the current entry,
    /// unless playback has moved since the edit: then the entry now playing stays current.
    pub fn undo(&mut self) -> bool {
        let Some(snapshot) = self.undo.pop_back() else {
            return false;
        };
        let live = self.position;
        self.entries = snapshot.entries;
        self.selection = snapshot.selection;
        self.position = if live == snapshot.position_after {
            snapshot.position
        } else {
            match live {
                Position::At(id) if self.index_of(id).is_some() => live,
                // What's playing isn't in the restored queue.
                Position::At(_) => Position::Gap(self.entries.len()),
                Position::Gap(gap) => Position::Gap(gap.min(self.entries.len())),
                Position::None => Position::None,
            }
        };
        true
    }

    /// Whether there's an edit to undo.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// The entry that plays after the current one, skipping missing files.
    #[must_use]
    pub fn next_entry(&self, repeat: RepeatMode, advance: Advance) -> Option<EntryId> {
        let len = self.entries.len();
        let start = match self.position {
            Position::None => 0,
            Position::Gap(gap) => gap,
            Position::At(id) => {
                let index = self.index_of(id)?;
                if repeat == RepeatMode::One
                    && advance == Advance::Auto
                    && self.entries[index].available
                {
                    return Some(id);
                }
                index + 1
            }
        };
        let wraps = repeat != RepeatMode::Off;
        let after = start.min(len)..len;
        let before = 0..if wraps { start.min(len) } else { 0 };
        after
            .chain(before)
            .map(|index| &self.entries[index])
            .find(|entry| entry.available)
            .map(|entry| entry.id)
    }

    /// What *previous* does once `elapsed` of the current track has played: restart it after
    /// [`PREVIOUS_RESTARTS_AFTER`] or when there's nothing before it, else go back an entry,
    /// skipping missing files and wrapping unless repeat is off.
    #[must_use]
    pub fn previous_entry(&self, repeat: RepeatMode, elapsed: Duration) -> Previous {
        let len = self.entries.len();
        let (end, playing) = match self.position {
            Position::None => return Previous::Nothing,
            Position::Gap(gap) => (gap.min(len), None),
            Position::At(id) => match self.index_of(id) {
                Some(index) => (index, Some(index)),
                None => return Previous::Nothing,
            },
        };
        if elapsed > PREVIOUS_RESTARTS_AFTER {
            return Previous::Restart;
        }
        let wraps = repeat != RepeatMode::Off;
        let first_after = playing.map_or(end, |index| index + 1);
        let earlier = (0..end).rev();
        let wrapped = (first_after..if wraps { len } else { first_after }).rev();
        earlier
            .chain(wrapped)
            .map(|index| &self.entries[index])
            .find(|entry| entry.available)
            .map_or(
                if playing.is_some() {
                    Previous::Restart
                } else {
                    Previous::Nothing
                },
                |entry| Previous::Entry(entry.id),
            )
    }

    /// Moves the cursor by `delta` rows, wrapping around, and clears the block selection.
    pub fn move_cursor(&mut self, delta: isize) {
        let Some(selection) = self.selection else {
            return;
        };
        let len = isize::try_from(self.entries.len()).unwrap_or(isize::MAX);
        let cursor = isize::try_from(selection.cursor).unwrap_or(0);
        let moved = (cursor + delta).rem_euclid(len);
        self.selection = Some(Selection::at(usize::try_from(moved).unwrap_or(0)));
    }

    /// Puts the cursor on a row (clamped to the queue) and clears the block selection.
    pub fn set_cursor(&mut self, index: usize) {
        if !self.entries.is_empty() {
            self.selection = Some(Selection::at(index.min(self.entries.len() - 1)));
        }
    }

    /// Extends the block selection by moving the cursor `delta` rows, without wrapping.
    pub fn extend_selection(&mut self, delta: isize) {
        if let Some(selection) = &mut self.selection {
            let last = self.entries.len() - 1;
            selection.cursor = selection.cursor.saturating_add_signed(delta).min(last);
        }
    }

    /// Selects every entry.
    pub fn select_all(&mut self) {
        if !self.entries.is_empty() {
            self.selection = Some(Selection {
                anchor: 0,
                cursor: self.entries.len() - 1,
            });
        }
    }

    /// Clears the block selection, keeping the cursor.
    pub fn clear_selection(&mut self) {
        if let Some(selection) = self.selection {
            self.selection = Some(Selection::at(selection.cursor));
        }
    }

    /// Inserts entries for `tracks` at `index`. `before_gap` says whether an insert at the gap
    /// left by a removed current entry goes before it (prepending) or after it (everything
    /// else, so it plays next).
    fn insert(&mut self, index: usize, tracks: Vec<Arc<Track>>, before_gap: bool) -> Vec<EntryId> {
        if tracks.is_empty() {
            return Vec::new();
        }
        let count = tracks.len();
        let entries: Vec<QueueEntry> = tracks
            .into_iter()
            .map(|track| {
                self.next_id += 1;
                QueueEntry {
                    id: EntryId(self.next_id),
                    track,
                    available: true,
                }
            })
            .collect();
        let added = entries.iter().map(|entry| entry.id).collect();
        self.entries.splice(index..index, entries);
        if let Position::Gap(gap) = &mut self.position
            && (index < *gap || (index == *gap && before_gap))
        {
            *gap += count;
        }
        self.selection = Some(match self.selection {
            Some(selection) => selection.after_insert(index, count),
            None => Selection::at(0),
        });
        added
    }

    fn remove_selected(&mut self) {
        let Some(selection) = self.selection else {
            return;
        };
        let range = selection.range();
        let (start, end) = (*range.start(), *range.end());
        let count = end - start + 1;
        self.position = match self.position {
            Position::At(id) => match self.index_of(id) {
                Some(index) if range.contains(&index) => Position::Gap(start),
                _ => Position::At(id),
            },
            Position::Gap(gap) if gap > end => Position::Gap(gap - count),
            Position::Gap(gap) if gap > start => Position::Gap(start),
            other => other,
        };
        self.entries.drain(range);
        self.selection =
            (!self.entries.is_empty()).then(|| Selection::at(start.min(self.entries.len() - 1)));
    }

    fn sort(&mut self, spec: &SortSpec) {
        let Some(selection) = self.selection else {
            return;
        };
        let block = selection.count() > 1;
        let range = if block {
            selection.range()
        } else {
            0..=self.entries.len() - 1
        };
        // The cursor follows its entry in a whole-queue sort, and a gap stays in front of the
        // entry that followed it. A sorted block stays selected where it is.
        let cursor_entry = (!block).then(|| self.entries[selection.cursor].id);
        let gap_entry = match self.position {
            Position::Gap(gap) => Some(self.entries.get(gap).map(|entry| entry.id)),
            _ => None,
        };
        sort::sort(&mut self.entries[range], spec);
        if let Some(id) = cursor_entry {
            self.selection = Some(Selection::at(self.index_of(id).unwrap_or(0)));
        }
        if let Some(gap_entry) = gap_entry {
            self.position = Position::Gap(
                gap_entry
                    .and_then(|id| self.index_of(id))
                    .unwrap_or(self.entries.len()),
            );
        }
    }

    fn move_selected(&mut self, to: Move) {
        let Some(selection) = self.selection else {
            return;
        };
        let len = self.entries.len();
        let range = selection.range();
        let (start, end) = (*range.start(), *range.end());
        let count = end - start + 1;
        let target = match to {
            Move::Up if start > 0 => start - 1,
            Move::Down if end + 1 < len => start + 1,
            Move::Up | Move::Down => return,
            Move::Top => 0,
            Move::Bottom => len - count,
            Move::AfterCurrent => match self.position {
                Position::None => 0,
                Position::At(id) => match self.index_of(id) {
                    Some(current) if range.contains(&current) => return,
                    Some(current) if current < start => current + 1,
                    Some(current) => current + 1 - count,
                    None => return,
                },
                Position::Gap(gap) if gap <= start => gap,
                Position::Gap(gap) if gap > end => gap - count,
                Position::Gap(_) => return,
            },
        };
        if target == start {
            return;
        }
        // A gap stays in front of the entry that followed it, except that a block moved to the
        // gap goes in front, to play next.
        let gap_entry = match self.position {
            Position::Gap(gap) if to != Move::AfterCurrent => {
                Some(self.entries.get(gap).map(|entry| entry.id))
            }
            _ => None,
        };
        let block: Vec<QueueEntry> = self.entries.drain(range).collect();
        self.entries.splice(target..target, block);
        let delta = isize::try_from(target).unwrap_or(0) - isize::try_from(start).unwrap_or(0);
        self.selection = Some(selection.shifted(delta));
        if let Some(gap_entry) = gap_entry {
            self.position = Position::Gap(
                gap_entry
                    .and_then(|id| self.index_of(id))
                    .unwrap_or(self.entries.len()),
            );
        } else if to == Move::AfterCurrent && matches!(self.position, Position::Gap(_)) {
            self.position = Position::Gap(target);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::model::{AudioProperties, Codec, Locator};

    fn track(name: &str) -> Arc<Track> {
        let mut track = Track::untagged(
            Locator::File(PathBuf::from(format!("/music/{name}.flac"))),
            AudioProperties::new(Codec::Flac),
        );
        track.title = Some(name.to_owned());
        Arc::new(track)
    }

    fn tracks(names: &str) -> Vec<Arc<Track>> {
        names.split_whitespace().map(track).collect()
    }

    fn queue(names: &str) -> PlayQueue {
        let mut queue = PlayQueue::new();
        queue.apply(QueueOp::Append(tracks(names)));
        queue
    }

    fn titles(queue: &PlayQueue) -> String {
        queue
            .entries()
            .iter()
            .map(|entry| entry.track.title.as_deref().unwrap_or("?"))
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn id(queue: &PlayQueue, index: usize) -> EntryId {
        queue.entries()[index].id
    }

    fn title(queue: &PlayQueue, id: Option<EntryId>) -> Option<String> {
        id.and_then(|id| queue.get(id))
            .and_then(|entry| entry.track.title.clone())
    }

    fn select(queue: &mut PlayQueue, anchor: usize, cursor: usize) {
        queue.set_cursor(anchor);
        queue.extend_selection(isize::try_from(cursor).unwrap() - isize::try_from(anchor).unwrap());
    }

    #[test]
    fn adding() {
        let mut queue = queue("a b");
        let added = queue.apply(QueueOp::Append(tracks("c d")));
        assert_eq!(titles(&queue), "a b c d");
        assert_eq!(added, vec![id(&queue, 2), id(&queue, 3)]);
        queue.apply(QueueOp::Prepend(tracks("z")));
        assert_eq!(titles(&queue), "z a b c d");
        // Nothing current: "play next" goes first.
        queue.apply(QueueOp::InsertNext(tracks("n")));
        assert_eq!(titles(&queue), "n z a b c d");
        queue.set_current(Some(id(&queue, 3)));
        queue.apply(QueueOp::InsertNext(tracks("x y")));
        assert_eq!(titles(&queue), "n z a b x y c d");
        assert_eq!(title(&queue, queue.current()).as_deref(), Some("b"));
        assert_eq!(queue.apply(QueueOp::Append(Vec::new())), Vec::new());
    }

    #[test]
    fn the_same_track_twice_is_two_entries() {
        let mut queue = PlayQueue::new();
        let song = track("song");
        let added = queue.apply(QueueOp::Append(vec![Arc::clone(&song), song]));
        assert_eq!(added.len(), 2);
        assert_ne!(added[0], added[1]);
    }

    #[test]
    fn replacing_and_clearing() {
        let mut queue = queue("a b c");
        queue.set_current(Some(id(&queue, 1)));
        queue.apply(QueueOp::Replace(tracks("x y")));
        assert_eq!(titles(&queue), "x y");
        assert_eq!(queue.current(), None);
        assert_eq!(queue.selection(), Some(Selection::at(0)));
        queue.apply(QueueOp::Clear);
        assert!(queue.is_empty() && queue.selection().is_none());
    }

    #[test]
    fn removing_the_selection() {
        let mut queue = queue("a b c d e");
        select(&mut queue, 1, 2);
        assert_eq!(queue.selection().unwrap().count(), 2);
        queue.apply(QueueOp::RemoveSelected);
        assert_eq!(titles(&queue), "a d e");
        assert_eq!(queue.selection(), Some(Selection::at(1)));
        // At the end, the cursor moves up to the new last row.
        queue.set_cursor(2);
        queue.apply(QueueOp::RemoveSelected);
        assert_eq!(titles(&queue), "a d");
        assert_eq!(queue.selection(), Some(Selection::at(1)));
    }

    #[test]
    fn removing_the_current_entry_continues_after_it() {
        let mut queue = queue("a b c d");
        queue.set_current(Some(id(&queue, 1)));
        select(&mut queue, 1, 2);
        queue.apply(QueueOp::RemoveSelected);
        assert_eq!(queue.current(), None);
        let next = queue.next_entry(RepeatMode::Off, Advance::Auto);
        assert_eq!(title(&queue, next).as_deref(), Some("d"));
        // "Play next" goes into the gap.
        queue.apply(QueueOp::InsertNext(tracks("n")));
        assert_eq!(titles(&queue), "a n d");
        let next = queue.next_entry(RepeatMode::Off, Advance::Auto);
        assert_eq!(title(&queue, next).as_deref(), Some("n"));
        // Prepending goes before it.
        queue.apply(QueueOp::Prepend(tracks("p")));
        let next = queue.next_entry(RepeatMode::Off, Advance::Auto);
        assert_eq!(title(&queue, next).as_deref(), Some("n"));
        let back = queue.previous_entry(RepeatMode::Off, Duration::ZERO);
        assert_eq!(back, Previous::Entry(id(&queue, 1)));
    }

    #[test]
    fn clearing_while_playing_then_adding() {
        let mut queue = queue("a b");
        queue.set_current(Some(id(&queue, 0)));
        queue.apply(QueueOp::Clear);
        queue.apply(QueueOp::Append(tracks("x y")));
        let next = queue.next_entry(RepeatMode::Off, Advance::Auto);
        assert_eq!(title(&queue, next).as_deref(), Some("x"));
    }

    #[test]
    fn moving_blocks() {
        let mut queue = queue("a b c d e");
        queue.set_current(Some(id(&queue, 0)));
        select(&mut queue, 2, 3);
        queue.apply(QueueOp::Move(Move::Up));
        assert_eq!(titles(&queue), "a c d b e");
        assert_eq!(
            queue.selection(),
            Some(Selection {
                anchor: 1,
                cursor: 2
            })
        );
        queue.apply(QueueOp::Move(Move::Bottom));
        assert_eq!(titles(&queue), "a b e c d");
        queue.apply(QueueOp::Move(Move::Top));
        assert_eq!(titles(&queue), "c d a b e");
        queue.apply(QueueOp::Move(Move::Down));
        assert_eq!(titles(&queue), "a c d b e");
        // The current entry is still `a`, wherever it went.
        assert_eq!(title(&queue, queue.current()).as_deref(), Some("a"));
        queue.apply(QueueOp::Move(Move::AfterCurrent));
        assert_eq!(titles(&queue), "a c d b e");
        queue.set_cursor(4);
        queue.apply(QueueOp::Move(Move::AfterCurrent));
        assert_eq!(titles(&queue), "a e c d b");
    }

    #[test]
    fn edits_that_change_no_entries_change_nothing() {
        let mut queue = queue("a");
        queue.set_current(Some(id(&queue, 0)));
        queue.set_cursor(0);
        queue.apply(QueueOp::RemoveSelected);
        // An empty queue with a gap: replacing it with nothing keeps the gap.
        queue.apply(QueueOp::Replace(Vec::new()));
        queue.apply(QueueOp::Clear);
        queue.apply(QueueOp::Append(tracks("b")));
        let next = queue.next_entry(RepeatMode::Off, Advance::Auto);
        assert_eq!(title(&queue, next).as_deref(), Some("b"));
    }

    #[test]
    fn moves_that_go_nowhere_are_not_edits() {
        let mut queue = queue("a b c");
        queue.set_cursor(0);
        queue.apply(QueueOp::Move(Move::Up));
        queue.apply(QueueOp::Move(Move::Top));
        queue.set_cursor(2);
        queue.apply(QueueOp::Move(Move::Down));
        queue.set_current(Some(id(&queue, 2)));
        queue.apply(QueueOp::Move(Move::AfterCurrent));
        assert_eq!(titles(&queue), "a b c");
        // Only the initial append can be undone.
        assert!(queue.undo());
        assert!(!queue.can_undo());
    }

    #[test]
    fn moving_after_a_removed_current_entry() {
        let mut queue = queue("a b c d e");
        queue.set_current(Some(id(&queue, 1)));
        queue.set_cursor(1);
        queue.apply(QueueOp::RemoveSelected);
        // a | c d e, with the gap before c. Move e to play next.
        queue.set_cursor(3);
        queue.apply(QueueOp::Move(Move::AfterCurrent));
        assert_eq!(titles(&queue), "a e c d");
        let next = queue.next_entry(RepeatMode::Off, Advance::Auto);
        assert_eq!(title(&queue, next).as_deref(), Some("e"));
        // Other moves keep the gap in front of the entry after it.
        queue.set_cursor(1);
        queue.apply(QueueOp::Move(Move::Bottom));
        assert_eq!(titles(&queue), "a c d e");
        let next = queue.next_entry(RepeatMode::Off, Advance::Auto);
        assert_eq!(title(&queue, next).as_deref(), Some("e"));
    }

    #[test]
    fn next_under_each_repeat_mode() {
        let mut abc = queue("a b c");
        let next =
            |queue: &PlayQueue, repeat, advance| title(queue, queue.next_entry(repeat, advance));
        // Nothing played yet: the first entry.
        assert_eq!(
            next(&abc, RepeatMode::Off, Advance::Auto).as_deref(),
            Some("a")
        );
        abc.set_current(Some(id(&abc, 2)));
        assert_eq!(next(&abc, RepeatMode::Off, Advance::Auto), None);
        assert_eq!(
            next(&abc, RepeatMode::All, Advance::Auto).as_deref(),
            Some("a")
        );
        assert_eq!(
            next(&abc, RepeatMode::One, Advance::Auto).as_deref(),
            Some("c")
        );
        // Skipping under repeat one moves on, wrapping.
        assert_eq!(
            next(&abc, RepeatMode::One, Advance::Skip).as_deref(),
            Some("a")
        );
        abc.set_current(Some(id(&abc, 0)));
        assert_eq!(
            next(&abc, RepeatMode::Off, Advance::Skip).as_deref(),
            Some("b")
        );
        // A single entry repeats under all.
        let mut single = queue("solo");
        single.set_current(Some(id(&single, 0)));
        assert_eq!(
            next(&single, RepeatMode::All, Advance::Auto).as_deref(),
            Some("solo")
        );
    }

    #[test]
    fn missing_files_are_skipped() {
        let mut queue = queue("a b c d");
        queue.set_current(Some(id(&queue, 0)));
        queue.set_available(id(&queue, 1), false);
        queue.set_available(id(&queue, 2), false);
        let next = queue.next_entry(RepeatMode::Off, Advance::Auto);
        assert_eq!(title(&queue, next).as_deref(), Some("d"));
        queue.set_current(Some(id(&queue, 3)));
        assert_eq!(
            queue.previous_entry(RepeatMode::Off, Duration::ZERO),
            Previous::Entry(id(&queue, 0))
        );
        // Repeat one doesn't repeat a file that has gone missing.
        queue.set_available(id(&queue, 3), false);
        let next = queue.next_entry(RepeatMode::One, Advance::Auto);
        assert_eq!(title(&queue, next).as_deref(), Some("a"));
        for index in 0..4 {
            queue.set_available(id(&queue, index), false);
        }
        assert_eq!(queue.next_entry(RepeatMode::All, Advance::Auto), None);
    }

    #[test]
    fn previous_restarts_after_three_seconds() {
        let mut queue = queue("a b c");
        assert_eq!(
            queue.previous_entry(RepeatMode::Off, Duration::ZERO),
            Previous::Nothing
        );
        queue.set_current(Some(id(&queue, 1)));
        let just_started = Duration::from_secs(2);
        assert_eq!(
            queue.previous_entry(RepeatMode::Off, just_started),
            Previous::Entry(id(&queue, 0))
        );
        assert_eq!(
            queue.previous_entry(RepeatMode::Off, PREVIOUS_RESTARTS_AFTER),
            Previous::Entry(id(&queue, 0))
        );
        let later = PREVIOUS_RESTARTS_AFTER + Duration::from_millis(1);
        assert_eq!(
            queue.previous_entry(RepeatMode::Off, later),
            Previous::Restart
        );
        // At the top, previous restarts unless repeat wraps.
        queue.set_current(Some(id(&queue, 0)));
        assert_eq!(
            queue.previous_entry(RepeatMode::Off, Duration::ZERO),
            Previous::Restart
        );
        assert_eq!(
            queue.previous_entry(RepeatMode::All, Duration::ZERO),
            Previous::Entry(id(&queue, 2))
        );
        assert_eq!(
            queue.previous_entry(RepeatMode::One, Duration::ZERO),
            Previous::Entry(id(&queue, 2))
        );
    }

    #[test]
    fn undo_restores_the_queue_and_selection() {
        let mut queue = queue("a b c");
        select(&mut queue, 0, 1);
        queue.apply(QueueOp::RemoveSelected);
        queue.apply(QueueOp::Append(tracks("d")));
        assert_eq!(titles(&queue), "c d");
        assert!(queue.undo());
        assert_eq!(titles(&queue), "c");
        assert!(queue.undo());
        assert_eq!(titles(&queue), "a b c");
        assert_eq!(
            queue.selection(),
            Some(Selection {
                anchor: 0,
                cursor: 1
            })
        );
        assert!(queue.undo());
        assert!(queue.is_empty());
        assert!(!queue.undo());
    }

    #[test]
    fn undo_keeps_what_is_playing() {
        let mut queue = queue("a b c");
        queue.set_current(Some(id(&queue, 0)));
        queue.apply(QueueOp::Append(tracks("d")));
        // Playback moves on, then the append is undone.
        queue.set_current(Some(id(&queue, 2)));
        queue.undo();
        assert_eq!(title(&queue, queue.current()).as_deref(), Some("c"));
        // Undoing an append whose entry is now playing leaves a gap at the end.
        queue.apply(QueueOp::Append(tracks("e")));
        queue.set_current(Some(id(&queue, 3)));
        queue.undo();
        assert_eq!(queue.current(), None);
        assert_eq!(queue.next_entry(RepeatMode::Off, Advance::Auto), None);
    }

    #[test]
    fn undo_is_limited() {
        let mut queue = PlayQueue::new();
        for _ in 0..UNDO_LEVELS + 5 {
            queue.apply(QueueOp::Append(tracks("x")));
        }
        let mut undone = 0;
        while queue.undo() {
            undone += 1;
        }
        assert_eq!(undone, UNDO_LEVELS);
        assert_eq!(queue.len(), 5);
    }

    #[test]
    fn the_cursor_wraps_and_the_selection_does_not() {
        let mut queue = queue("a b c");
        queue.set_cursor(0);
        queue.move_cursor(-1);
        assert_eq!(queue.selection(), Some(Selection::at(2)));
        queue.move_cursor(1);
        assert_eq!(queue.selection(), Some(Selection::at(0)));
        queue.extend_selection(5);
        assert_eq!(
            queue.selection(),
            Some(Selection {
                anchor: 0,
                cursor: 2
            })
        );
        queue.extend_selection(-5);
        assert_eq!(queue.selection(), Some(Selection::at(0)));
        queue.select_all();
        assert_eq!(queue.selection().unwrap().count(), 3);
        queue.clear_selection();
        assert_eq!(queue.selection(), Some(Selection::at(2)));
        queue.set_cursor(99);
        assert_eq!(queue.selection(), Some(Selection::at(2)));
        let mut empty = PlayQueue::new();
        empty.move_cursor(1);
        empty.select_all();
        assert_eq!(empty.selection(), None);
    }

    #[test]
    fn current_entries_must_exist() {
        let mut queue = queue("a");
        assert!(!queue.set_current(Some(EntryId(999))));
        assert!(queue.set_current(Some(id(&queue, 0))));
        assert_eq!(queue.current_index(), Some(0));
        assert!(queue.set_current(None));
        assert_eq!(queue.current(), None);
    }

    /// Library track `id`, named `name`, with this title.
    fn library_track(id: i64, name: &str, title: &str) -> Arc<Track> {
        let mut track = (*track(name)).clone();
        track.id = Some(TrackId(id));
        track.title = Some(title.to_owned());
        Arc::new(track)
    }

    /// A queue of library tracks 1, 2, … named and titled `names`.
    fn library_queue(names: &str) -> PlayQueue {
        let tracks = (1..)
            .zip(names.split_whitespace())
            .map(|(id, name)| library_track(id, name, name))
            .collect();
        let mut queue = PlayQueue::new();
        queue.apply(QueueOp::Append(tracks));
        queue
    }

    /// Library track `id` of `library_queue`, with a new title.
    fn retitled(id: i64, name: &str, title: &str) -> (TrackId, Arc<Track>) {
        (TrackId(id), library_track(id, name, title))
    }

    #[test]
    fn refreshed_tracks_change_in_place() {
        let mut queue = library_queue("a b c");
        queue.set_current(Some(id(&queue, 1)));
        queue.set_cursor(2);
        let ids: Vec<EntryId> = queue.entries().iter().map(|entry| entry.id).collect();
        let newer = HashMap::from([retitled(2, "b", "B"), retitled(3, "c", "c")]);
        assert!(queue.refresh(&newer));
        assert_eq!(titles(&queue), "a B c");
        let after: Vec<EntryId> = queue.entries().iter().map(|entry| entry.id).collect();
        assert_eq!(after, ids);
        assert_eq!(queue.current_index(), Some(1));
        assert_eq!(queue.selection(), Some(Selection::at(2)));
        // The same tags again change nothing.
        let same = HashMap::from([retitled(2, "b", "B")]);
        assert!(!queue.refresh(&same));
    }

    #[test]
    fn a_refresh_isnt_undone_and_reaches_the_undo_history() {
        let mut queue = library_queue("a b");
        queue.set_cursor(0);
        queue.apply(QueueOp::RemoveSelected);
        // Track 1 is only in the undo history now.
        assert_eq!(queue.track_ids(), vec![TrackId(1), TrackId(2)]);
        let newer = HashMap::from([retitled(1, "a", "A"), retitled(2, "b", "B")]);
        assert!(queue.refresh(&newer));
        assert_eq!(titles(&queue), "B");
        assert!(queue.undo());
        assert_eq!(titles(&queue), "A B");
        // The refresh wasn't an edit of its own: that undo was the removal's, and the append's
        // is next.
        assert!(queue.undo());
        assert_eq!(titles(&queue), "");
    }

    #[test]
    fn files_outside_the_library_arent_refreshed() {
        let mut queue = queue("a");
        assert_eq!(queue.track_ids(), []);
        let mut stray = (*queue.entries()[0].track).clone();
        stray.title = Some("A".to_owned());
        assert!(!queue.refresh(&HashMap::from([(TrackId(1), Arc::new(stray))])));
        assert_eq!(titles(&queue), "a");
    }

    #[test]
    fn repeat_cycles() {
        assert_eq!(RepeatMode::Off.cycle(), RepeatMode::All);
        assert_eq!(RepeatMode::All.cycle(), RepeatMode::One);
        assert_eq!(RepeatMode::One.cycle(), RepeatMode::Off);
        assert_eq!(RepeatMode::default(), RepeatMode::Off);
    }
}
