-- Copyright (c) 2026 Scott Shumate
-- SPDX-License-Identifier: MIT

-- Editions (DESIGN.md §3.6, *Editions*): each track's as read, and each album's, which is part of
-- its identity. An album with no edition keeps its key, so the albums here keep theirs.
ALTER TABLE tracks ADD COLUMN edition TEXT;
ALTER TABLE albums ADD COLUMN edition TEXT;

-- The normalized title, for telling whether another album of the artist has the same one. The
-- migration's hook fills it in, since only sap normalizes text as album identity does.
ALTER TABLE albums ADD COLUMN title_key TEXT NOT NULL DEFAULT '';
CREATE INDEX albums_artist_title ON albums (artist_id, title_key);

-- Any file may have an edition: no file has this mtime, so the next scan reads every track
-- again, once.
UPDATE tracks SET mtime = -1;
