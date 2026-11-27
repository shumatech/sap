// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The library database (DESIGN.md §4.7): opening it, the pragmas, and the schema migrations.

pub mod columns;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, Transaction};
use rusqlite_migration::{HookResult, M, MigrationDefinitionError, Migrations};
use sap_core::dedup::normalize;

/// The schema, one migration per version. Released migrations are never edited: a change is a
/// new migration.
#[must_use]
pub fn migrations() -> Migrations<'static> {
    Migrations::new(vec![
        M::up(include_str!("migrations/0001_initial.sql")),
        M::up(include_str!("migrations/0002_playlists.sql")),
        M::up(include_str!("migrations/0003_playlist_kinds.sql")),
        M::up(include_str!("migrations/0004_replaygain_peaks.sql")),
        M::up(include_str!("migrations/0005_track_genres.sql")),
        M::up_with_hook(
            include_str!("migrations/0006_editions.sql"),
            fill_title_keys,
        ),
    ])
}

/// Fills in each album's `title_key`, its title normalized as album identity normalizes it.
fn fill_title_keys(tx: &Transaction<'_>) -> HookResult {
    let titles = tx
        .prepare("SELECT id, title FROM albums")?
        .query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut update = tx.prepare("UPDATE albums SET title_key = ?2 WHERE id = ?1")?;
    for (id, title) in titles {
        update.execute(rusqlite::params![id, normalize(&title)])?;
    }
    Ok(())
}

/// How long a connection waits for another one's lock before giving up.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// What can go wrong with the database.
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    /// The schema version is newer than this sap knows.
    #[error("the library database was made by a newer version of sap")]
    TooNew,
    /// A migration failed.
    #[error("can't update the library database: {0}")]
    Migration(#[source] rusqlite_migration::Error),
    /// SQLite reported an error.
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    /// The database's directory can't be created.
    #[error("can't create {}: {source}", path.display())]
    Directory {
        /// The directory.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// A path that isn't UTF-8, which the database can't store.
    #[error("{} isn't valid UTF-8", .0.display())]
    NotUtf8(PathBuf),
    /// A column holds a value sap doesn't understand.
    #[error("unexpected value {value:?} in {column}")]
    Corrupt {
        /// The column.
        column: &'static str,
        /// The value.
        value: String,
    },
}

impl From<rusqlite_migration::Error> for DbError {
    fn from(error: rusqlite_migration::Error) -> Self {
        match error {
            rusqlite_migration::Error::MigrationDefinition(
                MigrationDefinitionError::DatabaseTooFarAhead,
            ) => Self::TooNew,
            rusqlite_migration::Error::RusqliteError { err, .. } => Self::Sqlite(err),
            other => Self::Migration(other),
        }
    }
}

/// An open, migrated library database.
#[derive(Debug)]
pub struct LibraryDb {
    conn: Connection,
    path: Option<PathBuf>,
}

impl LibraryDb {
    /// Opens the database at `path`, creating it and its directory if needed, and migrates it to
    /// the current schema.
    ///
    /// # Errors
    ///
    /// The directory or file can't be created or opened, the file isn't a database, it was made by
    /// a newer sap, or a migration fails.
    pub fn open(path: &Path) -> Result<Self, DbError> {
        if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
            fs::create_dir_all(dir).map_err(|source| DbError::Directory {
                path: dir.to_owned(),
                source,
            })?;
        }
        let conn = Connection::open(path)?;
        // WAL lets the UI's reads run during a scan's writes (DESIGN.md §4.3).
        let mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
        debug_assert_eq!(mode, "wal");
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        Self::finish(conn, Some(path.to_owned()))
    }

    /// A new, empty database in memory.
    ///
    /// # Errors
    ///
    /// SQLite fails to create it or the schema.
    pub fn open_in_memory() -> Result<Self, DbError> {
        Self::finish(Connection::open_in_memory()?, None)
    }

    fn finish(mut conn: Connection, path: Option<PathBuf>) -> Result<Self, DbError> {
        conn.pragma_update(None, "foreign_keys", true)?;
        conn.busy_timeout(BUSY_TIMEOUT)?;
        migrations().to_latest(&mut conn)?;
        Ok(Self { conn, path })
    }

    /// The database file, or `None` in memory.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// The schema version.
    ///
    /// # Errors
    ///
    /// SQLite fails to read it.
    pub fn schema_version(&self) -> Result<u32, DbError> {
        Ok(self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))?)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    pub(crate) fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }
}

#[cfg(test)]
mod tests;
