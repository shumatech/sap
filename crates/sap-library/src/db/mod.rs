// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The library database (DESIGN.md §4.7): opening it, the pragmas, and the schema migrations.

pub mod columns;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::Connection;
use rusqlite_migration::{M, MigrationDefinitionError, Migrations};

/// The schema, one migration per release that changed it (DESIGN.md §4.7). Released migrations
/// are never edited. Between releases, a schema change is a new migration, and before a release
/// the migrations added since the last one are squashed into one; before the first release,
/// that's `0001`.
#[must_use]
pub fn migrations() -> Migrations<'static> {
    Migrations::new(vec![
        M::up(include_str!("migrations/0001_initial.sql")),
        M::up(include_str!("migrations/0002_drop_tracks_preferred.sql")),
    ])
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
        crate::counters::watch(&conn);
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
