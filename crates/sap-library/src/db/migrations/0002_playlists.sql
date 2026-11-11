-- Copyright (c) 2026 Scott Shumate
-- SPDX-License-Identifier: MIT

-- Every playlist the Playlists view lists (DESIGN.md §3.8), wherever its file is. `kind` says
-- what it's made of:
--   'file': an M3U file at `path`; `name` is NULL, the file's name without its extension.
-- Kinds to come (v2) have no file and keep their own `name`, such as a saved filter.
CREATE TABLE playlists (
    id       INTEGER PRIMARY KEY,
    kind     TEXT    NOT NULL,
    path     TEXT    UNIQUE,
    name     TEXT,
    added_at INTEGER NOT NULL
) STRICT;

INSERT INTO playlists (kind, path, added_at)
    SELECT 'file', path, added_at FROM external_playlists ORDER BY added_at, path;

DROP TABLE external_playlists;
