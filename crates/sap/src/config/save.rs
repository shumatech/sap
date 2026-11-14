// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Writing the settings changed in Settings back to `config.toml` (DESIGN.md §3.9a), keeping
//! everything else in the file as it is: its comments, its order, and hand edits made since sap
//! started.

use std::fs;
use std::io;
use std::path::Path;

use toml_edit::{DocumentMut, Item, TableLike, TomlError, Value};

use super::template::DEFAULT_FILE;

/// Why the settings weren't written.
#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    /// The file isn't TOML any more (a hand edit gone wrong), so it's left alone.
    #[error("{file} line {line}: {message}")]
    Parse {
        /// The file's name.
        file: String,
        /// The line, counting from 1.
        line: usize,
        /// What's wrong there.
        message: String,
    },
    /// A table the settings go in isn't a table (`ui = 3`).
    #[error("{file}: [{table}] isn't a table")]
    NotATable {
        /// The file's name.
        file: String,
        /// The table.
        table: String,
    },
    /// The file couldn't be read or written.
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Writes `changes` (each a `table.key` and its value) to the config file at `path`. The file is
/// read again now, and only those keys' values change, in place; a key it doesn't have goes at
/// the end of its table, and a table it doesn't have at the end of the file. A file that's gone
/// is written again from the commented defaults first. It's written through a temporary file
/// renamed over it.
///
/// # Errors
///
/// The file doesn't parse (it's left as it is), or can't be read or written.
pub fn save_changes(path: &Path, changes: &[(&str, Value)]) -> Result<(), SaveError> {
    let file = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => DEFAULT_FILE.to_owned(),
        Err(error) => return Err(error.into()),
    };
    let mut document: DocumentMut = text
        .parse()
        .map_err(|error: TomlError| parse_error(&file, &text, &error))?;
    for (key, value) in changes {
        let Some((table, name)) = key.split_once('.') else {
            continue;
        };
        let table_item = document
            .as_table_mut()
            .entry(table)
            .or_insert_with(toml_edit::table);
        let Some(table_like) = table_item.as_table_like_mut() else {
            return Err(SaveError::NotATable {
                file,
                table: table.to_owned(),
            });
        };
        set(table_like, name, value.clone());
    }
    write(path, document.to_string().as_bytes())?;
    Ok(())
}

/// Sets `name` in `table` to `value`, keeping the spacing and comment around an old value.
fn set(table: &mut dyn TableLike, name: &str, mut value: Value) {
    match table.get_mut(name) {
        Some(Item::Value(old)) => {
            *value.decor_mut() = old.decor().clone();
            *old = value;
        }
        Some(item) => *item = Item::Value(value),
        None => {
            table.insert(name, Item::Value(value));
        }
    }
}

fn parse_error(file: &str, text: &str, error: &TomlError) -> SaveError {
    let at = error.span().map_or(0, |span| span.start);
    let line = text[..at.min(text.len())].matches('\n').count() + 1;
    SaveError::Parse {
        file: file.to_owned(),
        line,
        message: error.message().trim().to_owned(),
    }
}

/// Writes `bytes` to `path` through a temporary file in its folder, renamed over it.
fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dir)?;
    let name = path
        .file_name()
        .map_or_else(|| "config.toml".into(), |name| name.to_string_lossy());
    let temporary = dir.join(format!(".{name}.tmp"));
    fs::write(&temporary, bytes)?;
    if let Err(error) = fs::rename(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
