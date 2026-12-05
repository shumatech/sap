-- Copyright (c) 2026 Scott Shumate
-- SPDX-License-Identifier: MIT

-- The index on `tracks.preferred` matches nearly every track, so it helps no query, and with no
-- statistics SQLite chose it for the queries of one artist's albums and tracks, reading almost
-- every track instead of starting from the artist's albums (IMPLEMENTATION.md step 46c, F1).
-- Squashed into the release's migration before release (DESIGN.md §4.7).
DROP INDEX IF EXISTS tracks_preferred;
