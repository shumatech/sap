-- Copyright (c) 2026 Scott Shumate
-- SPDX-License-Identifier: MIT

-- Each of a track's genres (DESIGN.md §3.6, *Genres*), in the order read, for the filter to
-- match one at a time. `tracks.genre` keeps them joined with `; `.
CREATE TABLE track_genres (
    track_id INTEGER NOT NULL REFERENCES tracks (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    name     TEXT NOT NULL,
    PRIMARY KEY (track_id, position)
) STRICT, WITHOUT ROWID;

-- The stored genres split on `;` and trimmed, so a filter on one genre works at once.
WITH RECURSIVE split (track_id, step, part, rest) AS (
    SELECT id, 0, NULL, genre || ';' FROM tracks WHERE genre IS NOT NULL
    UNION ALL
    SELECT track_id, step + 1, trim(substr(rest, 1, instr(rest, ';') - 1)),
           substr(rest, instr(rest, ';') + 1)
    FROM split WHERE rest <> ''
)
INSERT INTO track_genres (track_id, position, name)
SELECT track_id, row_number() OVER (PARTITION BY track_id ORDER BY step) - 1, part
FROM split WHERE part <> '';

-- `tracks.genre` in the form the reader stores: the genres joined with `; `.
UPDATE tracks SET genre = (
    SELECT group_concat(name, '; ' ORDER BY position) FROM track_genres g
    WHERE g.track_id = tracks.id
) WHERE genre IS NOT NULL;

-- The rest needs the file (a `/` in an ID3v2 tag; repeats that differ in accents): no file has
-- this mtime, so the next scan reads every track with a genre again, once.
UPDATE tracks SET mtime = -1 WHERE genre IS NOT NULL;
