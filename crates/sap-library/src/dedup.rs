// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Keeping exactly one copy of each track preferred (DESIGN.md §3.10). [`crate::WriteConn`]
//! records which copies its changes touch and re-ranks just those groups when it commits.

use std::collections::{BTreeSet, HashMap};

use rusqlite::{Connection, params};
use sap_core::dedup::{Candidate, TrackIdentity, group, pick_preferred, tag_completeness};
use sap_core::model::Track;

use crate::db::DbError;
use crate::read::{TRACK_COLUMN_COUNT, TRACK_COLUMNS, track_from_row};

/// The identity keys and MusicBrainz recordings of copies a change touched: their groups need
/// re-ranking.
#[derive(Debug, Default)]
pub(crate) struct Touched {
    keys: BTreeSet<String>,
    recordings: BTreeSet<String>,
}

impl Touched {
    pub(crate) fn add(&mut self, key: Option<String>, recording: Option<String>) {
        self.keys.extend(key);
        self.recordings.extend(recording);
    }

    pub(crate) fn add_identity(&mut self, identity: &TrackIdentity) {
        self.add(identity.key.clone(), identity.recording.clone());
    }

    fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.recordings.is_empty()
    }
}

/// A copy as re-ranking sees it.
struct Row {
    track: Track,
    identity: TrackIdentity,
    source_priority: u32,
    preferred: bool,
    copy_group: Option<i64>,
}

/// Re-ranks every group of copies that `touched` reaches: all rows sharing a touched identity key
/// or recording, and the rows sharing theirs, until nothing new turns up. Within each group the
/// best copy (`core::dedup::pick_preferred`) is preferred and the rest are alternates; every copy
/// in a group of two or more has the preferred copy's id as its `copy_group`.
pub(crate) fn rerank(conn: &Connection, mut touched: Touched) -> Result<(), DbError> {
    let mut rows: HashMap<i64, Row> = HashMap::new();
    let mut queried = Touched::default();
    while !touched.is_empty() {
        let found = load(conn, &touched, &rows)?;
        queried.keys.append(&mut touched.keys);
        queried.recordings.append(&mut touched.recordings);
        for row in &found {
            if let Some(key) = &row.identity.key
                && !queried.keys.contains(key)
            {
                touched.keys.insert(key.clone());
            }
            if let Some(recording) = &row.identity.recording
                && !queried.recordings.contains(recording)
            {
                touched.recordings.insert(recording.clone());
            }
        }
        for row in found {
            if let Some(id) = row.track.id {
                rows.insert(id.0, row);
            }
        }
    }

    let mut rows: Vec<Row> = rows.into_values().collect();
    rows.sort_by_key(|row| row.track.id.map(|id| id.0));
    let mut update =
        conn.prepare_cached("UPDATE tracks SET preferred = ?2, copy_group = ?3 WHERE id = ?1")?;
    for cluster in clusters(&rows) {
        let identities: Vec<TrackIdentity> = cluster
            .iter()
            .map(|&index| rows[index].identity.clone())
            .collect();
        for copies in group(&identities) {
            let members: Vec<&Row> = copies.iter().map(|&i| &rows[cluster[i]]).collect();
            let candidates: Vec<Candidate<'_>> = members
                .iter()
                .map(|row| Candidate {
                    audio: &row.track.audio,
                    source_priority: row.source_priority,
                    // Embedded art isn't known while scanning; it counts the same for every copy.
                    completeness: tag_completeness(&row.track, false),
                    locator: &row.track.locator,
                })
                .collect();
            let best = pick_preferred(&candidates).unwrap_or(0);
            let best_id = members[best].track.id.map(|id| id.0);
            let copy_group = (members.len() > 1).then_some(best_id).flatten();
            for (index, row) in members.iter().enumerate() {
                let preferred = index == best;
                if row.preferred != preferred || row.copy_group != copy_group {
                    let id = row.track.id.map(|id| id.0);
                    update.execute(params![id, preferred, copy_group])?;
                }
            }
        }
    }
    Ok(())
}

/// The rows with any of `touched`'s keys or recordings that aren't in `known` yet.
fn load(
    conn: &Connection,
    touched: &Touched,
    known: &HashMap<i64, Row>,
) -> Result<Vec<Row>, DbError> {
    let list = |values: &BTreeSet<String>| json_strings(values.iter().map(String::as_str));
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {TRACK_COLUMNS}, s.priority, t.preferred, t.copy_group FROM tracks t \
         JOIN sources s ON s.id = t.source_id \
         WHERE t.identity_key IN (SELECT value FROM json_each(?1)) \
            OR t.recording_id IN (SELECT value FROM json_each(?2))"
    ))?;
    let mut result = statement.query(params![list(&touched.keys), list(&touched.recordings)])?;
    let mut rows = Vec::new();
    while let Some(row) = result.next()? {
        let track = track_from_row(row)?;
        if track.id.is_some_and(|id| known.contains_key(&id.0)) {
            continue;
        }
        let priority: i64 = row.get(TRACK_COLUMN_COUNT)?;
        rows.push(Row {
            identity: TrackIdentity::of(&track),
            track,
            source_priority: u32::try_from(priority).unwrap_or(u32::MAX),
            preferred: row.get(TRACK_COLUMN_COUNT + 1)?,
            copy_group: row.get(TRACK_COLUMN_COUNT + 2)?,
        });
    }
    Ok(rows)
}

/// Rows connected by a shared identity key or recording, as lists of indices: only rows in one
/// cluster can be copies of each other, so grouping (which compares every pair) runs per cluster.
fn clusters(rows: &[Row]) -> Vec<Vec<usize>> {
    fn root(parent: &mut [usize], mut index: usize) -> usize {
        while parent[index] != index {
            parent[index] = parent[parent[index]];
            index = parent[index];
        }
        index
    }
    let mut parent: Vec<usize> = (0..rows.len()).collect();
    // The first row with each key, and with each recording.
    let mut by_key: HashMap<&str, usize> = HashMap::new();
    let mut by_recording: HashMap<&str, usize> = HashMap::new();
    for (index, row) in rows.iter().enumerate() {
        let firsts = [
            row.identity
                .key
                .as_deref()
                .map(|key| *by_key.entry(key).or_insert(index)),
            row.identity
                .recording
                .as_deref()
                .map(|recording| *by_recording.entry(recording).or_insert(index)),
        ];
        for first in firsts.into_iter().flatten() {
            let (a, b) = (root(&mut parent, first), root(&mut parent, index));
            parent[a.max(b)] = a.min(b);
        }
    }
    let mut clusters: HashMap<usize, Vec<usize>> = HashMap::new();
    for index in 0..rows.len() {
        let root = root(&mut parent, index);
        clusters.entry(root).or_default().push(index);
    }
    let mut clusters: Vec<Vec<usize>> = clusters.into_values().collect();
    clusters.sort();
    clusters
}

/// A JSON array of strings, for `json_each`. Identity keys hold a control character as a
/// separator, which JSON requires escaped.
fn json_strings<'a>(values: impl Iterator<Item = &'a str>) -> String {
    use std::fmt::Write as _;

    let mut json = String::from("[");
    for (index, value) in values.enumerate() {
        if index > 0 {
            json.push(',');
        }
        json.push('"');
        for c in value.chars() {
            match c {
                '"' => json.push_str("\\\""),
                '\\' => json.push_str("\\\\"),
                c if u32::from(c) < 0x20 => {
                    // Writing to a String can't fail.
                    let _ = write!(json, "\\u{:04x}", u32::from(c));
                }
                c => json.push(c),
            }
        }
        json.push('"');
    }
    json.push(']');
    json
}

#[cfg(test)]
mod tests;
