-- Copyright (c) 2026 Scott Shumate
-- SPDX-License-Identifier: MIT

-- Filter playlists (DESIGN.md §3.8) are files too, so `kind` now says which kind of file:
--   'm3u':    an M3U file at `path` (v1's 'file');
--   'filter': a `.flt` file of Library filters at `path`.
-- Either way `name` is NULL: the playlist's name is its file's, without the extension.
UPDATE playlists SET kind = 'm3u' WHERE kind = 'file';
