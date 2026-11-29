-- Copyright (c) 2026 Scott Shumate
-- SPDX-License-Identifier: MIT

-- The library schema, version 1 (DESIGN.md §4.7). Times are nanoseconds since the Unix epoch.

-- Where music comes from: folders in v1.
CREATE TABLE sources (
    id           INTEGER PRIMARY KEY,
    kind         TEXT    NOT NULL,
    name         TEXT    NOT NULL,
    -- A path or URI.
    location     TEXT    NOT NULL UNIQUE,
    -- The order in the Sources list, and the last tie-breaker between duplicate copies.
    priority     INTEGER NOT NULL,
    -- Kind-specific settings as JSON.
    settings     TEXT    NOT NULL DEFAULT '{}',
    added_at     INTEGER NOT NULL,
    last_scan_at INTEGER,
    status       TEXT    NOT NULL DEFAULT 'ok'
                 CHECK (status IN ('ok', 'scanning', 'missing', 'error'))
) STRICT;

-- Album artists and track artists alike: one row per artist across every source.
CREATE TABLE artists (
    id         INTEGER PRIMARY KEY,
    -- The normalized name, so `Pink Floyd` and `pink floyd` are one artist.
    key        TEXT NOT NULL UNIQUE,
    name       TEXT NOT NULL,
    -- From the sort tags; NULL without one, when sorting skips ignored articles instead.
    sort_name  TEXT,
    -- Found on demand.
    image_path TEXT
) STRICT;

CREATE TABLE albums (
    id                  INTEGER PRIMARY KEY,
    -- The album identity (§4.7), so copies from several sources are one album. The edition is
    -- part of it; an album with none has the key it would have without editions.
    key                 TEXT    NOT NULL UNIQUE,
    -- The album artist.
    artist_id           INTEGER NOT NULL REFERENCES artists (id),
    title               TEXT    NOT NULL,
    -- The title normalized as album identity normalizes it, for telling whether another album of
    -- the artist has the same one.
    title_key           TEXT    NOT NULL,
    sort_title          TEXT,
    -- Editions (DESIGN.md §3.6, *Editions*), such as `Deluxe Edition`.
    edition             TEXT,
    year                INTEGER,
    -- Found on demand: NULL until the art resolver has looked.
    art_path            TEXT,
    art_source          TEXT    CHECK (art_source IN ('file', 'embedded', 'none')),
    mb_release_group_id TEXT
) STRICT;

-- One row per file, duplicates included.
CREATE TABLE tracks (
    id                  INTEGER PRIMARY KEY,
    source_id           INTEGER NOT NULL REFERENCES sources (id) ON DELETE CASCADE,
    album_id            INTEGER NOT NULL REFERENCES albums (id),
    -- A path or URI.
    locator             TEXT    NOT NULL UNIQUE,
    directory           TEXT    NOT NULL,
    mtime               INTEGER NOT NULL,
    size                INTEGER NOT NULL,
    -- Duplicate detection (§3.10): the normalized artist, album and title, and the MusicBrainz
    -- recording.
    identity_key        TEXT,
    recording_id        TEXT,
    -- The sortable quality score; within a group of copies, exactly one is preferred.
    quality             INTEGER NOT NULL,
    preferred           INTEGER NOT NULL DEFAULT 1 CHECK (preferred IN (0, 1)),
    -- In a group of two or more copies, the preferred copy's id; NULL for a track with no copies.
    copy_group          INTEGER,
    -- What a bare word in the filter matches (DESIGN.md §3.6): the title, artists, album artist and
    -- album, each folded (case and accents) and separated by U+001F so a match can't span two.
    search              TEXT    NOT NULL DEFAULT '',
    -- The tags as written.
    title               TEXT,
    artist              TEXT,
    album_artist        TEXT,
    album               TEXT,
    edition             TEXT,
    -- The genres joined with `; `; `track_genres` has them one by one.
    genre               TEXT,
    year                INTEGER,
    track_no            INTEGER,
    track_total         INTEGER,
    disc_no             INTEGER,
    disc_total          INTEGER,
    compilation         INTEGER NOT NULL DEFAULT 0 CHECK (compilation IN (0, 1)),
    sort_artist         TEXT,
    sort_album_artist   TEXT,
    sort_album          TEXT,
    sort_title          TEXT,
    mb_release_id       TEXT,
    mb_release_group_id TEXT,
    -- ReplayGain (DESIGN.md §3.15): the gains in dB, and the peaks, linear, so a gain can be
    -- capped short of clipping.
    rg_track_gain       REAL,
    rg_album_gain       REAL,
    rg_track_peak       REAL,
    rg_album_peak       REAL,
    -- The encoding.
    duration_ms         INTEGER,
    codec               TEXT    NOT NULL,
    bitrate_mode        TEXT    NOT NULL,
    bitrate_kbps        INTEGER,
    sample_rate         INTEGER,
    bit_depth           INTEGER,
    channels            TEXT
) STRICT;

-- Each artist credited on a track, in tag order. Backs the track-artist view and `artist=`.
CREATE TABLE track_artists (
    track_id  INTEGER NOT NULL REFERENCES tracks (id) ON DELETE CASCADE,
    artist_id INTEGER NOT NULL REFERENCES artists (id),
    position  INTEGER NOT NULL,
    PRIMARY KEY (track_id, position)
) STRICT, WITHOUT ROWID;

-- Each of a track's genres (DESIGN.md §3.6, *Genres*), in the order read, for the filter to
-- match one at a time.
CREATE TABLE track_genres (
    track_id INTEGER NOT NULL REFERENCES tracks (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    name     TEXT NOT NULL,
    PRIMARY KEY (track_id, position)
) STRICT, WITHOUT ROWID;

-- Every playlist the Playlists view lists (DESIGN.md §3.8), wherever its file is. `kind` says
-- what it's made of:
--   'm3u':    an M3U file at `path`;
--   'filter': a `.flt` file of Library filters at `path`.
-- Either way `name` is NULL: the playlist's name is its file's, without the extension. A kind
-- with no file would keep its own `name`.
CREATE TABLE playlists (
    id       INTEGER PRIMARY KEY,
    kind     TEXT    NOT NULL,
    path     TEXT    UNIQUE,
    name     TEXT,
    added_at INTEGER NOT NULL
) STRICT;

CREATE TABLE filter_history (
    id      INTEGER PRIMARY KEY,
    query   TEXT    NOT NULL UNIQUE,
    used_at INTEGER NOT NULL
) STRICT;

CREATE INDEX tracks_album ON tracks (album_id, preferred);
CREATE INDEX tracks_source ON tracks (source_id, directory);
CREATE INDEX tracks_identity ON tracks (identity_key);
CREATE INDEX tracks_recording ON tracks (recording_id);
CREATE INDEX tracks_preferred ON tracks (preferred);
CREATE INDEX tracks_copy_group ON tracks (copy_group);
CREATE INDEX tracks_genre ON tracks (genre COLLATE NOCASE);
CREATE INDEX tracks_year ON tracks (year);
CREATE INDEX track_artists_artist ON track_artists (artist_id);
CREATE INDEX albums_artist_title ON albums (artist_id, title_key);
CREATE INDEX albums_release_group ON albums (mb_release_group_id);
