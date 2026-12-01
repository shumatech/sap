<!-- Copyright (c) 2026 Scott Shumate -->
<!-- SPDX-License-Identifier: MIT -->

# sap — Simple Audio Player: Requirements

| | |
|---|---|
| **Status** | Accepted. The design's changes (C1–C9) and additions (A1–A30) are folded in. |
| **Date** | 2026-11-23 |
| **Design** | [`DESIGN.md`](DESIGN.md) |
| **Plan** | [`IMPLEMENTATION.md`](IMPLEMENTATION.md) |

---

## Contents

1. [Introduction](#1-introduction)
2. [Platform](#2-platform)
3. [Display](#3-display)
4. [Player](#4-player)
5. [Sources](#5-sources)
6. [Library](#6-library)
7. [Queue](#7-queue)
8. [Playlists](#8-playlists)
9. [Settings](#9-settings)
10. [File picker](#10-file-picker)
11. [Command line and startup](#11-command-line-and-startup)
- [Appendix A: Changes to the original requirements](#appendix-a-changes-to-the-original-requirements)
- [Appendix B: Additions](#appendix-b-additions)

---

## 1. Introduction

Simple Audio Player, or **sap**, is an audio player and music manager with a textual user
interface (TUI).

### 1.1 Terms

| Term | Meaning |
|---|---|
| **Source** | Where music comes from: a local folder for now, possibly a DLNA server or an internet service later. |
| **Library** | The one browsable collection built from all the sources, with duplicates resolved to the best copy. |
| **Queue** | The tracks lined up to play. |
| **Playlist** | A saved list of tracks (M3U) or of Library filters (a filter playlist). |
| **Player** | The now-playing display and its transport controls. |
| **Manager** | The upper part of the full screen, showing one mode: Library, Queue, Playlists, Sources or Settings. |

### 1.2 Conventions

- An ID in parentheses, such as (C5) or (A26), marks a requirement the design changed or added.
  The appendices list each one with its rationale. DESIGN.md, IMPLEMENTATION.md and the code cite
  these IDs.
- Requirements marked *optional* are designed for but could be deferred.

### 1.3 Data safety

- sap never deletes files: not audio files and not playlists (C2). Files are managed outside sap.
- Scanning a source never modifies files.
- sap writes to an audio file only to save tag edits the user makes (A26).
- Overwriting a file, such as replacing a saved playlist, asks for confirmation first.

---

## 2. Platform

### 2.1 Technology

- sap is written in Rust.
- It uses open-source Rust crates wherever possible, preferring popular, well-supported ones.
- It is cross-platform capable but focused on Linux first.

### 2.2 Audio

- **Formats:** MP3, AAC, ALAC, FLAC, Opus, Ogg Vorbis, WAV and AIFF, including the `.m4a` and
  `.m4b` containers (A12).
- **Output:** the usual output systems: PipeWire, ALSA, PulseAudio and JACK.
- **Gapless playback** between tracks (A6).

### 2.3 Tags

- sap reads the common tag formats for metadata.
- **Multiple genres** (A28): a track can have several genres, whether the tag holds them as
  separate values or as one value split on the separators the formats commonly use.
- **Editions** (A30): a release's edition label (*2015 Remaster*, *Deluxe Edition*) is read from
  the `EDITION` tag autotag writes in each format.

### 2.4 Files on disk

Each kind of file goes in the platform's standard location (C1). A config key can override each
location. On Linux:

| What | Where |
|---|---|
| Configuration | `~/.config/sap/` |
| Library database (SQLite) | `~/.local/share/sap/` |
| Session state | `~/.local/state/sap/` |
| Thumbnails | `~/.cache/sap/` |

---

## 3. Display

### 3.1 Full-screen and inline modes

- The TUI has two modes, full screen and inline.
- The user can switch between them at any time without interrupting playback.
- **Inline mode** shows just the player, below the shell prompt.
- **Full-screen mode** puts the manager on top and the player below it.
- Leaving full screen returns the terminal to what it showed before.

### 3.2 Full-screen layout

From top to bottom:

1. **Tab bar** (A1): the modes with their hotkeys, and a right-aligned status area for scan
   progress and messages.
2. **Manager:** the current mode.
3. **Player.**
4. **Help bar:** the keys that apply to the current mode, updated as the mode changes.

Hotkeys switch modes: `1` Library, `2` Queue, `3` Playlists, `4` Sources and `5` Settings. The
file picker opens only from the Playlists and Sources modes.

### 3.3 Help

- The help bar shows the keys for the current mode (§3.2).
- A **searchable help overlay** (`?`) lists every key binding and doubles as a command palette:
  choosing a command runs it (A8).

### 3.4 Artwork

- Real images are drawn with the kitty, sixel and iTerm2 (macOS) graphics protocols.
- Other terminals get a text rendering of the image.

### 3.5 Layout on any terminal

- Layouts adapt to the terminal's size without breaking.
- **Narrow terminals** (A20): under 60 columns, the Library shows one pane at a time with a
  breadcrumb, so sap stays usable in a tmux split.

### 3.6 Themes

- Themes are set in a config file.

### 3.7 Keys and mouse

- Keys mean the same thing in every mode.
- Terminal etiquette: `Ctrl-Z` suspends and `Ctrl-L` redraws (A11).
- **Keymap overrides** and a **vim preset** (`h` `j` `k` `l`, `gg`, `G`) (A16, *optional*).
- **Mouse** (A14, *optional*): click to focus and select, the wheel scrolls, and a click on the
  progress bar seeks. On by default in full screen, off inline, where it would capture the
  shell's scrollback.

---

## 4. Player

### 4.1 Layout

- Album artwork on the left, sized to fit the player's height.
- To the right of the artwork, the metadata and the play position.
- **Metadata:** title, artist, album, track number, year, genre, and encoding (such as AAC/256 or
  MP3-CBR/256).
  - The title, artist and album are the most prominent.
  - All metadata is pleasantly formatted.
  - Two layouts: one item per line, or several per line.
- **Play position:** below the metadata, a horizontal bar with the elapsed time on its left and
  the total time on its right.
- **Height:** 4 or 8 lines, including the progress bar.
- **Progress styles** (A22): one set of styles is shared by every progress bar in the app. The
  player's bar adds a knob at the position (`━━━●····`), so the position is easy to spot even
  without color.

### 4.2 Playback

- **Transport:** play/pause, next and previous track, skip forward and backward.
  - *Previous* restarts the track when more than 3 seconds have played (A5).
- **Repeat:** off, all or one (A5).
- **Volume and mute** (A4), with software gain, so they work on every output.
- **ReplayGain** (A13, *optional*): off, track or album, from the gain and peak tags. sap measures
  nothing itself.

### 4.3 MPRIS

- The player can be controlled over MPRIS: play/pause, next, previous and volume (A4).

---

## 5. Sources

### 5.1 What a source is

- Sources supply the tracks that make up the Library (C9).
- Local directories are the only kind for now. Others, such as DLNA or internet sources, may come
  later.
- The Library's metadata is kept in a SQLite database (§2.4).

### 5.2 The sources list

- The Sources mode lists the sources feeding the Library.
- Each entry has two lines:
  - **Top:** the directory, shortened with an ellipsis in the middle when too long
    (`/mnt/nas/music/…/Deutsche Grammophon`) (C4).
  - **Bottom:** details such as the artist, album and track counts.
- An **`+ Add source…`** entry is always the last row (C3).
- On first run, a second row offers the system's music folder, such as `~/Music` (C3).

### 5.3 Managing sources

- **Add a directory:** opens the file picker to choose it. Every supported audio file found in it,
  recursively, joins the Library.
- **Remove a directory:** asks for confirmation and never touches the files (C2).
- **Rescan** one directory, or all of them.
- **Enter** on a source opens the Library filtered to that source (A10).

### 5.4 Duplicates

- The same track (same artist, album and title) may exist more than once, in different sources or
  within one: a lower-quality encoding, or a second folder of the album in another format.
- Only those are duplicates. A remaster, a compilation or best-of, or a bonus or live version
  that shares a song is listed on its own.
- The Library shows only the best copy, ranked by the quality of its file format (A21).
- The other copies are kept as hidden alternates: if the best copy disappears, the next one steps
  in.

---

## 6. Library

### 6.1 Panes and navigation

- Three vertical panes, left to right: artists, albums and tracks.
- The panes are filled from the Library database.
- The up and down arrows move between entries, wrapping around.
- Highlighting an entry updates the panes to its right.
- The left and right arrows move between panes.
- Tab moves between the filter bar and the panes.
- An empty Library shows a line that goes to the Sources mode to add a source.

### 6.2 Filtering

- A **filter bar** at the top narrows the panes with simple expressions, such as `genre=rock` or
  `year=1972`.
- **Quick-find:** `/` followed by characters immediately narrows a pane to the entries containing
  them, fzf style.
- A filter can be saved as a filter playlist (§8.3).

### 6.3 Artists pane

- The pane lists **album artists**, so compilations and guest spots don't scatter an album across
  many artists (A23).
  - `t` switches to a **track-artist** view: everyone credited on at least one track, so a guest
    or a compilation contributor gets an entry too.
  - An album whose files have no album artist gets one from its other tracks or their common
    artist, or else goes under *Various Artists*.
- An **All artists** entry comes first (A7).
- A key switches between two styles:
  - **One line:** the artist's name.
  - **Three lines:** the artist's image beside the name, the album count and the track count. The
    two counts are dimmer, so the name stands out.
- The artist image is a file named `artist.jpg` in the track's directory or a parent directory.

### 6.4 Albums pane

- An **All albums** entry comes first (A7).
- A key switches between two styles:
  - **One line:** the album's name.
  - **Three lines:** the album art beside the name, the year and the track count. The year and the
    count are dimmer, so the name stands out.
- Album art comes from an image file in the album's directory (`cover.jpg`, `folder.jpg` and so
  on), or else from the first track with embedded art, or else a generic album image.

### 6.5 Tracks pane

- A key switches between two styles:
  - **One line:** the title, after the track number when known.
  - **Two lines:** the title, then a dimmer line with the track's length and file format.

### 6.6 Genres

- The filter matches each of a track's genres on its own (A28).
- The player shows up to three of them, and the lists up to two.

### 6.6a Editions

- Each edition of an album is an album of its own, so an original and its remaster are two
  albums (A30).
- An album's edition follows its title in parentheses wherever the album is shown. A setting
  shows it always, or only to tell apart albums of one artist that share a title.
- The filter matches the edition, and the tag dialogs edit it.

### 6.7 Queueing

- An entry in any pane can be added to the queue (A2):
  - at the end (`a`),
  - at the beginning (`A`),
  - or right after the playing track, "play next" (`i`).
- **Reveal** (`c`) moves the cursor to the playing track (A9).

### 6.8 Tracks and their files

- **Tag editing** (A26): `e` edits one track's tags, an album's shared tags, or an artist's name
  across the Library. The changes are written to the files and the Library is updated. This is for
  fixing small mistakes, limited to the fields the Library shows. sap isn't a tagger.
- **Track and album commands** (A27, *optional*): `Ctrl-T` in the tag dialogs runs a command set
  in Settings on a track, on each directory of an album, or on all of an artist's albums. The
  terminal is handed over while it runs; then the files and their artwork are read again.
- **File info** (A29, *optional*): `I` in the Tracks pane reads the track's file and shows its
  format and every tag it carries, laid out after `mediainfo`'s General section, with its embedded
  cover at the size of the expanded player.

---

## 7. Queue

- A single pane listing the queued tracks, each with its metadata.
- **Sort** by artist, album, title, track number, year, genre, or random (C5).
  - Sorts are stable, with tiebreaks that keep albums in order: artist, year, album, disc, track.
  - Shift with a sort key sorts in descending order.
  - A sort applies to the selected block if there is one, otherwise to the whole queue.
- **Move** a track or a block of tracks up, down, to the beginning or to the end.
- **Save** the queue to a new or an existing playlist.
- **Undo** (`u`), multi-level, so clearing, removing and replacing need no confirmation (A3).
- **Reveal** (`c`) moves the cursor to the playing track (A9).
- **Missing files** (A19): an entry whose file is gone is marked `!` and skipped.
- **File info** (`I`) for the entry under the cursor, as in the Library (§6.8, A29).

---

## 8. Playlists

### 8.1 The playlists list

- The known playlists on the left, with a read-only preview of the highlighted playlist on the
  right (C7). `v` hides the preview.
- A playlist can be added to the end or the beginning of the queue, or replace it.
- **Open playlist** chooses a playlist file with the file picker.
- An opened (external) playlist can be removed from the list, with confirmation. The file is never
  deleted (C2).
- Entries whose file is gone are marked missing (A19).

### 8.2 M3U playlists

- sap reads `.m3u` and `.m3u8` (C8).
- It writes extended M3U as `.m3u8` (UTF-8), with paths relative to the playlist file when
  possible and absolute otherwise.

### 8.3 Filter playlists

*Optional* (A24).

- A `.flt` text file of Library filters, one per line, saved from the Library with `w`.
- Loading one queues what each line matches, in turn, each track once.
- Plain text, so it can be written by hand too.

---

## 9. Settings

*A25.*

- The Settings mode edits the most-changed config settings, especially those that change the UI's
  appearance or behavior. The rest stay in the config file.
- Changes apply as they're made, so a setting can be previewed before it's kept.
- Changes are written to the config file only when leaving the Settings mode, not after each one,
  and the file's comments are kept.

---

## 10. File picker

- A simple single-pane browser for choosing files or directories.
- The mode that opens it sets a filter, such as directories only (Sources) or playlist files
  (Playlists).
- The left and right arrows move between directories.
- `Enter` makes the choice and returns to the mode that opened it.
- `Esc` cancels.

---

## 11. Command line and startup

### 11.1 Launching with items

- `sap ITEM…` adds every audio file in the given paths to the queue, starts in inline mode, and
  starts playing.
- Playlists can be given too, mixed with audio files and folders: by the playlist file's path, or
  by the playlist's name in the Playlists mode.
- An option sorts the queue once it's loaded, by any of the queue's sort keys or a shuffle.
- `--inline` and `--fullscreen` choose the starting mode (A17, *optional*).
- `-` reads paths from standard input, as in `fd -e flac | sap -` (A17, *optional*).

### 11.2 What is remembered

What sap keeps between runs is split in two (C6):

- **Preferences**, such as the layout, pane styles, volume, repeat mode and theme, are saved on
  every exit.
- **The session**, meaning the queue, play position, mode, filter and selections, is saved only
  when sap was launched without items. The next launch without items shows exactly the same
  display.

---

## Appendix A: Changes to the original requirements

Changes the design proposed to the requirements as first written. All were accepted, and the
sections above state them as changed.

| ID | As first written | Changed to | Why |
|---|---|---|---|
| C1 | The SQLite database is stored in the config area. | Config, database, session state and thumbnails each go in the platform's standard location (§2.4). | Config is hand-edited and often kept in a dotfiles repo; a 50 MB database with WAL files doesn't belong there. |
| C2 | Library delete deletes the files; deleting a playlist deletes its file too. | sap deletes no files (§1.3). Removing a source or an opened playlist never touches files. Replacing a saved playlist asks first. | Deleting an artist could remove thousands of files, and a music player is the wrong place to make that easy. |
| C3 | With no sources, one entry prompts to add a directory. | `+ Add source…` is always the last row, and first run also offers the system's music folder (§5.2). | Easier to discover, and the empty list isn't a special case. |
| C4 | Directory names are shortened with an ellipsis. | Paths are shortened in the middle; plain text at the end (§5.2). | The useful parts of a path are its root and its leaf. |
| C5 | Queue sorts: artist, album, track, year, genre, random. | "Track" means title, and track number is a sort of its own. Sorts are stable, with tiebreaks; descending with Shift; applied to the selection if any (§7). | "Track" was ambiguous, and tiebreaks keep albums in order after an artist sort. |
| C6 | Launched without paths, all settings are saved on exit. | Preferences are always saved; the session only after a launch without items (§11.2). | A layout change made during a quick `sap file.flac` should stick, but its throwaway queue shouldn't replace the real one. |
| C7 | Playlists mode is a single pane. | The list has a read-only preview pane beside it (§8.1). | Otherwise a playlist has to be loaded into the queue just to see what's in it. |
| C8 | Playlists use M3U. | Read `.m3u` and `.m3u8`; write extended M3U as `.m3u8`, with relative paths when possible (§8.2). | Non-ASCII file names are common, and relative paths survive moving or remounting a music folder. |
| C9 | Modes named "Browser" (1) and "Library" (4). | "Library" (1) is the collection and "Sources" (4) is where music comes from (§5.1). | Folders become one kind of source, so other kinds can be added later without renaming anything. |

---

## Appendix B: Additions

Requirements the design added. A1–A23 were part of the v1 design; the dated ones came later.

| ID | Addition | Priority | Where | Why |
|---|---|---|---|---|
| A1 | Tab bar with the modes and a status area | Core | §3.2 | Makes the mode hotkeys discoverable and gives messages a home. |
| A2 | Play next (`i`), beside append and prepend | Core | §6.7 | The most common queue action in modern players. |
| A3 | Multi-level queue undo (`u`) | Core | §7 | Destructive queue edits can run without confirmation prompts. |
| A4 | Volume and mute, including MPRIS volume | Core | §4.2 | Expected in any player. |
| A5 | Repeat modes, and *Previous* restarting after 3 s | Core | §4.2 | Standard transport behavior. |
| A6 | Gapless playback | Core | §2.2 | Live albums and classical music need it. |
| A7 | *All artists* and *All albums* entries | Core | §6.3, §6.4 | Browse every album without picking an artist, or find an artist's track without knowing its album. |
| A8 | Searchable help overlay that runs commands | Core | §3.3 | One place to discover every binding. |
| A9 | Reveal the playing track (`c`) | Core | §6.7, §7 | Cheap and often wanted. |
| A10 | `Enter` on a source opens the Library filtered to it | Core | §5.3 | Connects the two modes. |
| A11 | `Ctrl-Z` suspends, `Ctrl-L` redraws | Core | §3.7 | Expected terminal etiquette. |
| A12 | ALAC and AIFF, and the `.m4a` and `.m4b` containers | Core | §2.2 | The decoder already supports them. |
| A13 | ReplayGain | Optional | §4.2 | Uses tags that are already read; a small engine change. |
| A14 | Mouse support | Optional | §3.7 | Expected by many terminal users; off inline to leave the scrollback alone. |
| A15 | Inline history lines | Dropped 2026-11-16 | — | — |
| A16 | Keymap overrides and a vim preset | Optional | §3.7 | Many TUI users expect it, and the keymap is data-driven anyway. |
| A17 | `--inline`, `--fullscreen`, and `-` for paths on stdin | Optional | §11.1 | Scripting. |
| A18 | Watching sources for changes | Dropped 2026-11-16 | — | A rescan reads only what changed and takes moments, and watching couldn't see changes on network mounts anyway. |
| A19 | Missing files marked `!` and skipped | Core | §7, §8.1 | Playlists outlive files. |
| A20 | Narrow-terminal layout | Core | §3.5 | Keeps sap usable in tmux splits. |
| A21 | Duplicates resolved to the best copy, with hidden alternates | Core | §5.4 | One clean Library even with overlapping sources, such as a FLAC archive and an MP3 copy for a phone. |
| A22 | Shared progress styles, with a knob on the player's bar | Core | §4.1 | The position is easy to spot without color, and every bar looks alike. |
| A23 | Artists pane lists album artists, with a track-artist view | Core | §6.3 | Compilations don't scatter, but every track an artist appears on can still be found. |
| A24 | Filter playlists (added 2026-11-12) | Optional | §8.3 | A playlist that keeps up with the Library: a new seventies rock album joins *Seventies Rock* with no edits. |
| A25 | Settings mode | Core | §9 | Most people never open a config file, and trying a look in place beats editing and restarting. |
| A26 | Basic tag editing (added 2026-11-18) | Core | §6.8 | Bad data is found while browsing, and fixing a typo shouldn't need another program and a rescan. |
| A27 | Track and album commands (added 2026-11-19) | Optional | §6.8 | Heavy tagging belongs to dedicated tools, but running one shouldn't mean leaving sap and rescanning. |
| A28 | Multiple genres (added 2026-11-22) | Core | §2.3, §6.6 | Taggers and stores give tracks several genres, and `genre==rock` should find them. |
| A29 | File info (added 2026-11-23) | Optional | §6.8, §7 | The Library keeps only the tags it uses, so seeing why a track shows as it does otherwise means another program. |
| A30 | Editions (added 2026-11-27) | Core | §2.3, §6.6a | autotag files each edition of an album apart and tags its label, and an original and its remaster shouldn't merge into one album. |
