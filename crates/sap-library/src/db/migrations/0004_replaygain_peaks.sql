-- Copyright (c) 2026 Scott Shumate
-- SPDX-License-Identifier: MIT

-- ReplayGain peaks (DESIGN.md §3.15), read from the tags with the gains: the loudest sample,
-- linear, so a gain can be capped short of clipping.
ALTER TABLE tracks ADD COLUMN rg_track_peak REAL;
ALTER TABLE tracks ADD COLUMN rg_album_peak REAL;

-- No file has this mtime (a nanosecond before 1970), so the next scan reads every file's tags
-- again, once, and the tracks already in the library get their peaks.
UPDATE tracks SET mtime = -1;
