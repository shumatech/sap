// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Keeping exactly one copy of each track preferred (DESIGN.md §3.10). [`crate::WriteConn`]
//! records which copies its changes touch and re-ranks just those groups when it commits.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, params};
use sap_core::dedup::{Candidate, TrackIdentity, group, pick_preferred, tag_completeness};
use sap_core::model::{Track, TrackId};

use crate::db::DbError;
use crate::read::{TRACK_COLUMN_COUNT, TRACK_COLUMNS, track_from_row};
use crate::write::id_list;

/// The identity keys of copies a change touched, whose groups need re-ranking, and the tracks it
/// wrote, which may have lost their key and with it their group.
#[derive(Debug, Default)]
pub(crate) struct Touched {
    keys: BTreeSet<String>,
    tracks: BTreeSet<TrackId>,
}

impl Touched {
    pub(crate) fn add_key(&mut self, key: Option<String>) {
        self.keys.extend(key);
    }

    pub(crate) fn add_track(&mut self, id: TrackId) {
        self.tracks.insert(id);
    }

    fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.tracks.is_empty()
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

/// Re-ranks every group of copies that `touched` reaches. Copies always share an identity key
/// (`core::dedup`), so the rows with a touched key are every copy there is to compare. Within
/// each group the best copy (`core::dedup::pick_preferred`) is preferred and the rest are
/// alternates; every copy in a group of two or more has the preferred copy's id as its
/// `copy_group`. A track without a key is a copy of nothing.
pub(crate) fn rerank(conn: &Connection, touched: &Touched) -> Result<(), DbError> {
    if touched.is_empty() {
        return Ok(());
    }
    let mut by_key: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    let mut singles: Vec<Row> = Vec::new();
    for row in load(conn, touched)? {
        match &row.identity.key {
            Some(key) => by_key.entry(key.clone()).or_default().push(row),
            None => singles.push(row),
        }
    }

    let mut update =
        conn.prepare_cached("UPDATE tracks SET preferred = ?2, copy_group = ?3 WHERE id = ?1")?;
    let mut set = |row: &Row, preferred: bool, copy_group: Option<i64>| -> Result<(), DbError> {
        if row.preferred != preferred || row.copy_group != copy_group {
            let id = row.track.id.map(|id| id.0);
            update.execute(params![id, preferred, copy_group])?;
        }
        Ok(())
    };
    for row in &singles {
        set(row, true, None)?;
    }
    for rows in by_key.values() {
        let identities: Vec<TrackIdentity> = rows.iter().map(|row| row.identity.clone()).collect();
        for copies in group(&identities) {
            let members: Vec<&Row> = copies.iter().map(|&i| &rows[i]).collect();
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
                set(row, index == best, copy_group)?;
            }
        }
    }
    Ok(())
}

/// The rows with any of `touched`'s keys, and its tracks, in id order.
fn load(conn: &Connection, touched: &Touched) -> Result<Vec<Row>, DbError> {
    let keys = json_strings(touched.keys.iter().map(String::as_str));
    let tracks = id_list(&touched.tracks.iter().copied().collect::<Vec<_>>());
    let mut statement = conn.prepare_cached(&format!(
        "SELECT {TRACK_COLUMNS}, s.priority, t.preferred, t.copy_group FROM tracks t \
         JOIN sources s ON s.id = t.source_id \
         WHERE t.identity_key IN (SELECT value FROM json_each(?1)) \
            OR t.id IN (SELECT value FROM json_each(?2)) \
         ORDER BY t.id"
    ))?;
    let mut result = statement.query(params![keys, tracks])?;
    let mut rows = Vec::new();
    while let Some(row) = result.next()? {
        let track = track_from_row(row)?;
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
