// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Counts the library's SQL statements, for the work budgets (DESIGN.md §7.7): how many a
//! keystroke or a frame runs. Counting needs the `counters` feature, which has SQLite report
//! each statement as it finishes; without it nothing is counted and the count stays 0.

use std::sync::atomic::{AtomicU64, Ordering};

use rusqlite::Connection;

/// The statements run on every connection so far.
static STATEMENTS: AtomicU64 = AtomicU64::new(0);

/// How many SQL statements the library's connections have run, in this process.
#[must_use]
pub fn statements() -> u64 {
    STATEMENTS.load(Ordering::Relaxed)
}

/// Counts what `conn` runs, with the `counters` feature.
pub(crate) fn watch(conn: &Connection) {
    #[cfg(feature = "counters")]
    conn.trace_v2(
        rusqlite::trace::TraceEventCodes::SQLITE_TRACE_PROFILE,
        Some(count),
    );
    #[cfg(not(feature = "counters"))]
    let _ = conn;
}

// rusqlite's tracer is a `fn(TraceEvent)`, which takes the event by value.
#[cfg(feature = "counters")]
#[allow(clippy::needless_pass_by_value)]
fn count(event: rusqlite::trace::TraceEvent<'_>) {
    if matches!(event, rusqlite::trace::TraceEvent::Profile(..)) {
        STATEMENTS.fetch_add(1, Ordering::Relaxed);
    }
}

#[cfg(all(test, feature = "counters"))]
mod tests {
    use super::*;

    #[test]
    fn each_statement_run_counts_once() {
        let conn = Connection::open_in_memory().unwrap();
        watch(&conn);
        let before = statements();
        conn.execute_batch("CREATE TABLE t (x); INSERT INTO t VALUES (1), (2);")
            .unwrap();
        let rows: i64 = conn
            .query_row("SELECT count(*) FROM t", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 2);
        assert_eq!(statements() - before, 3);
    }
}
