<!-- Copyright (c) 2026 Scott Shumate -->
<!-- SPDX-License-Identifier: MIT -->

# sap — Simple Audio Player: Design Specification

| | |
|---|---|
| **Status** | Revision 5 — rev 4 accepted, updated with the artwork spike's findings (step 3); basic tag editing added 2026-11-18 (A26); track and album commands added 2026-11-19 (A27); performance testing reworked 2026-11-29 (§7.7) |
| **Date** | 2026-11-06 (rev 1: 2026-11-04; revs 2–3 the same day; rev 4: 2026-11-05) |
| **Scope** | User experience, high-level software design, third-party crates, build & test approach |
| **Out of scope** | Implementation plan, milestones, code-level detail (to follow once this design is settled) |
| **Source** | `REQUIREMENTS.md` |

---

## Contents

1. [Overview](#1-overview)
2. [Requirements](#2-requirements)
3. [User experience](#3-user-experience)
4. [Software architecture](#4-software-architecture)
5. [Third-party crates](#5-third-party-crates)
6. [Build methodology](#6-build-methodology)
7. [Testing methodology](#7-testing-methodology)
8. [Risks and resolved questions](#8-risks-and-resolved-questions)

---

## 1. Overview

sap is a keyboard-driven terminal music player and library manager. It has two faces:

- **Inline mode:** a small player (4 or 8 lines plus a help line) drawn under the shell prompt. It's
  for "play these files and get out of my way," e.g. `sap ~/Music/Rush`.
- **Full-screen mode:** an alternate-screen app with a *manager* on top (Library, Queue, Playlists,
  Sources, File picker) and the same player at the bottom.

Two words carry the model. **Sources** are where music comes from: in v1, local folders, later
possibly DLNA/UPnP servers or internet services. The **Library** is the single browsable
collection built from all sources, with duplicates resolved to the best-quality copy.

You can switch between the two at any time without interrupting playback.

### 1.1 Goals

- **Fast to use.** Every action is one or two keys. Keys mean the same thing everywhere.
- **Pleasant to look at.** Real album art on kitty, sixel and iTerm2 terminals. It degrades cleanly
  to colored half-blocks, then text, with no broken layouts.
- **Trustworthy.** Destructive actions ask for confirmation or can be undone. Scanning a source
  never modifies files, and sap never deletes any: audio files and playlists are deleted outside
  it. The only file it overwrites is a playlist being replaced, after asking.
- **Fast.** The UI never blocks on disk, decoding, or image work. Scanning a library of more than
  50k tracks runs in the background with visible progress.
- **Portable.** Linux comes first, but nothing in the core is Linux-specific. macOS and Windows
  only need platform adapters (audio host, media keys, directories).
- **Source-agnostic.** The Library, Queue and player never assume a track is a local file. Adding
  a new kind of source means adding one adapter (§4.10).

### 1.2 Non-goals (for v1)

- Network sources (DLNA/UPnP, internet radio, streaming services, podcasts). v1 ships only
  local-folder sources, but the source abstraction (§4.10) leaves room for them.
- Tag management. sap edits tags only to fix small mistakes (§3.6a, A26): sort tags, MusicBrainz
  IDs, ReplayGain, cover art and batch renaming are left to dedicated taggers, which sap can run
  on a track or an album (§3.6b, A27).
- Equalizer/DSP beyond volume and ReplayGain.
- Remote/network control beyond what MPRIS provides.

---

## 2. Requirements

The requirements live in [`REQUIREMENTS.md`](REQUIREMENTS.md), including the changes (C1–C9) and
additions (A1–A29) this design proposed, each with its rationale. The IDs cited throughout this
document, such as C5 or A26, are defined there. This section stays as a pointer so the section
numbers cited by IMPLEMENTATION.md and the code don't change.

---

## 3. User experience

### 3.1 Interaction principles

1. **Keyboard grammar.** *Symbols and Ctrl-chords are global* (transport, volume, display). *Plain
   letters belong to the current view.* So `Space`, `,` `.`, `[` `]`, `+` `-` control playback
   everywhere, and letters are free for each mode's verbs. The only global letters are `q` (quit)
   and `?` (help), which are universal TUI conventions. While a text field has focus, every
   printable key goes to the field.
2. **Consistent verbs.** These letters mean the same thing in every mode where they apply:

   | Key | Verb |
   |---|---|
   | `⏎` | Activate: play / open / select |
   | `a` / `A` / `i` | Add to queue: end / beginning / after current |
   | `d` / `Del` | Remove from a list: the queue, sources, opened playlists. Never deletes files. |
   | `v` | Cycle the display style of the focused list |
   | `/` | Quick-find (fuzzy) within the focused list |
   | `c` | Reveal the currently playing track |
   | `Esc` | Back out: close overlay → clear quick-find → clear selection → leave picker |

3. **Lists wrap around** (↑ on the first row goes to the last). `PgUp`/`PgDn`/`Home`/`End` work in
   every list.
4. **Focus is always visible.** The focused pane has a heavy border (`┏━┓`), or with
   `ui.borders = "minimal"` a bold title in the accent color. The selected row is in
   reverse/accent color *and* has a `▌` gutter mark. A selected row in an unfocused pane shows `▸`.
   Color is never the only cue.
5. **Nothing destructive happens silently.** sap deletes no files. Removing a source and
   overwriting a playlist ask first, and queue edits are undoable instead of confirmed.
6. **The UI never waits.** Scans, artwork and decoding run on background workers. The UI shows
   placeholders and progress and fills things in as they arrive.

### 3.2 Screen anatomy (full screen)

```
 ┌─ Tab bar (1 line) ─ modes + status / toasts ──────────────────────────────┐
 │                                                                           │
 │  Manager area — Library | Queue | Playlists | Sources | Settings | Picker │
 │  (takes all remaining height)                                             │
 │                                                                           │
 ├─ Player (4 or 8 lines) ───────────────────────────────────────────────────┤
 └─ Help bar (1 line) — keys for the focused component ──────────────────────┘
```

**Pane borders** (`ui.borders`). With `"full"` (the default) every pane is a box, as in the
mockups, with its title in the top border and its position or status in the bottom one. Borders
take two rows and two columns a pane, so `"minimal"` keeps them only where they're needed to see
where something ends: dialogs, menus, the help overlay and anything else floating over the
screen. Elsewhere:

- Each pane starts with a header row: the title on the left, and on the right what full borders
  put in the bottom border (`196/318`, quick-find's count; its query follows the title). The focused pane's title
  is bold in `border.focused`; the others are dim. The `▌`/`▸` gutter marks still tell focus
  apart without color.
- Panes side by side are split by one vertical line (`│`, in the `border` style), with no lines
  around the outside.
- Nothing else changes: the tab bar, the filter bar, the player and the help bar have no borders
  in either mode.

The Library in minimal borders, Albums focused (compare the mockup in §3.6):

```
 sap  [1 Library]  2 Queue   3 Playlists   4 Sources               ↻ ~/Music ━━━━━━········ 42%
 Filter ▏genre=rock year>=1970                                       318 artists · 4,102 tracks
 Artists            196/318 │ Albums                8/15 │ Tracks                       5 tracks
 ░░░░░░ All artists         │ ░░░░░░ All albums          │▸ 1  Shine On You Crazy Diamond (Pa…
 ░░░░░░ 318 artists         │ ░░░░░░ 15 albums           │     13:38 · FLAC/16·44.1k
 ░░░░░░ 4,102 tracks        │ ░░░░░░ 165 tracks · 11h 52m│  2  Welcome to the Machine
▸▓▓▓▓▓▓ Pink Floyd          │▌▓▓▓▓▓▓ Wish You Were Here  │ ▶4  Wish You Were Here
```

The **help bar** lists the keys for whatever has focus: a pane, a text field, or a dialog. If it
doesn't fit, lower-priority items are dropped, but `? help` always stays on the right. A mode's bar
leaves out what needs no telling (`↑↓` in a list, `←→` between panes), since the help overlay lists
everything. It ranks the mode's own verbs, and what changes the whole list (remove, clear, the
filter bar), above conveniences such as reveal and the view style. The **tab
bar** status area shows scan progress (with a short bar in the current progress style) all the time and toasts ("Added 12 tracks to queue",
"Couldn't decode foo.mp3 — skipped") for about four seconds. A toast shows over a scan, and a new
one replaces the one showing. Without the tab bar (inline, or a terminal too short for the
manager), a toast takes the help bar's row; with no help bar either (`ui.inline_help = false`, or
a terminal too narrow for it), it takes the player's details line (compact's third line, or
expanded's last above the position bar). Errors also go to the log file.

### 3.3 Global keys

These work in every mode, including inline, unless a text field has focus.

| Key | Action |
|---|---|
| `Space` | Play / pause |
| `.` or `>` | Next track |
| `,` or `<` | Previous track (restarts current track if more than 3 s in) |
| `]` / `[` | Seek forward / back (default 10 s, configurable) |
| `}` / `{` | Seek forward / back, large step (default 60 s) |
| `+` or `=` / `-` | Volume up / down (5 %) |
| `*` | Mute / unmute |
| `Ctrl-R` | Cycle repeat: off → all → one |
| `Ctrl-X` | Stop |
| `1` `2` `3` `4` `5` | Library, Queue, Playlists, Sources, Settings (from inline mode, also switches to full screen) |
| `Ctrl-F` | Toggle full screen ↔ inline |
| `Ctrl-P` | Toggle player layout: compact (4 lines) ↔ expanded (8 lines); kept for the next run with `player.layout = "last"` (§3.17) |
| `?` | Help overlay (searchable, can run commands) |
| `!` | The errors reported this session (§3.12; from inline mode, also switches to full screen) |
| `Ctrl-L` | Redraw (also re-detects terminal graphics support) |
| `Ctrl-Z` | Suspend to shell (Unix) |
| `q`, `Ctrl-C` | Quit (saves state as described in C6) |

> **Terminal note.** sap turns on the kitty keyboard protocol where supported (kitty, WezTerm,
> foot, Ghostty, recent Alacritty), so chords like `Ctrl-P` vs `Ctrl-Shift-P` and `Alt-↑` are
> reliable. On terminals without it, every default binding is still unambiguous in legacy
> encoding. `Ctrl-M`, `Ctrl-I` and `Ctrl-H` are deliberately unused because they collide with
> Enter, Tab and Backspace. No default uses `Shift` with an arrow, `Home`, `End`, `PgUp` or `PgDn`:
> terminals keep those for scrollback and selection, so the queue's block selection is
> `Ctrl-↑`/`Ctrl-↓`.

### 3.4 The player

The player is the same component in both display modes. Title, artist and album are the most
prominent text: the title is bold in the accent color, and artist and album use the normal
foreground. Labels and secondary details are dimmed. Artwork is always square: its width in
columns is computed from the terminal's cell pixel size (queried at startup, assuming a 1:2 cell
if unknown), so 4 rows is about 8 columns and 8 rows is about 16 columns. The cell size is
read again from the window (its pixel size over its cells) on every resize, so changing the font
size while sap runs (kitty's and wezterm's `Ctrl+Shift+=`) is followed: images, which are drawn
in pixels, are encoded again at the new size (kitty's old ones deleted first), and text art is
laid out again. A terminal whose window reports no pixel size keeps the startup size.

**Compact layout: 4 lines, several fields per line**

```
 ▓▓▓▓▓▓▓▓  Comfortably Numb                                      ▶  3/12   ⇄ all   vol 70%
 ▓▓▓▓▓▓▓▓  Pink Floyd · The Wall
 ▓▓▓▓▓▓▓▓  Disc 2 · Track 6 · 1979 · Progressive Rock · FLAC/16·44.1k
 ▓▓▓▓▓▓▓▓  2:41 ━━━━━━━━━━━━━━━━━━━━━━━━━━━━●······································· 6:23
```

**Expanded layout: 8 lines, one field per line, status column on the right**

```
 ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   Comfortably Numb                                             ▶ Playing
 ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   Pink Floyd                                                     3 of 12
 ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   The Wall                                                  ⇄ Repeat all
 ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   Track   6 of 13 (Disc 2)                                       vol 70%
 ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   Year    1979
 ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   Genre   Progressive Rock
 ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   Format  FLAC · 16-bit · 44.1 kHz · Stereo · 1,011 kbps
 ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   2:41 ━━━━━━━━━━━━━━━━━━━━━━━━●·································· 6:23
```

Player details:

- **Status indicators.** `▶` playing, `‖` paused, `■` stopped. Queue position `3/12`. Repeat (shown
  only when on). Volume (shown as `mute` when muted). An ASCII icon set is available (`>` `||` `[]`).
- **Progress bar.** Elapsed time on the left, total on the right, with a knob marking the position.
  See *Progress bar* below.
- **Encoding format** uses a short form in compact layout and a long form in expanded layout:

  | Source | Compact | Expanded |
  |---|---|---|
  | MP3 constant bitrate | `MP3-CBR/320` | `MP3 · CBR · 320 kbps · 44.1 kHz · Joint Stereo` |
  | MP3 variable bitrate | `MP3-VBR/~245` | `MP3 · VBR · ~245 kbps · 44.1 kHz · Joint Stereo` |
  | AAC in MP4 | `AAC/256` | `AAC-LC · 256 kbps · 44.1 kHz · Stereo` |
  | Opus | `Opus/128` | `Opus · 128 kbps · 48 kHz · Stereo` |
  | Vorbis | `Vorbis/~192` | `Vorbis · ~192 kbps · 44.1 kHz · Stereo` |
  | FLAC / ALAC | `FLAC/16·44.1k` | `FLAC · 16-bit · 44.1 kHz · Stereo · 1,011 kbps` |
  | WAV / AIFF | `WAV/24·96k` | `WAV · PCM 24-bit · 96 kHz · Stereo` |

- **ReplayGain.** When a gain is applied (§3.15), the expanded Format line ends with it:
  `FLAC · 16-bit · 44.1 kHz · Stereo · 1,011 kbps · −6.5 dB`. The compact layout doesn't show it.
- **Missing metadata.** A missing field is omitted, and its separator goes with it, never shown as
  "Unknown". An untagged file shows its file name as the title and parent directory as the album.
  In the expanded layout the fields that remain move up, and the position bar stays on the last
  line. The disc shows whenever the album has more than one: one of its tracks in the library is
  on disc 2 or later, or the tags say there's more than one (most files record no disc total). A
  missing disc number counts as disc 1.
- **Several values** are joined with ` / ` (§3.6, *Multiple values*). The expanded Genre line
  shows up to three genres and the compact layout, which shares its line, up to two, with a dim
  `+N` for the rest: `Genre   Rock / Hard Rock / Blues Rock +2` (§3.6, *Genres*).
- **Tight widths.** The compact status gives up the volume, then repeat, then the queue position,
  before the title is cut below 20 columns.
- **Nothing playing.** The player shows `■ Nothing playing — press 1 to browse or 2 for the queue`
  next to a generic artwork image.

**Progress bars.** Every progress bar in sap uses one **progress style**, set with
`ui.progress_style` (`dots` is the default). A style defines three glyphs: *filled*, *empty* and
*knob*. Bars that only show how far something has got draw just filled and empty cells: scan
progress in the Sources list and the tab bar, and any future long-running operation. The player's
position bar adds the style's knob at the current position, so the position stands out and the bar
reads as something you can seek.

```
        Player (with knob)                                                Scan (no knob)

dots    2:41 ━━━━━━━━━━━━━━━━━━━━━●······························ 6:23    ━━━━━━━━············  38%
line    2:41 ━━━━━━━━━━━━━━━━━━━━━●────────────────────────────── 6:23    ━━━━━━━━────────────  38%
blocks  2:41 ██████████████████████░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░ 6:23    ████████░░░░░░░░░░░░  38%
ascii   2:41 =====================O------------------------------ 6:23    ========------------  38%
```

| Style | Filled | Knob | Empty | Notes |
|---|---|---|---|---|
| `dots` | `━` | `●` | `·` | Default. Filled and empty differ in shape as well as color. |
| `line` | `━` | `●` | `─` | A continuous track, like a GUI slider. |
| `blocks` | `█` | `█` | `░` | The knob has the same shape as the fill and is set apart by color alone, so it can't be seen in the plain-text mockup above. |
| `ascii` | `=` | `O` | `-` | For limited fonts and wide-glyph terminals. |

- **Colors:** filled uses `progress.filled` (the accent color) and empty `progress.empty` (dim).
  The knob uses `progress.knob`: bold, brightest foreground, so it stands out against the accent.
  The `mono` theme draws the filled cells dim and the knob at full intensity, which keeps the
  `blocks` knob visible without color.
- **Paused:** the knob keeps its shape and switches to the `progress.knob.paused` style. The
  default theme uses the warning color (amber). The `mono` theme uses reverse video, which shows as
  a gap in the `blocks` style. It's a second cue alongside the `‖` icon, and the bar doesn't change
  shape.
- **Resolution:** the knob moves one cell at a time (about 5 s per cell for a 6-minute track at 80
  columns). The elapsed counter gives the exact time.
- **Mouse:** clicking or dragging anywhere on the player's bar seeks (when mouse support is on).
  A click seeks to the middle of the cell's stretch of the track, so the knob lands on the cell
  clicked; the first cell is the start. A drag that starts on the bar seeks once for each cell it
  reaches, and stays at the bar's nearest end off it. A click anywhere else on the player plays
  or pauses, as `Space` does; a double click toggles it once.
- **Unknown duration** (possible future live sources): the bar is replaced by the elapsed time.
- **Wide-glyph terminals:** `━`, `●`, `█` and `░` are East Asian "ambiguous width" characters.
  Terminals set to render those two cells wide should use the `ascii` style.

**Artwork fallbacks**, chosen automatically and overridable with `ui.artwork`:

1. Graphics protocol: kitty → iTerm2 → sixel (real images).
2. `blocks`: text art drawn by sap itself. Each cell is the block or sextant symbol (`▀ ▚ ▊ 🬗`…)
   and the two colors that best match the image there. Close to real images at thumbnail size,
   on any true-color terminal.
3. `off`: no artwork column at all (shown below). Used when the terminal has neither images nor
   true color, under `NO_COLOR` and the `mono` theme (the one on screen: inline,
   `ui.inline_theme`'s), since `blocks` needs color, or by choice.

```
 Comfortably Numb                                              ‖  3/12   vol 70%
 Pink Floyd · The Wall
 Disc 2 · Track 6 · 1979 · Progressive Rock · FLAC/16·44.1k
 2:41 ━━━━━━━━━━━━━━━━━━━━━━━━━━━━●······································· 6:23
```

### 3.5 Inline mode

Inline mode draws the player and help bar right under the prompt, using 5 or 9 terminal lines (4 or
8 with `ui.inline_help = false`, which leaves the help bar out for a cleaner view). The shell's
scrollback above it is left alone.

```
~/Music/Rush/Moving Pictures $ sap .
 ▓▓▓▓▓▓▓▓  Tom Sawyer                                                ▶ 1/7   vol 80%
 ▓▓▓▓▓▓▓▓  Rush · Moving Pictures
 ▓▓▓▓▓▓▓▓  Track 1 · 1981 · Rock · FLAC/24·96k
 ▓▓▓▓▓▓▓▓  1:02 ━━━━━━━━━━━━━●················································ 4:36
 ␣ play/pause  , . prev/next  [ ] seek  - + volume  ^R repeat  q quit  ? help
```

Behavior:

- Launching with paths or playlists (`sap ITEM...`, §3.16) queues every supported audio file
  under the paths, in natural sort order, and each playlist's tracks, in the order given; sorts
  the queue if `--sort` asks; starts in inline mode; and starts playing (`--fullscreen` overrides
  this).
- `Ctrl-F` or `1`–`5` switches to full screen. `Ctrl-F` from full screen comes back to inline, and
  the inline player is redrawn at the current cursor position.
- Resizing the window keeps the player on its line, even when the terminal rewraps the lines
  above it.
- If the terminal doesn't report the cursor position (needed to place the inline player), sap
  starts in full screen instead.
- On quit, the inline area is cleared and the prompt comes back right where sap was started
  (`ui.inline_exit = "keep"` leaves the last frame on screen instead).
- The help bar has the transport keys, volume and repeat. As it narrows it gives up `^F full
  screen` first (`?` and `1`–`4` go full screen too), then repeat, then quit; at 92 columns it
  has everything:
  `␣ play/pause  , . prev/next  [ ] seek  - + volume  ^R repeat  ^F full screen  q quit  ? help`.
- If the terminal is resized narrower than the player, the expanded layout drops to compact, then
  artwork is hidden, then the help bar.

### 3.6 Library mode (`1`)

The Library is the merged collection from all sources, with each duplicate track shown once as its
best copy (§3.10). It has three panes, Artists → Albums → Tracks, with a filter bar on top.
Moving the highlight in a pane immediately updates the panes to its right: a new artist shows
its first album, and a new album its first track. The panes share the width 3 : 3 : 4. When the
library changes (a scan, a removed source), the panes are read again and each highlight stays on
its entry if it's still there.

The Artists and Albums panes each start with a pseudo-entry, **All artists** and **All albums**.
It's the pane's first row and scrolls with the rest, so `Home` reaches it.

- **All artists** fills the Albums pane with every album, ordered by album artist, then year.
- **All albums** fills the Tracks pane with every track of the highlighted artist (or of the whole
  library, under *All artists*), ordered by year → album → disc → track (a missing disc number
  is disc 1). Use it to find a song when
  you don't know which album it's on: highlight the artist, pick *All albums*, press `→` and `/`,
  and type. The tracks come from several albums, so each row shows its album where it would
  normally show the track number (see *Entry styles*).
- Both respect the filter bar, like every other entry.

**Artwork style** (3-line artist and album entries, 2-line tracks) with the Albums pane focused:

```
 sap  [1 Library]  2 Queue   3 Playlists   4 Sources               ↻ ~/Music ━━━━━━········ 42%
 Filter ▏genre=rock year>=1970                                       318 artists · 4,102 tracks
┌ Artists ─────────────────┐┏ Albums ━━━━━━━━━━━━━━━━━━━━┓┌ Tracks ────────────────────────────┐
│ ░░░░░░ All artists       │┃ ░░░░░░ All albums          ┃│▸ 1  Shine On You Crazy Diamond (Pa…│
│ ░░░░░░ 318 artists       │┃ ░░░░░░ 15 albums           ┃│     13:38 · FLAC/16·44.1k          │
│ ░░░░░░ 4,102 tracks      │┃ ░░░░░░ 165 tracks · 11h 52m┃│  2  Welcome to the Machine         │
│ ▓▓▓▓▓▓ Led Zeppelin      │┃ ▓▓▓▓▓▓ Meddle              ┃│     7:31 · FLAC/16·44.1k           │
│ ▓▓▓▓▓▓ 9 albums          │┃ ▓▓▓▓▓▓ 1971                ┃│  3  Have a Cigar                   │
│ ▓▓▓▓▓▓ 82 tracks         │┃ ▓▓▓▓▓▓ 6 tracks · 46:46    ┃│     5:08 · FLAC/16·44.1k           │
│▸▓▓▓▓▓▓ Pink Floyd        │┃ ▓▓▓▓▓▓ The Dark Side of th…┃│ ▶4  Wish You Were Here             │
│ ▓▓▓▓▓▓ 15 albums         │┃ ▓▓▓▓▓▓ 1973                ┃│     5:34 · FLAC/16·44.1k · +1 copy │
│ ▓▓▓▓▓▓ 165 tracks        │┃ ▓▓▓▓▓▓ 10 tracks · 42:59   ┃│  5  Shine On You Crazy Diamond (Pa…│
│ ▓▓▓▓▓▓ Rush              │┃▌▓▓▓▓▓▓ Wish You Were Here  ┃│     12:29 · FLAC/16·44.1k          │
│ ▓▓▓▓▓▓ 19 albums         │┃▌▓▓▓▓▓▓ 1975                ┃│                                    │
│ ▓▓▓▓▓▓ 201 tracks        │┃▌▓▓▓▓▓▓ 5 tracks · 44:28    ┃│                                    │
│ ▓▓▓▓▓▓ The Who           │┃ ▓▓▓▓▓▓ Animals             ┃│                                    │
│ ▓▓▓▓▓▓ 12 albums         │┃ ▓▓▓▓▓▓ 1977                ┃│                                    │
│ ▓▓▓▓▓▓ 143 tracks        │┃ ▓▓▓▓▓▓ 5 tracks · 41:41    ┃│                                    │
│                          │┃                            ┃│                                    │
└──────────────── 196/318 ─┘┗━━━━━━━━━━━━━━━━━━━━━ 8/15 ━┛└───────────────────────── 5 tracks ─┘
 ▓▓▓▓▓▓▓▓  Wish You Were Here                                          ▶  4/12   ⇄ all   vol 70%
 ▓▓▓▓▓▓▓▓  Pink Floyd · Wish You Were Here
 ▓▓▓▓▓▓▓▓  Track 4 of 5 · 1975 · Progressive Rock · FLAC/16·44.1k
 ▓▓▓▓▓▓▓▓  2:41 ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━●······································ 5:34
 ⏎ play  a append  A prepend  i play next  Tab filter  / find  w save  c reveal  v view  ? help
```

**Text style** (1-line entries) with quick-find active in the Artists pane:

```
 sap  [1 Library]  2 Queue   3 Playlists   4 Sources
 Filter ▏                                                                      all 4,102 tracks
┏ Artists ━━━━━━━━━━━━━━━━━┓┌ Albums ────────────────────────┐┌ Tracks ────────────────────────┐
┃ Fleetwood Mac            ┃│ All albums                     ││▸ 1  Pigs on the Wing (Part One)│
┃ Fleet Foxes              ┃│ The Piper at the Gates of Dawn…││  2  Dogs                       │
┃▌Pink Floyd               ┃│ Atom Heart Mother (1970)       ││  3  Pigs (Three Different Ones)│
┃ Florence + the Machine   ┃│ Meddle (1971)                  ││  4  Sheep                      │
┃ The Flaming Lips         ┃│ Obscured by Clouds (1972)      ││  5  Pigs on the Wing (Part Two)│
┃ Flying Lotus             ┃│ The Dark Side of the Moon (197…││                                │
┃                          ┃│ Wish You Were Here (1975)      ││                                │
┃                          ┃│▸Animals (1977)                 ││                                │
┃                          ┃│ The Wall (1979)                ││                                │
┃                          ┃│ The Final Cut (1983)           ││                                │
┃                          ┃│ A Momentary Lapse of Reason (1…││                                │
┃                          ┃│ The Division Bell (1994)       ││                                │
┗ /fl▏ ━━━━━━━━━━ 6 of 318 ━┛└───────────────────────── 7/11 ─┘└───────────────────── 5 tracks ─┘
 type to narrow  ↑↓ move  ⏎ keep filter  Esc clear  a append  ? help
```

**All albums** with quick-find in the Tracks pane: every Pink Floyd track, narrowed to `shine`
(text-style artists and albums, 2-line tracks):

```
 sap  [1 Library]  2 Queue   3 Playlists   4 Sources
 Filter ▏                                                                      all 4,102 tracks
┌ Artists ─────────┐┌ Albums ──────────────────┐┏ Tracks · all albums ━━━━━━━━━━━━━━━━━━━━━━━━━┓
│ All artists      ││▸All albums               │┃▌ Shine On You Crazy Diamond (Parts I–V)      ┃
│ Pearl Jam        ││ The Piper at the Gates o…│┃▌     Wish You Were Here (1975) · 13:38       ┃
│ Peter Gabriel    ││ A Saucerful of Secrets (…│┃  Shine On You Crazy Diamond (Parts VI–IX)    ┃
│ Phish            ││ More (1969)              │┃      Wish You Were Here (1975) · 12:29       ┃
│▸Pink Floyd       ││ Ummagumma (1969)         │┃  Shine On You Crazy Diamond                  ┃
│ The Police       ││ Atom Heart Mother (1970) │┃      Delicate Sound of Thunder (1988) · 11:41┃
│ Porcupine Tree   ││ Meddle (1971)            │┃  Shine On You Crazy Diamond                  ┃
│ Portishead       ││ Obscured by Clouds (1972)│┃      Pulse (1995) · 13:35 · FLAC/16·44.1k    ┃
│ Prince           ││ The Dark Side of the Moo…│┃                                              ┃
│ Queen            ││ Wish You Were Here (1975)│┃                                              ┃
│ Radiohead        ││ Animals (1977)           │┃                                              ┃
│                  ││                          │┃                                              ┃
└──────── 196/318 ─┘└──────────────────── All ─┘┗ /shine▏ ━━━━━━━━━━━━━━━━━━━━━━━━━━━━ 4 of 165 ━┛
 type to narrow  ↑↓ move  ⏎ keep filter  Esc clear  a append  i play next  ? help
```

**Entry styles.** `v` cycles the style of the focused pane: A, then B, then C, then A again.
Style C is always in the Tracks pane's cycle, and in the Artists and Albums panes' only when
artwork is shown; with artwork off, those two have just A and B. The choice is saved per pane;
the Artists and Albums panes start in style C, which is drawn as style B when artwork is off, and
the Tracks pane starts in style B. Track rows start with a mark column (`▶` for the track being
heard). A selected entry's highlight leaves its artwork's colors alone.

| Pane | Style A | Style B | Style C |
|---|---|---|---|
| Artists | 1 line: name | 2 lines: **name** / *album count · track count* | 3 lines: image · **name** / *album count* / *track count* |
| Albums | 1 line: title (year) | 2 lines: **title** / *year · track count · total time* | 3 lines: art · **title** / *year* / *track count · total time* |
| Tracks | 1 line: `n  Title` | 2 lines: `n  Title` / *time · year · genre · format* (+ *`+1 copy`* when hidden alternates exist) | 3 lines: `n  Title` / *time · year · every genre* / *the whole format* (+ *`+1 copy`*) |

Lines in *italics* use the dimmed secondary style. The pseudo-entries use the same styles, with a
generic stacked image and counts in place of a year (*All albums*: album count / track count ·
total time). Under *All albums*, track rows show the album instead of the track number:
`Title · Album` in 1-line style, `Title` / *Album (year) · time · genre · format* in 2-line
style, and `Title` / *Album (year) · time · genres* / *format* in 3-line style. The year in a track's second line is the track's own, so a greatest-hits album or a
reissue shows when each song came out; a track whose tags have no year shows none, as with a
missing genre, rather than the album's. Under *All albums* it's shown only when it isn't the
album's. The genre is up to two genres and a dim `+N` for the rest (`Rock / Classic Rock +1`;
*Genres* below). A second line that doesn't fit first cuts the genres to one and `+N`, then
leaves fields out whole: the genre first, then the year, then the format; the album, the time and
*`+1 copy`* stay. The 3-line style leaves nothing out: its second line has every genre
(`Progressive Rock / Psychedelic Rock / Art Rock`), its third the expanded player's format
(`FLAC · 16-bit · 44.1 kHz · Stereo · 1,011 kbps`) and then *`+1 copy`*, each cut with an
ellipsis when it doesn't fit. A track whose artist differs from the album
artist also shows its artist (see *Which artist?*).

**Discs.** An album has more than one disc when one of its tracks is on disc 2 or later, or its
tags say so; a missing disc number counts as disc 1. In such an album's Tracks pane, a one-line
*Disc n* heading (`list.heading`) goes above each disc's first track, in both styles; the cursor
skips it, and quick-find's matches leave it out. An album with only disc 2 in the library shows
*Disc 2*. Under *All albums* there are no headings: a multi-disc album's tracks show `Disc n`
after the album, `Title · Album · Disc 2` or *Album (year) · Disc 2 · time · …*.

**Artwork sources**

- *Artist image:* `artist.jpg` (also `.jpeg`, `.png`, `.webp`, case-insensitive) in the directory
  of one of the artist's tracks, then its parents, up to and including the top of its source
  folder. Their own albums' tracks come before those they're only credited on, which sit in
  another artist's folder (*Tom Petty and the Heartbreakers/* sorts before *Tom Petty/*);
  preferred copies first in each. Only the first 8 track directories
  are searched, since *Various Artists* can have hundreds and an artist folder is reached from any
  of them. Otherwise a generic artist silhouette.
- *Album art:* in order of priority (when an album's tracks come from several sources, the
  directories of the preferred copies are checked first):
  1. A directory image: `cover`, `folder`, `front`, `album`, `albumart` with the same extensions.
     The parent directory is also checked, to handle `CD1/` and `CD2/` layouts.
  2. Embedded art from the album's first track that has any.
  3. A built-in generic album image.

  The name list and the file-vs-embedded priority can be configured. Parent directories are only
  searched inside the source folder, and embedded art is tried on an album's first 3 tracks (each
  try reads a file). An image that doesn't decode is skipped; a truncated JPEG decodes with its
  missing part filled, which is shown as is.
- *Remembered results:* what the search found (the image file, or the audio file with the
  embedded art) or that it found nothing is stored with the album or artist (`albums.art_path` and
  `art_source`, `artists.image_path`), so the search runs once between scans. The result is
  searched for again when:
  - a scan of its source finishes, whatever it found: covers and artist images are added,
    replaced and removed without any audio file changing, so every result of the source is
    forgotten, and each is searched for again when it's next shown (a few file lookups; the
    thumbnails stay cached by path and modified time). A scan also forgets the results of each
    directory it rewrites as it goes, before and after the rewrite, so a cancelled scan
    keeps them right for what it wrote;
  - its source is removed, or merged into a containing source;
  - the remembered file is gone or no longer decodes;
  - `cover_names`, `artist_images` or `prefer_embedded_art` changed since the results were found
    (a fingerprint of them is kept in the cache directory): every result.

  So an image added to a folder shows after the next rescan (`r`). The resolver writes the results through its own
  connection with a 1 s busy timeout; they're a cache, so a write that fails only means searching
  again.

  The UI's artwork cache remembers what each album and artist showed, by id, so it's told when
  that may have changed: after every scan (finished or stopped) and when a source is removed or
  merged, which also frees album ids for other albums. Albums and artists are then loaded again
  as they're drawn, showing what they showed until the new result is ready; an unchanged image
  isn't decoded or encoded again, so kitty isn't sent it again.
- *Thumbnails:* images are shrunk once to at most 640 px (what the artwork cache decodes to) and
  kept as JPEG in `~/.cache/sap/art/`, keyed by the source file's path, mtime and size, so an
  image on a network share is read and decoded at full size only once. Album covers and artist
  images share the cache, which is limited to `library.art_cache_size` (200 MB by default, about
  2,000–4,000 images; 0 keeps none) and evicts the least recently used:
  - A thumbnail's mtime is when it was last used. A hit updates it, but only when it's more than an
    hour old, so showing the same covers again doesn't write to the disk each time.
  - The total size is counted from the directory on the first write of a run and kept up to date
    after that. When a new thumbnail takes it over the limit, the oldest are deleted until it's at
    90% of the limit, so eviction (one directory listing, local) runs once per many new thumbnails.
  - Temporary files a crash left behind are deleted when the directory is listed.
  - An evicted thumbnail is made again from its source the next time it's shown. The remembered
    results point at the source files, not the thumbnails, so eviction never invalidates them.

**Which artist?** Files carry two artist tags. `ARTIST` (ID3 `TPE1`) credits the track: often
`Daft Punk feat. Pharrell Williams`, or a different performer on every track of a compilation.
`ALBUMARTIST` (ID3 `TPE2`, MP4 `aART`) credits the album and is the same on every track. sap
follows the convention most players and taggers share (Apple Music/iTunes, foobar2000, MusicBee,
Plex, Navidrome, and MusicBrainz Picard when it writes tags):

- **The Artists pane lists album artists.** Each album appears under exactly one artist. A
  compilation stays one album under *Various Artists* instead of splitting into twenty single-track
  artists, and a guest appearance doesn't create an artist entry holding one song.
- **Fallbacks when a file has no album artist:**
  0. If other tracks of the album have one, the most common is used, so a track missing the tag
     stays with its album.
  1. If every track of the album has the same `ARTIST`, that artist is the album artist.
  2. If the tracks' artists differ, or the compilation flag is set (`COMPILATION`, ID3 `TCMP`, MP4
     `cpil`), the album goes under *Various Artists*.

  Here "the album" means tracks with the same album title in the same directory, since that's the
  only grouping available until an album artist is known.
- **Track artists stay visible.** The player always shows the track artist. In the Tracks pane, a
  track whose artist differs from the album artist shows it: `Get Lucky — Daft Punk feat. Pharrell
  Williams`. In the filter bar a bare word matches either tag, `artist=` matches the track artist,
  and `albumartist=` matches the album artist.
- **Track-artist view.** `t` switches the Artists pane to *Track artists*: everyone credited on at
  least one track, so a guest or compilation contributor gets an entry. Selecting one shows the
  albums they appear on, with each album narrowed to their tracks. The pane title shows which view
  is active. With `library.artists = "last"` (the default) the choice is kept for the next run;
  another value starts every run there (§3.17).
- **Multiple values.** When a tag holds several artists (repeated Vorbis comments, ID3v2.4
  null-separated values, or Picard's `ARTISTS` tag), each is a separate entry in the track-artist
  view. sap doesn't split names on `&`, `,` or `feat.`, because that would break *Simon &
  Garfunkel* and *Earth, Wind & Fire*. Wherever several values of one tag are shown, outside the
  Edit dialogs (§3.6a), they're joined with a spaced slash, ` / `: `Daft Punk / Pharrell Williams` in the player
  and the Queue. The genres are shown the same way (*Genres* below).
- **Sorting** uses `ALBUMARTISTSORT` and `ARTISTSORT` when present. Otherwise a leading "The" is
  ignored (`library.ignore_articles`), so *The Who* sorts under W.

**Genres.** A track can have several genres.

- **Reading:** each value the genre tag holds is a genre: repeated Vorbis comments and APE items,
  ID3v2.4's null-separated values, ID3's numbered `(17)(24)` codes, several MP4 `©gen` values.
  Each value is also split on the separators the formats use:
  - `;` in any tag. It's what sap writes where a tag keeps one value per name and in an ID3v2.3
    genre (§4.11), and foobar2000's habit.
  - `/` in an ID3v2 tag. ID3v2.3 has no other way to hold several values, and Picard joins them
    with `/`. A 2.4 tag converted from 2.3 can still hold them, so 2.4 is split alike.
  - A name with a slash of its own is never split: the ID3v1 list's *Pop/Funk*, and Apple's
    *Hip-Hop/Rap*, *R&B/Soul* and *Singer/Songwriter*, matched ignoring case, among others too:
    `Rock/Hip-Hop/Rap` is *Rock* and *Hip-Hop/Rap*. In MP4, Vorbis and APE tags a `/` is always
    part of the name.
  - `,` and `&` never split (*Drum & Bass*), and there's no setting: the rules are the formats'.

  The parts are trimmed, empty ones dropped, and a repeat (ignoring case and accents) dropped,
  keeping the first spelling and the order.
- **Filtering:** `genre=` and the other comparisons match each genre on its own (*Filter
  language* below), so `genre==rock` finds a track of `Rock / Classic Rock` but not one of only
  `Hard Rock`.
- **Showing:** the player shows up to three genres, and the Library's Tracks rows and the Queue's
  rows two, with a dim `+N` for the rest: `Rock / Hard Rock / Blues Rock +2`. The Edit dialogs
  show them all, joined with ` / ` too, or with `; ` when one has a slash of its own (§3.6a).
- **Sorting** by genre (§3.7) compares the genres in order, so the first leads.

**Editions.** A release's edition is its label among the album's releases: *2015 Remaster*,
*Deluxe Edition*, *Expanded Edition* (A30).

- **Reading:** the `EDITION` tag, which autotag writes: `EDITION` in Vorbis comments and APE,
  `TXXX:EDITION` in ID3v2, the freeform `----:com.apple.iTunes:EDITION` in MP4. Its first value,
  trimmed; an empty one is no edition. lofty's generic tag has no key for it, so it's read from
  each format's own tag.
- **Each edition is an album:** an original and its remaster are two albums, even under one
  release group and one title (§4.7, *Album identity*), and their tracks are never copies of each
  other (§3.10).
- **Showing:** the edition follows the title in parentheses, `Fear of the Dark (2015 Remaster)`,
  in the Albums pane, the album in Tracks rows under *All albums*, the narrow layout's
  breadcrumb, *Edit album*'s heading, the player, the Queue and MPRIS's `xesam:album`.
  Quick-find in the Albums pane matches it too. A queued track follows when another album comes
  to share its title, as every queued track is read again when the library changes. With
  `library.show_editions` on, every album with an edition shows it. Off (the default), an album
  shows it only when another album of the same album artist in the library has the same title
  (normalized, as album identity compares them), so *Fear of the Dark* and *Fear of the Dark
  (2015 Remaster)* tell apart and an album alone in its title stays plain. That's the whole
  library, not the filter's view, so the text doesn't change as the filter does. A title that
  already ends with the edition in parentheses or brackets (autotag puts an expanded edition's
  label in its album tag: `Fear of the Dark (Expanded Edition)`) gets no second one.
- **Not shown** in the Edit dialogs, where Album and Edition are separate rows (§3.6a), in File
  info, or in saved playlists' `#EXTALB`.
- **Filtering:** `edition=` (`ed`) matches the edition, and a bare word does too, so `remaster`
  finds remasters. `album=` matches the title alone.
- **Sorting:** albums of the same title sort by year, then edition, with no edition first.

**Keys (Library panes)**

| Key | Action |
|---|---|
| `↑` `↓` | Move, wrapping around. The panes to the right update as you go. |
| `←` `→` | Move focus between panes |
| `Tab` / `Shift-Tab` | Move focus between the filter bar and the panes |
| `⏎` | **Play:** replace the queue and play from the top, as `⏎` on a playlist does. Artist or *All albums* → all of that artist's tracks. Album → the album. Track → the whole Tracks pane, played from that track, so `⏮` reaches the tracks before it (as `⏎` in a playlist's preview). Undo with `2` then `u`. `library.enter` changes this: `append` adds to the end of the queue and plays the first added track (a track then is just itself), and `next` inserts after the current track. |
| `a` / `A` / `i` | Add the highlighted artist, album or track to the end of the queue / the beginning / after the current track |
| `/` | Quick-find in the focused pane |
| `v` | Cycle the entry style of the focused pane |
| `c` | Reveal the playing track: selects its artist, album and track, and focuses the Tracks pane. In the track-artist view the artist is its first credited one. A pane whose entry isn't listed (hidden by the filter, say) stays on its *All* entry. |
| `t` | Artists pane: switch between album artists and track artists |
| `w` | Save the filter bar's filter to a new or existing filter playlist, or back to the line being edited (§3.8) |
| `Esc` | Close quick-find; else, while editing a filter playlist's line, stop editing (§3.8) |
| `e` | Edit the highlighted track's, album's or artist's tags (§3.6a); nothing on an *All* entry |
| `I` | Tracks pane: show the highlighted track's file info, read from the file (§3.6c) |
| `PgUp` `PgDn` `Home` `End` | Page / jump |

The tracks added by an artist or album entry respect the current filter bar. They're ordered by
Album year → Album → Disc → Track number.

**Filter bar vs. quick-find.** These are two separate tools:

- The **filter bar** (`Tab` to focus) is a persistent, structured query applied to the whole
  library (all three panes). It's saved across sessions. It applies as you type (after a 150 ms
  pause). An invalid expression keeps the last valid results and shows the error inline, in
  place of the totals, with the part at fault underlined (here `yeer`). When the row is too
  narrow for the message, only the underline shows.

  ```
   Filter ▏genre=rock yeer>1970                       unknown field 'yeer' — did you mean 'year'?
  ```

  Keys in the filter bar: `⏎` or `Tab` returns to the panes (applying an edit still waiting),
  `Esc` clears the filter and returns, `↑`/`↓` recall history, `Ctrl-U` clears the line, `Ctrl-W`
  deletes a word. While the bar has focus, the terminal cursor shows where typing goes, the
  prompt is drawn in `filter.prompt.focused` (the accent, like a focused border) instead of the
  dim `filter.prompt`, and every pane is drawn unfocused.

  **History.** Leaving the bar (`⏎`, `Tab`) with a valid, non-empty filter that isn't in the
  history yet adds it as the newest, saved in the library (`filter_history`, the newest 100). A
  filter from the history keeps its place: recalling one and leaving doesn't reorder anything.
  Where you are in the history is the bar's text: from a filter in the history, `↑` goes to the
  next older one and `↓` to the next newer one. From text that isn't in the history (a new or
  edited filter not yet left), `↓` does nothing, and `↑` goes to the newest, keeping the text
  aside. `↓` from the newest brings that text back, or with none kept clears the filter.
  Leaving the bar drops the kept text. Each is applied at once, so a stray arrow loses nothing.

- **Quick-find** (`/`) is a transient fuzzy narrowing of the *focused pane only*, in the style of
  fzf. Matched characters are highlighted. The query shows at the left of the pane's bottom
  border, in `pane.query` so a narrowed list is obvious, and the match count on the right (with
  minimal borders, the query follows the title in the header row and the count is on the right;
  when it's tight the count goes first, then the title is cut). `↑`/`↓` move through the matches. `⏎` keeps the narrowing and returns to normal keys.
  `Esc` clears it. Matches are ordered best first (ties keep the list's order), and the query
  takes fzf's syntax (`'exact`, `^prefix`, `suffix$`, `!not`). Clearing leaves the cursor on the
  entry it was on, so `/shine` `⏎` `Esc` shows the found track in the full list. In the
  Library, artists match by name, albums by title and tracks by title (under *All albums* too);
  the *All* entries never match, and the count leaves them out. The panes to the right
  follow the narrowed cursor, and a pane whose entries are replaced (the pane to its left moved
  to another entry) drops its narrowing; one read again (the filter changed) keeps its query.
  While typing the query, `←` `→` keep the narrowing and change pane, as `⏎` then the arrow
  would (the query isn't long enough to need editing in the middle).
  Quick-find is also available in the Queue, Playlists, Sources and File picker lists.

**Filter language**

Terms separated by spaces are ANDed. Field names and values are case-insensitive.

| Form | Meaning | Example |
|---|---|---|
| `word` | Artist, album or title contains *word* | `floyd` |
| `field=value` | Field contains value | `genre=rock` |
| `field==value` | Field equals value exactly | `artist=="Yes"` |
| `field!=value` | Field does not contain value | `genre!=live` |
| `field<n` `<=` `>` `>=` | Numeric comparison | `year>=1970` |
| `field=a..b` | Inclusive range | `year=1970..1979` |
| `field=a\|b` | Any of | `genre=rock\|metal` |
| `-term` | Negate any term | `-genre=christmas` |
| `"…"` | Quoting for spaces | `album="dark side"` |

Fields (with short aliases): `artist` (a), `albumartist` (aa), `album` (al), `title` (t),
`genre` (g), `edition` (ed), `year` (y), `track` (n), `disc`, `format` (f, e.g. `f=flac`), `duration` (d, e.g.
`d>10:00`), `bitrate` (br), `path` (p), `source` (s, matches a source's name or location, e.g.
`s=nas`). An unknown field gets a "did you mean" suggestion.

Matching ignores case and accents (`bjork` finds *Björk*). A bare word matches the title, the
track artist and every credited artist, the album artist as tagged and as resolved (so `various`
finds compilations), the album (an untagged file's album is its directory) and the edition. `artist==` also
matches any credited artist exactly. `genre` compares each of a track's genres on its own (§3.6,
*Genres*): for a track of `Rock / Classic Rock`, `genre==rock` and `genre==rock|metal` match;
`genre=rock genre=classic` matches, as both terms find a genre; `genre!=rock` and `-genre==rock`
don't, as they need no genre to match. A value holding `;` matches nothing, since no single genre
holds one. Durations compare in whole seconds. `!=` and `-term` include tracks where the field is
empty, so `-genre=live` keeps untagged tracks. The filter narrows the artists, albums, tracks and
totals alike.

**Empty library** (no tracks at all; a filter that matches nothing shows empty panes instead). A
library that can't be read shows its error in the same single pane.

```
┏ Library ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
┃                                                                                              ┃
┃    Your library is empty.                                                                    ┃
┃    Press 4 to open Sources and add a music folder, or ⏎ to go there now.                     ┃
┃                                                                                              ┃
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
```

**Narrow terminals (< 60 columns).** Only the focused pane is shown, at full width, with a
breadcrumb in its title (`Pink Floyd › Wish You Were Here`). `→` drills in and `←` goes back up.
The Artists pane keeps its title; the Albums pane is titled by its artist (or *All artists*),
and the Tracks pane by its artist and album (or *All albums*). Revealing the playing track (`c`)
shows its Tracks pane.

```
┏ Pink Floyd › Wish You Were Here ━━━━━━━━━━━━━━━━━━━━━━━━┓
┃▌ 1  Shine On You Crazy Diamond (Parts I–V)              ┃
┃  2  Welcome to the Machine                              ┃
┃  3  Have a Cigar                                        ┃
┃ ▶4  Wish You Were Here                                  ┃
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━ 5 tracks ━┛
```

### 3.6a Editing tags (`e`)

sap fixes small mistakes in tags as you find them: a misspelled artist, a missing track total, an
album split in two by a typo. It isn't a tagger. Sort tags, MusicBrainz IDs, ReplayGain, cover art
and the compilation flag are left to dedicated tools (Picard, Kid3, foobar2000, rsgain), which sap
can run on what's highlighted (§3.6b).

`e` in a Library pane edits what's highlighted: the track, the album or the artist. On *All
artists* or *All albums* it does nothing. Only library tracks are edited, from a source that can
write tags (§4.10; every folder can). The Queue's `e` stays reserved: its entries can be files
outside the library.

**Which files.** An album or artist edit reaches all of its tracks, whatever the filter bar shows.
Every edit also reaches each track's other copies (§3.10): a copy left with the old tags would
stay under the old album and look as if the edit hadn't happened. The dialog's footer counts the
tracks and the files.

**Edit track** shows the tags the Library uses. The first line is the file.

```
┏ Edit track ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
┃ ~/Music/Pink Floyd/Animals/02 Dogs.flac                        ┃
┃                                                                ┃
┃   Title         ▏Dogs                                          ┃
┃   Artist        ▏Pink Floyd                                    ┃
┃   Album artist  ▏                                              ┃
┃   Album         ▏Animals                                       ┃
┃   Edition       ▏                                              ┃
┃ ● Track number  ▏2█                                            ┃
┃ ● Track total   ▏5                                             ┃
┃ ● Disc number   ▏removed                                       ┃
┃   Disc total    ▏                                              ┃
┃   Year          ▏1977                                          ┃
┃   Genre         ▏Progressive Rock / Rock                       ┃
┃                                                                ┃
┃  3 changes · writes 2 files (1 copy)                           ┃
┃           ⏎ save   Esc cancel   ^O original                    ┃
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
```

A track whose credited artists differ from its Artist (a separate `ARTISTS` tag, as Picard
writes: `Daft Punk feat. Pharrell Williams` credited as `Daft Punk` and `Pharrell Williams`) gets
an **Artists** row after Artist: it's what the track-artist view lists, so the two can be fixed
together. When they're the same values, editing Artist changes both.

**Edit album** has the tags an album's tracks share: Album, Edition, Album artist, Year, Genre,
Track total and Disc total. Title, Artist and the track and disc numbers belong to each track and aren't
offered. A field the tracks disagree on shows a dim `multiple values`. Typing in it starts from
empty, and what it holds when saved goes to every track; emptied, the tag is removed from every
track; left alone, nothing changes. Track total counts one disc, so a multi-disc album usually
shows `multiple values` there.

```
┏ Edit album ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
┃ The Wall · Pink Floyd · 26 tracks                              ┃
┃                                                                ┃
┃   Album         ▏The Wall                                      ┃
┃   Edition       ▏                                              ┃
┃   Album artist  ▏Pink Floyd                                    ┃
┃   Year          ▏1979                                          ┃
┃ ● Genre         ▏Progressive Rock█                             ┃
┃   Track total   ▏multiple values                               ┃
┃ ● Disc total    ▏2                                             ┃
┃                                                                ┃
┃  2 changes · writes 26 tracks (52 files)                       ┃
┃           ⏎ save   Esc cancel   ^O original                    ┃
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
```

**Rename artist** is a prompt (§3.12) holding the name, in the album-artist and track-artist
views alike.

```
┏ Rename artist ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
┃                                                              ┃
┃  Name ▏Beyoncé█                                              ┃
┃  Changes 87 tracks. Beyoncé is already an artist with        ┃
┃  3 albums, so the two merge.                                 ┃
┃                                                              ┃
┃                  ⏎ rename      Esc cancel                    ┃
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
```

- It replaces each Album artist, Artist and Artists value equal to the name across the library,
  equal as the library groups artists (case, spacing and typographic quotes folded), so a spelling the row gathers
  is renamed too. The hint under the field counts the tracks, and says when the new name is
  another artist's, which merges them.
- Only whole values change. A credit such as *Beyoncé feat. Jay-Z* is left as it is: changing
  names inside one is guesswork (§3.6, *Multiple values*).
- An artist no tag names can't be renamed: a *Various Artists* sap made up for an album with
  mixed artists, or the empty artist of tracks with none. The dialog says so and suggests
  editing the albums instead.

**The fields.**

- A changed field has `●` at its left, the unsaved marker Settings uses. One emptied shows a dim
  `removed`, so it's told apart from a field that was empty all along.
- Artist, Artists and Album artist show several values joined with `; ` and save them as
  separate values again.
- Genre shows its values joined with ` / `, as the rest of sap does (`Progressive Rock / Rock`),
  or with `; ` when one has a slash of its own (`Hip-Hop/Rap; Soul`), so each still reads as one.
  Either can be typed between values: `;`, or a spaced slash; a slash without spaces is part of
  the name. The genres are those read (§3.6, *Genres*), so a file's one `Rock; Blues` or
  ID3v2.3 `Rock/Blues` shows as two, and saving a change writes them as separate values the way
  the format keeps them (§4.11).
- Track and disc numbers and totals are whole numbers from 1; Year is 1 to 9999. A value that
  doesn't parse is refused with a line under the fields saying which. A number past its total is
  allowed.
- How each field is written, Year in particular, is in §4.11.

**Keys (tag dialogs, the `tag_form` context)**

| Key | Action |
|---|---|
| `↑` `↓` / `Tab` `Shift-Tab` | Move between fields, wrapping around |
| Text-field keys | Edit the field, as in the filter bar |
| `Ctrl-O` | Put the field back as it was (its original) |
| `Ctrl-T` | Run the track or album command on the dialog's tracks (§3.6b); only when one would run |
| `⏎` | Save |
| `Esc` | Cancel; when something changed, ask first: *Discard 3 changes?* |

**Saving.** The dialog closes and the files are written in the background, with progress in the
tab bar's status as a scan's is. The Library then reads again, its highlight following the edited
tracks to their album and artist even when the edit renamed them, and queued tracks (the playing
one too) show their new tags. A file that can't be written (read-only, gone) goes to the error
view, and the rest are still written: *Wrote 85 of 87 tracks; 2 failed (press !)*. There's no
undo; the markers and counts are the check before saving.

### 3.6b Running a command on tracks (`Ctrl-T`)

sap measures no loudness and fetches no artwork, but it can run a tool that does on what you're
looking at: a **track command** and an **album command**, set in Settings (§3.9a). Then it reads
the files again, artwork included, so the Library shows what the command changed. Both are empty
by default, and the feature stays out of sight until one is set.

**Where.** `Ctrl-T` in the tag dialogs (§3.6a): Edit track, Edit album and Rename artist. The key, and its hint in the dialog's footer (`^T run rsgain`,
the command's first word), appear only in a dialog where a command would run; the help overlay
lists it once either command is set. The dialog closes
and the command runs; with changes made in it, the key is refused with a line under the fields,
*Save or discard the changes first*, since the command would read the files before they're
written.

**Which command, on what.**

| Dialog | With an album command | With only a track command |
|---|---|---|
| Edit track | the track command | the track command |
| Edit album | the album command, once per directory | the track command on each track |
| Rename artist | the album command, once per directory of each album | the track command on each track |

- When both are set, an album or an artist runs only the album command. It gets every file of
  the directory, so a script that also does per-track work loops over them itself.
- The tracks are the dialog's, each with its other copies (§3.10), as an edit reaches them. An
  artist's are every track the Library lists under it in the Artists view showing, whether or
  not its tags hold the name, so a made-up *Various Artists* works too, where renaming doesn't.
- **Once per directory:** an album's files in a FLAC folder and their copies in an MP3 folder get
  a run each (album gain is measured for each set, and each folder gets its own cover), as does
  each disc folder of a `CD1/` `CD2/` layout. A script that wants the whole album can look in
  `"$dirname/.."`.
- More than one run asks first, with the count: *Run rsgain on 26 tracks (52 files, 2 folders)?*

**What the command gets.** It runs with `sh -c`, in `$dirname`, with the terminal as its input
and output. The values are **environment variables**, not spliced into the command's text, so
no file name can break out of it: quote them as in any shell script (`"$path"`). `sh`, never
`$SHELL`: zsh ties `$path` to `PATH`.

| Variable | Track command | Album command |
|---|---|---|
| `path`, `filename` | the track's file, and its name | not set |
| `dirname` | the file's directory | the directory |
| `"$@"` | the track's file | the album's files in the directory, in disc and track order |
| `title`, `artist` | the track's | not set |
| `album`, `edition`, `albumartist`, `year` | the track's | the album's |

A value the tags don't have is set and empty. For example, `rsgain custom -a -s i "$@"` as the
album command writes track and album ReplayGain; `fetch-cover "$albumartist" "$album" "$dirname"`
could fetch a cover.

**The terminal.**

- sap hands the terminal over as for `Ctrl-Z`: raw mode and the full screen are left (inline,
  the player's rows are cleared) and keys aren't read. The output goes to the shell's screen and
  stays in its scrollback.
- Before each run sap prints a dim line saying which: `── 3/12 · ~/Music/Pink Floyd/Animals/03
  Dogs.flac`, or for an album `── 1/2 · ~/Music/Pink Floyd/The Wall/CD1 · 13 files`.
- `Ctrl-C` reaches the command, not sap, which catches `SIGINT` and `SIGQUIT` and does nothing
  with them while a command runs, as a shell does (ignoring them would leave the command
  ignoring them too). A command stopped by a signal stops the runs left: *Stopped after 3 of 12*.
- At the end: *Ran 12 times; 1 failed (exit 2). Press any key to return to sap.* The key is
  taken, then sap takes the terminal back and draws everything again. Each failure goes to the
  error view (§3.12) with its file or directory and its exit status or signal; 127 says the
  command wasn't found.
- **Playback carries on.** Unlike `Ctrl-Z`, sap isn't stopped: tracks follow each other, and
  MPRIS and media keys work. Only drawing and reading keys wait.

**Afterwards, everything run on is read again,** whether or not the commands succeeded (one that
failed may have changed some files first), as a job in the library's queue, so never beside a
scan:

- Each file is read through its source and its directory rewritten as after a tag write (§4.11),
  with its new size and mtime, so the next rescan skips it.
- The artwork remembered for the files' albums, and for every artist the files name (album
  artist or credited), is forgotten and searched for again when next shown: a new `cover.jpg`
  in the album's folder, or `artist.jpg` in the artist's folder above it, shows at once. The
  artwork on screen is loaded again, as after a scan.
- The Library and the queue show the new tags, the playing track's too, and the queue's tracks
  play at their new ReplayGain (the playing one's ramped, as a Settings change is).

### 3.6c File info (`I`)

What's in a file, read from the file: its format, every tag it carries and the cover embedded in
it, set out after the General section `mediainfo` prints. It answers what the Library can't,
since the Library keeps only the tags it uses: why a genre splits as it does, which tag format
the file has, whether the cover is embedded or comes from the folder, what a tagger wrote that
sap ignores. It only shows; nothing is written.

**Where.** `I` on the highlighted track in the Library's Tracks pane, or on the Queue's cursor
entry, which can be a file outside the library. On the Artists and Albums panes it does
nothing. The Tracks pane's help bar lists `I info` after `e edit`, and the Queue's after
`c reveal`.

```
┏ File info ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
┃ ~/Music/Oingo Boingo/Boi-Ngo/01 Home Again.m4a                                             ┃
┃                                                                                            ┃
┃ ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   Format         MPEG-4 · Apple audio with iTunes info                    ┃
┃ ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   Audio          AAC-LC · 266 kbps · 48 kHz · Stereo                      ┃
┃ ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   Duration       5:13                                                     ┃
┃ ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   File size      9.93 MiB                                                 ┃
┃ ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   Modified       3 days ago                                               ┃
┃ ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   Tag format     iTunes (MP4)                                             ┃
┃ ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   Encoder        Lavf63.1.102                                             ┃
┃ ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   Cover          Front cover · JPEG · 600×600 · 157 KiB                   ┃
┃                                                                                            ┃
┃                    Tags                                                                    ┃
┃                    Title          Home Again                                               ┃
┃                    Artist         Oingo Boingo                                             ┃
┃                    Album          Boi-Ngo                                                  ┃
┃                    Album artist   Oingo Boingo                                             ┃
┃                    Track          1 of 9                                                   ┃
┃                                                                                            ┃
┃ Changed since the last scan: the Library shows older tags. Rescan to update.               ┃
┃                                   ↑↓ scroll   Esc close                          ▼ 19 more ┃
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛

```

Scrolled down, the rest:

```
┃                    Date           1987-03-02                                               ┃
┃                    Original date  1987-03-02                                               ┃
┃                    Genre          Rock / New Wave                                          ┃
┃                                                                                            ┃
┃                    ReplayGain                                                              ┃
┃                    Track          −7.21 dB · peak 0.988                                    ┃
┃                    Album          −6.85 dB · peak 1.000                                    ┃
┃                                                                                            ┃
┃                    MusicBrainz                                                             ┃
┃                    Recording      4cd16971-c686-454a-bbe2-2e893f790618                     ┃
┃                    Release        ac3751a1-02ea-4c57-8220-e4cdf5c7ff89                     ┃
┃                    Release group  338d8c4c-4e7f-3679-aceb-8a96e9bb24bb                     ┃
┃                    Artist         166bc1cb-a2b7-412d-bcd5-5f439d2cf5f1                     ┃
┃                                                                                            ┃
┃                    Other tags                                                              ┃
┃                    YEAR           1987-03-02                                               ┃
┃                    ORIGINALDATE   1987-03-02                                               ┃
```

**Reading.** The file is read when `I` is pressed, on a thread of its own (not the library's
job queue, which a scan can hold for minutes), so the dialog opens at once with `Reading…` until
the rows are ready; on a local disk that's too quick to see. A file that can't be read (gone, on
a source that isn't mounted, not audio) keeps the dialog with the path and why. `Esc` while
reading closes it and the result is dropped. An entry that isn't a file (a future stream) does
nothing.

**The rows**, in four groups under dim headings, the labels aligned as in the Edit dialogs. A
field the file doesn't have is left out, as everywhere in sap, and several values are joined with
` / ` (§3.6, *Multiple values*).

1. **The file**, the rows beside the cover:
   - **Format:** the container as `mediainfo` names it (`FLAC`, `MPEG Audio`, `MPEG-4`, `Ogg`,
     `Wave`, `AIFF`), and an MP4's major brand after it (`M4A ` is *Apple audio with iTunes
     info*, `M4B ` *Apple audiobook*; another brand as written).
   - **Audio:** the expanded player's Format line (§3.4), which covers the bit rate and its mode.
   - **Duration** (`5:13`, `1:02:45`), **File size** in `mediainfo`'s binary units to three
     figures (`9.93 MiB`, `157 KiB`), **Modified** as Playlists dates a file (`3 days ago`).
   - **Tag format:** every tag the file carries, the one sap reads first: `ID3v2.3 + ID3v1`,
     `Vorbis comments`, `iTunes (MP4)`, `APEv2 + ID3v1`.
   - **Encoder:** the encoder or encoding application the tag names (`TSSE`, `ENCODER`, `©too`),
     or else the Vorbis comments' vendor string (`reference libFLAC 1.4.3`), as `mediainfo` shows
     it.
   - **Cover:** the embedded picture sap shows (the front cover if one is marked, otherwise the
     first): its type, format, size in pixels and in bytes; `· 3 pictures` after it when there
     are more. This is the one row shown when empty, as `none`: whether a file has its own cover
     is often the question.
2. **Tags:** the Library's fields (Title, Artist, Artists when they differ, Album, Edition, Album artist,
   Track and Disc as `1 of 9`, Genre as read, §3.6 *Genres*), and those sap reads but keeps
   in part or not at all: **Date**, **Original date** and **Release date** in full, Compilation, Composer,
   Comment, Publisher, Copyright, ISRC, the four sort tags, and Lyrics as a count (`24 lines`).
3. **ReplayGain** (track and album gain with peak) and **MusicBrainz** (recording, release,
   release group, artist and album artist IDs).
4. **Other tags:** every item not shown above, read from each format's own tag (ID3v2 frames, a
   `TXXX` by its description; Vorbis comments; MP4 atoms, a freeform one by its name; APE and
   RIFF `INFO` items), under its key as written, as `mediainfo` lists them. A key's values are
   kept together, and a value another tag repeats is shown once. An ID3v2 comment with a
   description (iTunes' `iTunNORM`, `iTunSMPB`) is listed here under it, not as the Comment.
   Binary items show their size (`binary, 2.1 KiB`).

The values come from the tag sap reads (the first that has the field), so the dialog agrees with
the Library, and **Tag format** says what else is there. A long value (the path, a comment)
wraps under its column. A label wider than 16 columns (an item's key such as
`com.apple.iTunes:iTunNORM`) gets a line of its own, its value under it.

**The cover** is drawn at the expanded player's size (§3.4): 8 rows, as many columns as make it
square, by the protocol the player uses (kitty, iTerm2, sixel or `blocks`). Only the picture
embedded in the file is shown, never the folder's `cover.jpg` or the built-in image: the dialog
describes the file. It stays at the top left while the rows scroll beside it. With no embedded
picture, with no artwork shown (`ui.artwork` `off`, or `blocks` without color), or below 60
columns, the column is left out and the rows start at the left edge; a box too short for all 8
rows of it leaves it out too.

**Changed since the last scan.** When a library track's file has a size or modified time other
than the last scan recorded, a line above the keys says so: *Changed since the last scan: the
Library shows older tags. Rescan to update.* A file outside the library gets no such line.

**Size.** As wide as the rows need, up to 100 columns, and as tall as they are, up to the
manager area (dialogs never cover the player). When they don't all fit, the footer counts the
rows below (`▼ 19 more`).

**Keys (the `file_info` context)**

| Key | Action |
|---|---|
| `↑` `↓` `PgUp` `PgDn` `Home` `End` | Scroll |
| `Esc` / `I` | Close |

### 3.7 Queue mode (`2`)

A single list of what will play, shown here with a 3-track block selection and the expanded
player:

```
 sap   1 Library  [2 Queue]  3 Playlists   4 Sources
┏ Queue · 12 tracks · 1h 01m · 56:00 left ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
┃   #  Title                          Artist                 Album                  Year  Time ┃
┃   1  Speak to Me                    Pink Floyd             The Dark Side of the…  1973  1:13 ┃
┃   2  Breathe (In the Air)           Pink Floyd             The Dark Side of the…  1973  2:43 ┃
┃ ▶ 3  On the Run                     Pink Floyd             The Dark Side of the…  1973  3:36 ┃
┃   4  Time                           Pink Floyd             The Dark Side of the…  1973  6:53 ┃
┃▌  5  Tom Sawyer                     Rush                   Moving Pictures        1981  4:36 ┃
┃▌  6  Red Barchetta                  Rush                   Moving Pictures        1981  6:10 ┃
┃▌› 7  YYZ                            Rush                   Moving Pictures        1981  4:26 ┃
┃   8  Limelight                      Rush                   Moving Pictures        1981  4:21 ┃
┃   9  Kashmir                        Led Zeppelin           Physical Graffiti      1975  8:37 ┃
┃  10  Ten Years Gone                 Led Zeppelin           Physical Graffiti      1975  6:32 ┃
┃ !11  The Song Remains the Same (m…  Led Zeppelin           Houses of the Holy     1973  5:29 ┃
┃  12  Sirius / Eye in the Sky        The Alan Parsons Pro…  Eye in the Sky         1982  6:25 ┃
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━ 3 selected · 7/12 ━┛
 ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   On the Run                                                         ▶ Playing
 ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   Pink Floyd                                                           3 of 12
 ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   The Dark Side of the Moon                                       ⇄ Repeat all
 ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   Track   3 of 10                                                    vol 70%
 ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   Year    1973
 ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   Genre   Progressive Rock
 ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   Format  MP3 · VBR · ~245 kbps · 44.1 kHz · Joint Stereo
 ▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓▓   1:05 ━━━━━━━━━━━━━━━━━━━●············································· 3:36
 ⏎ play  d remove  C clear  u undo  ^↑↓ select  Alt↑↓ move  i play next  s sort  w save  ? help
```

The title shows the track count, total duration, and time left (the durations are left out when
no entry has one). The status is the cursor's position and how many entries are selected. Each
row starts with a mark after the gutter: `▶` for the playing track, `!` for a missing file
(dimmed, skipped on play), and `›` for the cursor inside a block selection. Columns adapt to the
pane's width: Album is dropped below 90 columns, then Year below 72, and below 60 rows are Title +
Time with the artist on a second line under the title. Each row keeps a column clear on the right.
An empty queue says how to fill it. The cursor and the block selection live in the `PlayQueue`
(edits move them), so moving them is an intent, not an edit: undo doesn't record it. `v`
switches to a two-line style:

```
┏ Queue · 12 tracks · 58:21 · 41:08 left ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
┃   3  On the Run                                                                              ┃
┃      Pink Floyd — The Dark Side of the Moon · 1973 · Progressive Rock · MP3-VBR/~245 · 3:36  ┃
┃ ▶ 4  Time                                                                                    ┃
┃      Pink Floyd — The Dark Side of the Moon · 1973 · Progressive Rock · MP3-VBR/~245 · 6:53  ┃
┃   5  Tom Sawyer                                                                              ┃
┃      Rush — Moving Pictures · 1981 · Rock · FLAC/24·96k · 4:36                               ┃
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━ 4/12 ━┛
```

The second line shows up to two genres and a dim `+N` for the rest, and several artists joined
with ` / ` (§3.6, *Genres* and *Multiple values*).

**Keys (Queue)**

| Key | Action |
|---|---|
| `↑` `↓` | Move the cursor (wraps). Clears the selection. |
| `Ctrl-↑` `Ctrl-↓` | Extend a contiguous block selection |
| `Ctrl-A` / `Esc` | Select all / clear selection |
| `Alt-↑` `Alt-↓` (also `K` `J`) | Move the selection (or the cursor row) up or down one |
| `Alt-Home` `Alt-End` (also `T` `B`) | Move the selection to the top / bottom |
| `i` | Move the selection to play right after the current track |
| `⏎` | Play the entry under the cursor |
| `d` / `Del` | Remove the selection from the queue (undoable) |
| `C` | Clear the queue (undoable) |
| `s` | Sort menu (applies to the selection, or the whole queue) |
| `w` | Save the queue to a new or existing playlist |
| `u` | Undo the last queue edit (up to 50 levels) |
| `c` | Reveal the playing track |
| `I` | Show the cursor entry's file info, read from the file (§3.6c) |
| `/` | Quick-find |
| `v` | Toggle one-line / two-line rows |

Removing the playing entry doesn't stop it: it plays to its end, the player still shows it, and
what follows is the entry after where it was. After every edit and undo the engine is told the new
next track.

**Sort menu** (`s`). It sorts the block selection, or the whole queue, and says which in its
title (`Sort 3 selected`, `Sort queue`). A key sorts and closes it, `Shift` + key sorts descending,
and `Esc` closes it; the keys and their names come from the keymap. It keeps its border with
`ui.borders = "minimal"`. The playing track keeps playing, and the "current" marker follows it to
its new position. `r` (random) is the shuffle: the queue is physically reordered, so there's no
hidden shuffle state. Every sort is an edit `u` undoes.

**Quick-find in the queue** (`/`) matches titles (file names for untitled tracks) and moves the
queue's cursor to the match as you type. A block selection doesn't survive it. Once `⏎` keeps
the narrowing, the matches are still best first, not in play order, so the cursor moves through
them, `⏎` plays, and `c` goes to the playing track if it's a match, but the keys that select a
block or edit the queue do nothing until `Esc` shows the whole queue again, the cursor on what
was found. If the queue changes underneath (tracks added from the Library), it's matched again.

```
┏ Sort 3 selected ━━━━━━━━━━━┓
┃  a  Artist                 ┃
┃  l  Album                  ┃
┃  t  Title                  ┃
┃  n  Track number           ┃
┃  y  Year                   ┃
┃  g  Genre                  ┃
┃  r  Random (shuffle)       ┃
┃                            ┃
┃  ⇧ + key = descending      ┃
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
```

**Save to playlist** (`w`). Type a name for a new playlist, or move down to pick an existing one:

```
┏ Save queue as playlist ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
┃ Name ▏Road Trip█                                           ┃
┃ ────────────────────────────────────────────────────────── ┃
┃▌+ New playlist "Road Trip"                                 ┃
┃  Road Trip Classics          38 tracks   (replace / append)┃
┃  Road Trip 2019              22 tracks   (replace / append)┃
┃                                                            ┃
┃  ⏎ save   ↑↓ pick existing   Esc cancel                    ┃
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
```

Typing narrows the existing playlists to those whose name holds the text. A new playlist is saved
in the playlist directory as `<name>.m3u8`. If a playlist file by that name is already there,
listed or not, sap never writes over it unasked: `⏎` asks the question below for it, and a file
that wasn't listed is listed once it's saved. Playlists whose file is gone aren't offered, and
nor are filter playlists (§3.8): a queue is tracks, not filters.

Picking an existing playlist asks how to update it:

```
┏ Update "Road Trip Classics"? ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
┃                                                            ┃
┃  r  Replace its 38 tracks with the 12 queued tracks        ┃
┃  a  Append the 12 queued tracks (50 total)                 ┃
┃  Esc  Cancel                                               ┃
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
```

### 3.8 Playlists mode (`3`)

This lists the playlists in the library's `playlists` table (§4.7), in natural order by name.
Each row points at a playlist file, which can be anywhere: an `.m3u`/`.m3u8` list of tracks, or a
`.flt` *filter playlist* of Library filters (below). A playlist is listed when sap saves it or
you open it with `o`, and `d` takes it off the list without touching the file. Files are never
found by looking in a folder, so a playlist another program saves shows up once it's opened. A
file outside the playlist directory is marked `↗`, with its folder on the second line. Each row
has a kind (§4.7), so playlists that aren't files can be added later.

The playlist directory is where sap saves new playlists: `playlists.dir` in the config file. It defaults to `Playlists` inside the system music folder
(`~/Music/Playlists`), where other players can find the playlists too. It's created on the first
save, not at startup. If the system has no music folder, the default is
`~/.local/share/sap/playlists/`.

```
 sap   1 Library   2 Queue  [3 Playlists]  4 Sources
┏ Playlists ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓┌ Road Trip Classics ──────────────────────┐
┃ Late Night Ambient                               ┃│ 1  Baba O'Riley — The Who                │
┃     24 tracks · 1h 42m · modified 3 days ago     ┃│ 2  Go Your Own Way — Fleetwood Mac       │
┃▌Road Trip Classics                               ┃│ 3  Hotel California — Eagles             │
┃▌    38 tracks · 2h 51m · modified yesterday      ┃│ 4  Tom Sawyer — Rush                     │
┃ Running                                          ┃│ 5  Kashmir — Led Zeppelin                │
┃     61 tracks · 4h 05m · modified 2 weeks ago    ┃│ 6  Born to Run — Bruce Springsteen       │
┃ ↗ summer-mix.m3u                                 ┃│ 7  More Than a Feeling — Boston          │
┃     ~/Downloads · 17 tracks (2 missing) · 1h 03m…┃│ 8  Running on Empty — Jackson Browne     │
┃                                                  ┃│   … 30 more                              │
┃                                                  ┃│                                          │
┃                                                  ┃│                                          │
┃                                                  ┃│                                          │
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━ 2/4 ━┛└────────────────────────────── 38 tracks ─┘
 ⏎ play  a append  A prepend  i play next  → preview  o open  n rename  d remove  ? help
```

**Keys (Playlists)**

| Key | Action |
|---|---|
| `↑` `↓` | Move (wraps). The preview updates as you go. |
| `⏎` | Replace the queue with the playlist and start playing (undoable in Queue) |
| `a` / `A` / `i` | Add the playlist to the end / beginning / after the current track |
| `→` / `←` | Focus the preview pane / back. In the preview, `⏎` plays from that track (a filter playlist: from that line's first track). |
| `e` | In a filter playlist's preview: edit that line in the Library |
| `o` | Open a playlist file with the file picker (filter: `*.m3u`, `*.m3u8`, `*.flt`), or a folder with its `./`: every playlist file in it and its subfolders is added, skipping hidden ones and those already listed. The cursor goes to the first, and for a folder the foot of the list says how many were added. |
| `n` | Rename (renames the file) |
| `d` / `Del` | In the list: remove the playlist from the list, after confirmation. **The file is never touched.** In the preview: delete that line (a track, or a filter) from the playlist, undoably; the file is written when you leave the playlist (*Deleting a line*, below). |
| `u` | In the preview: undo the last change to the playlist's lines, a delete or a line saved over (*Undoing line changes*, below) |
| `v` | Show / hide the preview pane |
| `/` | Quick-find |

Small changes are made in the preview, without leaving the view: `d` deletes a line from either
kind of playlist, and `e` edits a filter playlist's line in the Library (below). For anything
more, such as adding tracks to an M3U or reordering it, load it into the queue (`⏎`), edit it
there, then save it back with `w` → existing → replace. A filter playlist gets new lines from
the Library's filter bar (below).

With the preview focused, the help bar is about its lines:

```
 ⏎ play from here  d delete  e edit  u undo  ← playlists  ? help
```

(`e` only in a filter playlist's preview, and `u` only when there's something to undo.)

**Deleting a line** (`d` or `Del` in the preview) takes one entry out of the playlist at once: a
track from an M3U, or a filter from a filter playlist. It doesn't ask; `u` puts it back
(*Undoing line changes*, below), and a toast says both:

```
 Deleted 4 Tom Sawyer — Rush from Road Trip Classics · u undo
```

- **Only that entry's lines go:** an M3U track's path line and the `#EXTINF` line before it, or
  a filter's line. Everything else in the file stays byte for byte: the header, comments, the
  other entries, the line ends, and the encoding of an `.m3u` that isn't UTF-8.
- **One line a key.** `d` again deletes the next one, since the cursor stays put, so taking out
  an album's tracks is a few presses of `d`. Clearing out most of a playlist is still easier in
  the queue.
- **A missing track** (`!`, A19) or a filter that doesn't parse is deleted like any other line;
  that's often the reason to delete one.
- **Afterwards** the cursor stays where it was, on the line that took its place (or on the new
  last line). The pane's foot and the list's row are counted again, and the preview's numbers
  close up. A playlist can be left with no lines; its file stays, since sap never deletes files.
- **The queue isn't touched:** tracks already queued from the playlist stay queued. Loading the
  playlist (`⏎` `a` `A` `i`) loads it as it is now, changes and all.
- **While a line of the playlist is being edited** in the Library (below), deleting another
  line keeps the editing on its line, renumbered (*line 2 of 3*). Deleting that line stops the
  editing, leaving the filter in the bar, and the toast says so: *Deleted line 1 of Seventies
  Rock and stopped editing it · u undo*. Undoing brings the line back but not the editing; `e`
  starts it again.

**When the file is written.** Deletes and undos aren't written one by one. sap holds the
playlist's changed text and writes the file once, when you're done with the playlist:

- the list's cursor moves to another playlist;
- the Playlists view goes away: another mode, `e` to the Library, the player, or `Ctrl-Z`;
- the playlist is renamed or removed from the list (it's written first);
- sap quits, or gets `SIGTERM` or `SIGHUP` (§3.17).

Until then the preview's title is marked `●` (*┌ Road Trip Classics ● ──*), and everything that
reads the playlist (the preview, the list's row, loading it) reads the held text. Deleting a
whole album is one write, not one per track. The file is written through a temporary file and a
rename, as every save is, and nothing more is said when it works.

- **If the file changed on disk** while its changes were held (edited by hand or by another
  program), sap doesn't write over it. The held changes are dropped, the preview reads the file,
  and a toast says so: *Road Trip Classics changed on disk; your 3 changes weren't saved*.
- **Saving to the playlist with `w`** (the queue's replace or append, or the Library's for a
  filter playlist) starts from the held text, so an append keeps the deletes and nothing is
  lost. A replace or an append isn't a line change, so it ends the playlist's line history.
- **A file sap can't write** (read-only, or in a folder it can't write to) gets a toast saying
  why, and the changes stay held, marked `●`, to be tried again the next time you leave the
  playlist. On quitting, a failed write is logged and the changes are lost.

**Undoing line changes.** `u` in a playlist's preview undoes the last change to its lines: a line
deleted with `d`, or a line saved over from the Library (*Editing a line*, below). Each
playlist keeps its own history, up to 50 changes, as the queue does, for as long as sap runs;
quitting drops it, since the file can change before the next run.

- **Undo** puts the playlist back as it was before the change, byte for byte, and the cursor on
  the line it restored. A toast says what came back: *Restored 4 Tom Sawyer — Rush · u undo*
  while there's more to undo. Like a delete, it's held and written when you leave the playlist,
  so the history lasts after a write: you can come back later and still undo.
- **The history is only good for the file as sap last wrote it.** When the file changes on
  disk, or `w` replaces or appends to it, the history is dropped.
- **Renaming** the playlist keeps its history; **removing** it from the list drops it.
- There's no redo, as in the queue.

**Filter playlists.** A filter playlist is a list of Library filters (§3.6, *Filter language*),
one a line, in a UTF-8 text file with the `.flt` extension:

```
# sap filter playlist: one Library filter a line
genre=rock year=1970..1979
artist=="Pink Floyd"
album="dark side" -t=live
```

- **The file.** Each line is a filter as it's typed in the filter bar. Blank lines and lines
  starting with `#` are skipped, CRLF and CR line ends are read, and a BOM is dropped. sap writes a new
  file with the comment above and LF line ends, whole, through a temporary file and a rename, as
  it does an M3U. Appending keeps the file's text, comments and all. The file *is* the playlist:
  the library's row only points at it, so a filter playlist can be written or changed by hand and
  opened with `o`, and a change made outside sap is read when the list is next read.
- **Loading** (`⏎` `a` `A` `i`, as for any playlist) works the tracks out from the library as it
  is then. Each line adds the tracks it matches, in the order `a` on *All artists* adds them under
  that filter (album year → album → disc → track number), and a track an earlier line added isn't
  added again. A line matches what the Library shows: preferred copies, or every copy with
  `library.duplicates = "all"`. The queue gets tracks, not filters, so what's queued doesn't
  change with the library; loading the playlist again picks up what's new. Loading is undoable in
  the Queue, as for any playlist.
- **A line that doesn't parse** (written by hand, or by a later sap with a field this one doesn't
  know) is skipped, and a toast says so: *Seventies Rock: line 4 skipped: unknown field 'yeer'*.
  The other lines still load. A playlist that matches nothing queues nothing and says so.
- **In the list**, a filter playlist's second line counts its filters and the tracks it would
  queue now, with their length: *4 filters · 1,242 tracks · 76h 10m · modified yesterday*. The
  counts are worked out again when the library or the file changes.
- **The preview** numbers the filters, each with how many tracks it adds after the lines above it
  (`+0`: everything it matches is already in). A line that doesn't parse is marked `!` after
  its number, as a missing track is, and dimmed; with the preview focused and the cursor on
  it, its error shows at the foot of the pane, as in the filter bar. `⏎` in the preview loads the playlist and plays from that line's first
  track (or the first after it, when the line adds none). `e` edits the line in the Library
  (below), and `d` deletes it (*Deleting a line*, above).

```
 sap   1 Library   2 Queue  [3 Playlists]  4 Sources
┏ Playlists ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓┌ Seventies Rock ──────────────────────────┐
┃ Late Night Ambient                               ┃│ 1  genre=rock year=1970..1979     +1,204 │
┃     24 tracks · 1h 42m · modified 3 days ago     ┃│ 2  artist=="Pink Floyd"              +38 │
┃ Road Trip Classics                               ┃│ 3  album="dark side" -t=live          +0 │
┃     38 tracks · 2h 51m · modified yesterday      ┃│ 4  ! yeer>1970                           │
┃▌Seventies Rock                                   ┃│                                          │
┃▌    4 filters · 1,242 tracks · 76h 10m · modifi… ┃│                                          │
┃ ↗ summer-mix.m3u                                 ┃│                                          │
┃     ~/Downloads · 17 tracks (2 missing) · 1h 03m…┃│                                          │
┃                                                  ┃│                                          │
┃                                                  ┃│                                          │
┃                                                  ┃│                                          │
┃                                                  ┃│                                          │
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━ 3/4 ━┛└─────────────── 4 filters · 1,242 tracks ─┘
 ⏎ play  a append  A prepend  i play next  → preview  o open  n rename  d remove  ? help
```

- **Saving** (`w` in the Library's panes) saves the filter bar's filter, as typed, to a filter
  playlist (for `w` while editing a line, see *Editing a line*). The dialog is the queue's
  (§3.7) with the filter shown above the name, and it offers only filter playlists. A new one is
  saved in the playlist directory as `<name>.flt`, beside an M3U of the same name if there is
  one; a `.flt` by that name that's already there, listed or not, gets the question below
  instead of being written over.

  ```
  ┏ Save filter as playlist ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
  ┃ Filter  genre=rock year=1970..1979                         ┃
  ┃ Name ▏Seventies█                                           ┃
  ┃ ────────────────────────────────────────────────────────── ┃
  ┃▌+ New filter playlist "Seventies"                          ┃
  ┃  Seventies Rock              4 filters   (replace / append)┃
  ┃                                                            ┃
  ┃  ⏎ save   ↑↓ pick existing   Esc cancel                    ┃
  ┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
  ```

  Picking an existing one asks how to update it:

  ```
  ┏ Update "Seventies Rock"? ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
  ┃                                                            ┃
  ┃  r  Replace its 4 filters with this one                    ┃
  ┃  a  Append this filter as the 5th                          ┃
  ┃  Esc  Cancel                                               ┃
  ┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
  ```

  Appending a filter the playlist already has (the same text, spaces at the ends aside) changes
  nothing and says so. With no filter, or one that doesn't parse, `w` opens nothing and a toast
  says why. In the filter bar `w` is typing, so leave it first (`⏎`).
- **Editing a line** (`e` in the preview) opens the Library with the line in the filter bar,
  applied, and the bar focused with the cursor at the end of the line, ready to change it; the
  panes show what it matches as you type. Until it's saved
  or you stop, the Library is *editing* that line, and says so wherever you look:

  - The bar's prompt reads `Editing` instead of `Filter`, in the accent, and the right of its row
    names the line in place of the totals:

    ```
     sap  [1 Library]  2 Queue   3 Playlists   4 Sources
     Editing ▏genre=rock year=1970..1979                               line 1 of 4 · Seventies Rock 
    ```

  - The help bar starts with what ends it:

    ```
     w save line  Esc stop editing  ⏎ play  a append  A prepend  i play next  Tab filter  ? help
    ```

  - `w` opens the save dialog with a first row, picked already, that saves over the line; the
    rest is the usual dialog, so the edit can go to a new playlist or another one instead:

    ```
    ┏ Save filter as playlist ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
    ┃ Filter  genre=rock year=1970..1989                         ┃
    ┃ Name ▏█                                                    ┃
    ┃ ────────────────────────────────────────────────────────── ┃
    ┃▌↺ Save over line 1 of "Seventies Rock"                     ┃
    ┃  Seventies Rock              4 filters   (replace / append)┃
    ┃                                                            ┃
    ┃  ⏎ save   ↑↓ pick   type a name for a new one   Esc cancel ┃
    ┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
    ```

  Saving over the line rewrites just that line of the file (its comments and the other lines
  stay as they were), ends the editing, and goes back to the playlist's preview with the cursor
  on the line, its count worked out again. It's written at once, since saving is what you
  asked for (any deletes held for the playlist go with it), and it doesn't ask: `u` in the
  preview puts the old line back (*Undoing line changes*, above). If the file has changed on
  disk and the line isn't what it was, nothing is written: a toast says so and the editing goes
  on, so the filter can still be saved somewhere else.

  `Esc` in the panes (with no quick-find to close) stops editing. When the filter isn't what the
  line holds, it asks first:

  ```
  ┏ Stop editing line 1 of "Seventies Rock"? ━━━━━━━━━━━━━━━━━━┓
  ┃                                                            ┃
  ┃  d  Discard the change; the filter stays in the bar        ┃
  ┃  Esc  Keep editing                                         ┃
  ┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
  ```

  Stopping leaves the filter in the bar as an ordinary filter. Switching modes, or going back to
  the Playlists view, keeps the editing for when you come back; quitting drops it. Only one line
  is edited at a time: `e` on another line asks the same question first, its `d` reading
  *Discard the change and edit line 3*.

### 3.9 Sources mode (`4`)

A source is anything that supplies tracks to the Library. In v1 the only kind is a **local
folder**, but the list, its keys and the data model are built to hold other kinds later (DLNA/UPnP
servers, internet services; see §4.10). Each source is a two-line entry:

- First line: its name (defaults to its location, which is shown dimmed after a custom name).
  Paths under the home directory are shown with `~`.
- Second line: its kind, then counts or live status. Counts that don't fit go, the artist and
  album counts first, then the size. A scan shows files read of how many with a bar (the app
  follows the service's scan events); a source queued for a scan says it's waiting; a missing
  source says what to do; a failed scan says so.

The tab bar's status shows a scan under way in every mode; otherwise, in Sources, the totals
(`6,787 tracks from 4 sources`, hidden copies counted once). `+ Add ~/Music` is offered only
while there are no sources and there's a system music folder.

The list order is the **source priority**. It breaks ties between equal-quality copies of a track
(§3.10).

```
 sap   1 Library   2 Queue   3 Playlists  [4 Sources]               6,787 tracks from 4 sources
┏ Sources ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
┃▌~/Music                                                                                      ┃
┃▌    Folder · 212 artists · 540 albums · 6,321 tracks · 182 GB · scanned 2 days ago           ┃
┃ NAS Classical   /mnt/nas/music/…/Deutsche Grammophon Complete Edition                        ┃
┃     Folder · ↻ scanning  1,840 / ~4,800 files  ━━━━━━━━━━················  38%               ┃
┃ Phone copies   ~/Phone/Music                                                                 ┃
┃     Folder · 1,204 tracks · 1,150 hidden as lower-quality copies · scanned today             ┃
┃ ~/Downloads/Bandcamp                                                                         ┃
┃     Folder · ! not found — r to retry, d to remove (412 tracks kept until removed)           ┃
┃ + Add source…                                                                                ┃
┃     Add a music folder                                                                       ┃
┃                                                                                              ┃
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━ 1/5 · listed in priority order ━┛
 ⏎ browse  a add  r rescan  R rescan all  x cancel scan  Alt↑↓ priority  d remove  ? help
```

First run, or after every directory has been removed:

```
┏ Sources ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
┃▌+ Add source…                                                                                ┃
┃▌    You have no sources yet. Press ⏎ to add a music folder.                                  ┃
┃ + Add ~/Music                                                                                ┃
┃     Detected your system music folder                                                        ┃
┃                                                                                              ┃
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
```

**Keys (Sources)**

| Key | Action |
|---|---|
| `↑` `↓` | Move (wraps) |
| `⏎` | On a source: open the Library filtered to it (`source="~/Music"`). On `+ Add source…`: add one. |
| `a` | Add a source. v1 goes straight to the file picker (directories only). When more kinds exist, a small menu asks for the kind first. |
| `d` / `Del` | Remove the source, after confirmation. Its tracks leave the Library, and alternates on other sources take their place. **Files are never touched.** |
| `r` | Rescan the highlighted source (incremental: only new or changed files are re-read) |
| `R` | Rescan all sources |
| `F` | Full rescan of the highlighted source (re-reads every tag; for after an external tag edit that kept mtimes) |
| `x` | Cancel the running scan |
| `Alt-↑` `Alt-↓` (also `K` `J`) | Move the source up / down in priority; the list and cursor move at once |
| `n` | Rename the source (display name only), in a prompt holding the name; an empty name goes back to the location |

Scan behavior (folder sources):

- Adding a folder recursively finds supported audio files. Files are probed by content, so a
  misnamed `.mp3` that is really AAC still works. The cursor goes to the new source, so `⏎`
  browses it.
- An incremental rescan compares the size and mtime of each file against the DB. New files are
  added, changed files are re-read, vanished files are removed.
- A folder nested inside an existing folder source is refused ("already covered by ~/Music").
  Adding a parent of existing folder sources offers to merge them into it. Folders are compared
  after resolving symlinks, so an alias of a source is caught; a source that's unreachable right
  now is compared by its stored path, resolved as far as it exists.
- Merging moves the nested sources' tracks to the parent without re-reading them (a track's path
  doesn't depend on its source), removes the nested sources, and gives the parent the best
  priority among them. The parent's scan then reads only the files outside them. Sources asks
  first (*Merge sources?*, `y merge`), then adds it again with `merge`.
- A folder that's refused for another reason (already a source, inside one, not a folder) says
  why at the foot of the Sources pane until the next key.
- If a source is unreachable (an unmounted NAS, say), its tracks are **kept** and marked as not
  found. They're removed only when you remove the source or a rescan succeeds. A transient
  unmount shouldn't wipe your library. A source that suddenly lists no files while it has tracks
  counts as unreachable too, since an unmounted share usually leaves an empty directory behind.
- Files under a directory the scan couldn't read this time keep their rows; they aren't treated as
  deleted.
- When a file in a directory changes, the directory's other tracks are re-resolved from the
  library (their album artist can change) without reading their files again.

```
┏ Remove source? ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
┃                                                            ┃
┃  Remove ~/Downloads/Bandcamp (412 tracks) from sources?    ┃
┃  Its tracks leave the library; copies on other sources     ┃
┃  take their place. Files on disk are not touched.          ┃
┃                                                            ┃
┃                 y remove      n / Esc cancel               ┃
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
```

### 3.9a Settings mode (`5`)

Settings edits the config keys people change most, those that change how sap looks and behaves,
without opening `config.toml`. It's the fifth tab, after Sources. The rest of the file (paths,
artwork file names, the cache size, `[keys]`) stays for hand-editing, and the footer says so on
the last row.

**What it offers.** One list, in groups. *Applies* says when a change takes effect: **now** means
the running sap changes at once, so a look can be tried before it's kept; **next start** means
the row is marked `↻` and its description says so.

| Group | Setting | Key | Values | Applies |
|---|---|---|---|---|
| Appearance | Theme | `ui.theme` | the built-ins, then the themes directory's files | now |
| | Icons | `ui.icons` | unicode, ascii, nerd | now |
| | Artwork | `ui.artwork` | auto, kitty, sixel, iterm2, blocks, off | now |
| | Progress bars | `ui.progress_style` | dots, line, blocks, ascii | now |
| | Borders | `ui.borders` | full, minimal | now |
| | Key bindings | `ui.keymap` | default, vim | now |
| | Mouse | `ui.mouse` | on, off | now |
| Player | Layout | `player.layout` | last, compact, expanded | now |
| | Time after the bar | `player.time_right` | total, remaining | now |
| Inline player | Start in | `ui.start` | last, full screen, inline | next start |
| | Help bar | `ui.inline_help` | on, off | now |
| | On quitting | `ui.inline_exit` | clear, keep | now |
| | Theme | `ui.inline_theme` | same, then the themes | now |
| Playback | Output device | `playback.device` | default, then the backend's devices | now |
| | Gapless | `playback.gapless` | on, off | now (from the next track) |
| | ReplayGain | `playback.replaygain` | off, track, album | now |
| | Seek step | `playback.seek_small` | a duration | now |
| | Long seek step | `playback.seek_large` | a duration | now |
| | Resume at start | `playback.resume` | paused, playing, none | next start |
| | Media keys (MPRIS) | `ui.media_controls` | on, off | now |
| Library | ⏎ in the Library | `library.enter` | replace, append, next | now |
| | Duplicate tracks | `library.duplicates` | best, all | now |
| | Artists pane | `library.artists` | last, album, track | now |
| | Show editions | `library.show_editions` | off (only to tell albums apart), on | now |
| | Prefer embedded art | `library.prefer_embedded_art` | off, on | the next rescan |
| | Track command | `library.track_command` | a command (§3.6b), empty for none | now |
| | Album command | `library.album_command` | a command (§3.6b), empty for none | now |
| Playlists | Saved paths | `playlists.paths` | relative, absolute | now (the next save) |
| | Play the best copy | `playlists.upgrade` | on, off | now |

Left to the file: `playback.backend` (a restart's worth of change, and rarely wanted),
`library.db_path`, `playlists.dir`, `library.ignore_articles`, `cover_names`, `artist_images`,
`art_cache_size` and `[keys]`.

```
 sap   1 Library   2 Queue   3 Playlists   4 Sources  [5 Settings]                    2 unsaved
┏ Settings ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
┃ Appearance                                                                                   ┃
┃▌ Theme                    ‹ nord ›                                                      ●    ┃
┃  Icons                      unicode            ▶ ⏸ ■ ⇄                                       ┃
┃  Artwork                    auto               kitty here                                    ┃
┃  Progress bars              line               ━━━━━━━━━━━━━━━━━━━──────────                 ┃
┃  Borders                    full                                                             ┃
┃  Key bindings               vim                j k gg G in every list                   ●    ┃
┃  Mouse                      on                                                               ┃
┃ Player                                                                                       ┃
┃  Layout                     last               compact now                                   ┃
┃  Time after the bar         total              4:36                                          ┃
┃ Inline player                                                                                ┃
┃  Start in                   last                                                        ↻    ┃
┃  Help bar                   on                                                               ┃
┣━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┫
┃ The color theme: a built-in, or a file in ~/.config/sap/themes. ←→ tries each, ⏎ lists them. ┃
┃ ui.theme · default "default" · was "default" · applies now                                   ┃
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━ 1/24 · ~/.config/sap/config.toml ━┛
 ←→ change  ⏎ choose  r default  u undo  / find  ? help
```

**The list.**

- A group's name is a heading row the cursor skips (`settings.group`). Each setting is one row:
  its label, its value, a sample where one helps (the icons, a short bar in the progress style,
  what `auto` artwork chose here, what a key preset adds, the time on the right, what ReplayGain
  does to the playing track: *this track: −6.5 dB (album)*, *this track: no ReplayGain tags*),
  and at the right
  edge `●` for a change not written yet, or `↻` for one that waits for the next start.
- The cursor's row shows its value between `‹ ›` (`< >` with `ascii` icons), the keys that change
  it. A value a command-line option overrides for this run says so after it (*--theme dusk this
  run*); so does a theme `NO_COLOR` holds at `mono` (*mono while NO_COLOR is set*).
- **The footer**, two rows under a rule at the bottom of the pane, describes the cursor's setting:
  what it does (the config file's comment for the key, up to a bare `#` line: what follows is
  detail only the file shows, and a test holds each to 120 characters), then its key, its default, its value in
  the file when it's changed, and when it applies. A change that can't be made (a theme file that doesn't parse, a device that won't open) is undone, and a toast says why. With `ui.borders = "minimal"` the rule is a dim line of `─`.
- The bottom border has the cursor's place and the file the settings are written to (the
  `-c` file when there is one). The tab bar's status says how many changes are waiting.
- Below 60 columns the samples go and the footer is one row, the description only.

**Widgets.** Three kinds of value, each with the same keys:

- **A choice** (every enum, and each on/off): `→` and `←` step through the values in the table's
  order, wrapping. `⏎` on an on/off flips it; on any other choice it opens a **chooser**, an
  overlay listing the values (the theme's with where each comes from, the device's with the
  backend's names), the current one under the cursor. Moving in the chooser applies each value
  as the cursor reaches it, so the screen behind it shows the theme, artwork or layout; `⏎` keeps
  the one under the cursor and `Esc` puts back the value from before it opened.

  ```
  ┏ Theme ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
  ┃▌nord                                 ┃
  ┃ default                              ┃
  ┃ mono                                 ┃
  ┃ catppuccin-mocha                     ┃
  ┃ gruvbox-dark                         ┃
  ┃ solarized-light                      ┃
  ┃ dusk             ~/.config/sap/themes┃
  ┃                                      ┃
  ┃       ⏎ keep      Esc cancel         ┃
  ┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
  ```

- **A text** (the track and album commands): `⏎` opens a prompt (§3.12) holding it; `→` and
  `←` do nothing. The row shows it cut to fit, or a dim `none`. The prompt shows an example and
  the variables (§3.6b) under the field, wrapped; the footer leaves them out.
- **A duration** (the seek steps): `→` and `←` step through 5s, 10s, 15s, 30s, 1m, 2m, 5m (from a
  value between two, to the next one), stopping at either end. `⏎` opens a prompt (§3.12) holding the value, to type any
  duration the config file takes (`1m 30s`); one that doesn't parse says why under the field and
  isn't taken.
- **The output device**, a choice whose values are `default`, then the backend's devices, read
  the first time Settings is shown. Each is named as `playback.device` would name it: by its
  description, unless two share one or the file names it by its id; the system's default says
  so. A device in the file that isn't there now is listed with *not found*.

**Keys (Settings)**

| Key | Action |
|---|---|
| `↑` `↓` `Home` `End` `PgUp` `PgDn` | Move, skipping group headings (wraps) |
| `→` / `←` | The next / previous value, applied at once |
| `⏎` | Flip an on/off; open the chooser for a choice; type a duration |
| `r` | Back to the default |
| `u` | Undo the last change made here (as far back as 50 this session), applied at once |
| `/` | Quick-find over the labels, keys and values |

A click selects a row, a double click is `⏎`, and the wheel scrolls. Global keys work as
everywhere (`Space` still plays and pauses, so no setting uses it).

**Changes are held, then written** (as a playlist's line changes are, §3.8):

- A change applies at once and is held. Changing a setting back to its value in the file leaves
  nothing to write.
- What's held is written when you **leave Settings**: another mode (`1`–`4`, or `⏎` on a source
  that opens the Library), `Ctrl-F` to inline, quitting, `SIGTERM`/`SIGHUP` and `Ctrl-Z`. The help
  overlay, the error view and the chooser are over Settings, not away from it. A toast says what
  was written: *Saved 2 settings to ~/.config/sap/config.toml*.
- **The file keeps its comments.** It's read again when the changes are written, and only the
  changed keys' values are replaced, in place; a key the file doesn't have is added at the end
  of its table (the table added if need be). Everything else, hand edits made since sap started
  included, stays as it is. A file that's gone is written again from the commented defaults
  first. It's written through a temporary file renamed over it, like a playlist.
- A file that no longer parses isn't written: *Couldn't save settings: config.toml line 12:
  expected `=`; they're kept until you leave Settings again*. The changes stay held and applied.
- Values are written as the file spells them: `"10s"`, `"1m 30s"`, `"vim"`, `true`.
- `u` goes on undoing after a write, as in a playlist's preview; what it puts back is held and
  written the next time you leave.

**How changes meet the rest of sap.**

- *Preferences.* `player.layout` and `library.artists` take `last` (§3.17), and their samples say
  what's in effect now (*compact now*). Choosing `compact` or `expanded` switches at once, as
  `Ctrl-P` would, and pins it for later runs; choosing `last` changes nothing on screen and lets
  `Ctrl-P` stick again. `Ctrl-P` and `t` never change the file.
- *Command-line overrides* (`--theme`, `--no-art`, `-f`/`-i`) last only for their run. Changing
  the setting here takes over from the option for the rest of the run, and is written. `--theme`
  is both themes' for the run, and each theme setting takes over its own.
- *Key bindings.* Switching the preset rebuilds the keymap at once, with `[keys]` on top; the
  help bar and the help overlay follow. The arrows work in both presets, so Settings stays
  usable.
- *Themes.* Moving through themes loads each (a user theme from its file, as `Ctrl-L` does). With
  `NO_COLOR` set, a theme is written but `mono` stays on screen. The inline player's theme is
  only seen inline, since Settings is full screen.
- *Artwork.* A change configures the artwork cache as at startup, from the startup probe (probing
  again would race the keys being read), after deleting kitty images from the screen, and redraws.
  The sample says what's drawn here (*kitty here*), so `auto`'s choice shows.
- *Mouse and media keys.* Mouse capture is turned on or off in the terminal session at once;
  MPRIS is started or stopped.
- *The output device.* A device is opened with `PlayerCommand::SetDevice`, playback carrying on;
  one that won't open keeps the old device and says why.
- Inline, there's no Settings: `5` goes full screen, as `1`–`4` do.

### 3.10 Duplicate tracks

The same track often exists more than once: a FLAC archive on a NAS and an MP3 copy for a phone,
or the same album bought twice. sap lists each such track **once in the Library, as its
best-quality copy**. The other copies stay in the database as hidden *alternates*. This applies
across sources and within a single source, since the problem is the same either way.

**When two files count as the same track**

A duplicate is the same track of the same album in another file, such as a lower-quality encoding
or a second folder of the album in another format. Anything else that shares a song is shown
beside it: a remaster, a compilation or best-of, a bonus or live version.

1. All of the following must match after normalization:
   - artist (album artist, falling back to track artist)
   - album title and edition (§3.6, *Editions*; no edition is one of them), so a remaster sits
     beside its original, not in place of it
   - track title
   - disc number and track number, when both files have them
   - duration, within 2 seconds. This keeps apart tracks that share a title but aren't the same
     recording, such as a bonus live version tagged onto the same album.
2. If both files have a MusicBrainz recording ID, the IDs must also be equal. A recording ID only
   tells copies apart, never joins them: a compilation reuses the album's recording IDs, so
   *Tommy the Cat* on *They Can't All Be Zingers* has the same ID as on *Sailing the Seas of
   Cheese*, and both are shown.
3. Files missing artist, album or title are never treated as duplicates. sap doesn't guess from
   file names.

Normalization means Unicode NFKC, case folding, trimmed and collapsed whitespace, and typographic
quotes and dashes folded to ASCII. So `Don’t Stop` and `don't  stop` match.

**Quality ranking.** Copies are compared step by step. The first step that tells them apart picks
the winner.

| Step | Rule |
|---|---|
| 1 | **Lossless beats lossy.** FLAC, ALAC, WAV and AIFF beat MP3, AAC, Vorbis and Opus. |
| 2a | Lossless vs lossless: **higher bit depth**, then **higher sample rate**. |
| 2b | Lossy vs lossy: **higher effective bitrate** (average bitrate × codec factor, see below). Differences under 10 % count as a tie, so VBR noise such as 245 vs 251 kbps doesn't decide. |
| 3 | **Codec preference:** FLAC > ALAC > AIFF > WAV (tag support and size), and Opus > AAC > Vorbis > MP3. |
| 4 | **Source priority**, the order of the Sources list. You control this. |
| 5 | **More complete tags**: count of filled core fields, plus available artwork. |
| 6 | Path, alphabetically, so the result is deterministic. |

Quality always ranks above source priority, so a FLAC on a slow NAS beats an MP3 on local disk.
When network sources arrive, speed and availability may matter more than format. A per-source
"always prefer" override is the likely addition then (§4.10).

Codec factors express how much more efficient a codec is than MP3 at the same bitrate. They're
conservative, based on public listening tests, and kept as constants in one place
(`sap-core::dedup`):

| Codec | Factor | Example: equivalent MP3 bitrate |
|---|---|---|
| MP3 | 1.0 | 320 kbps → 320 |
| AAC-LC | 1.3 | 256 kbps → 333 |
| Vorbis | 1.3 | 192 kbps → 250 |
| Opus | 1.6 | 128 kbps → 205 |

Worked examples:

| Copy A | Copy B | Library shows | Deciding step |
|---|---|---|---|
| FLAC 16/44.1 | MP3 CBR 320 | FLAC | 1: lossless |
| FLAC 24/96 | FLAC 16/44.1 | FLAC 24/96 | 2a: bit depth |
| AAC 256 (≈333) | MP3 CBR 320 | AAC | 2b ties (within 10 %), 3: AAC preferred |
| Opus 96 (≈154) | MP3 VBR ~245 | MP3 | 2b: 245 > 154 |
| MP3 320 on *~/Music* | MP3 320 on *NAS* | ~/Music copy | 4: ~/Music is higher in Sources |

**Behavior**

- **Continuous.** After each scan batch, sap re-ranks every affected group of copies.
  - *Adding a better source* upgrades tracks in place: the Library entry keeps its position and
    selection, and only its format changes.
  - *Removing a source, or a file disappearing*, promotes the next-best alternate immediately, with
    no rescan. This is why alternates are kept rather than skipped at import time.
- **Albums merge across sources.** An album that exists on two sources appears once. If the better
  source is missing some tracks, those come from the other copy, so the album is complete even if
  it mixes formats.
- **What plays:**
  - Playing from the Library always queues the preferred copy.
  - A playlist entry whose file is an alternate, or missing but known to the DB, plays the
    preferred copy instead (`playlists.upgrade = true`, the default).
  - Saving a playlist writes the files actually queued.
- **Visibility:**
  - Each Sources row shows how many of its tracks are hidden as lower-quality copies.
  - The two- and three-line track styles in the Library show a dim `+1 copy`.
  - `library.duplicates = "all"` turns merging off, so every file is listed with its format.
- **Known limitation:** a lossy file transcoded to FLAC ranks as lossless. Detecting that needs
  spectral analysis, which is out of scope for v1. A "suspicious transcode" check is a possible
  future addition.

### 3.11 File picker

The picker opens only from Sources (*add source*) and Playlists (*open playlist*). It takes over
the manager area, and the tab bar shows a breadcrumb. Whoever opens it passes a **filter** and a
**purpose**:

| Opened from | Filter | `⏎` selects | Starts in |
|---|---|---|---|
| Sources → Add | directories only | the highlighted directory, or `./` for the current one | system music folder or `$HOME` |
| Playlists → Open | directories + `*.m3u`, `*.m3u8`, `*.flt` | the highlighted file (`⏎` on a directory enters it), or `./` for every playlist in the current one and below | last-used directory |

```
 sap   4 Sources › Add source
┏ ~/Music ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
┃▌./           use this directory                                                              ┃
┃ ../                                                                                          ┃
┃ Ambient/                                                                                     ┃
┃ Classical/                                                                                   ┃
┃ Jazz/                                                                                        ┃
┃ Pink Floyd/                                                                                  ┃
┃ Rock/                                                                                        ┃
┃ Soundtracks/                                                                                 ┃
┃                                                                                              ┃
┃                                                                                              ┃
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━ directories only ━┛
 ↑↓ move  → open  ← parent  ⏎ select  ~ home  g go to path  / find  H hidden  Esc cancel
```

```
┏ ~/Downloads ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
┃ ./           add every playlist in it                                                        ┃
┃ ../                                                                                          ┃
┃ Archive/                                                                                     ┃
┃▌Road Trip Classics.m3u8                                                                      ┃
┃ summer-mix.m3u                                                                               ┃
┃ workout.m3u                                                                                  ┃
┃                                                                                              ┃
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━ *.m3u, *.m3u8 ━┛
```

**Keys (File picker)**

| Key | Action |
|---|---|
| `↑` `↓` | Move (wraps) |
| `→` | Enter the highlighted directory |
| `←` / `Backspace` | Go to the parent directory (the cursor lands on the directory you came from) |
| `⏎` | Select (see table above) and return to the mode that opened the picker |
| `Esc` | Cancel and return |
| `~` | Go to the home directory |
| `g` | Type a path, with `Tab` completion (below) |
| `/` | Quick-find |
| `H` | Show / hide hidden files |

Directories come first, then (opening a playlist) the playlist files, each sorted naturally;
links are followed, and other files aren't listed. The cursor starts on `./` adding a source,
and on the first entry after `../` opening a playlist, so a reflexive `⏎` doesn't add a whole
folder of playlists. `⏎` on `../` goes up, as `→` does. A directory that can't be read keeps `./` and `../`
and says why below them. While the picker is open the tab bar shows only the breadcrumb; other
modes can still be shown, and the picker is there again on coming back. *Open playlist* starts
where the picker was last left, for the session (saved with it, §3.14).

**Type a path** (`g`) opens a `Go to` row at the top of the pane holding the directory shown
(`~/Music/`). `~` is the home directory and a relative path is from the directory shown. `Tab`
completes the last part from the directories (and, opening a playlist, the playlist files) in
the part before it: one match whole, a directory with its `/`; several as far as they agree,
saying how many; none says so. Hidden entries complete when the part starts with `.`. `⏎` goes
to a directory, or to a file's directory with the cursor on it; a path that isn't there stays in
the prompt, saying so. `Esc` closes the prompt. Its keys are the `path_prompt` context.

Quick-find matches the entries' names; `./` and `../` never match. Going to another directory
ends it. While typing the query, `←` `→` keep the narrowing and go up or in, as `⏎` then the
arrow would; `Backspace` still deletes in the query.

### 3.12 Dialogs and overlays

Dialogs are centered modals drawn over the manager area, with the help bar showing their keys.
They never cover the player. They keep their borders with `ui.borders = "minimal"`, as do menus
and the help overlay.

**Overwriting.** sap never deletes files: not audio files, not playlists. It writes over two
kinds of file. A playlist, when the save dialog replaces one (§3.7): it asks first, saying how
many tracks the playlist has and how many will replace them. And an audio file whose tags you
save (§3.6a): in place when the new tag fits where the old one was, otherwise through a copy
renamed over it (§4.11).

**Help overlay** (`?`). Lists every binding for what has focus, then its parents' (the mode, every
list) up to the global ones. Typing narrows it: every word must be in a row's keys or what it
does. `↑↓` choose, wrapping around, and `⏎` closes it and runs the highlighted command as if its
key were pressed, so it doubles as a command palette. Global chords still work while it's open.
From inline mode `?` switches to full screen to show it. Under a rule on its last row: sap's
version (`Cargo.toml`'s), then, when built from a checkout, the commit in parentheses, `-dirty`
when there were changes not committed; and the copyright. `sap --version` prints the same
version.

```
┏ Keys · Queue ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
┃ Search ▏sel█                                         4 matches ┃
┃ ────────────────────────────────────────────────────────────── ┃
┃  Queue                                                         ┃
┃▌   ^↑ ^↓        Extend selection up / down                     ┃
┃    Ctrl-A       Select all                                     ┃
┃    Esc          Clear selection                                ┃
┃    s            Sort selection (or whole queue if none)        ┃
┃                                                                ┃
┃  ↑↓ choose   ⏎ run   Esc close                                 ┃
┃ ────────────────────────────────────────────────────────────── ┃
┃  sap 0.1.0 (1a2b3c4) · Copyright © 2026 Scott Shumate          ┃
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
```

**Prompt dialog** (rename): the same box with a labelled field and a hint under it.

```
┏ Rename source ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
┃                                                            ┃
┃  Name ▏NAS Classical                                       ┃
┃  An empty name goes back to the location.                  ┃
┃                                                            ┃
┃                  ⏎ rename      Esc cancel                  ┃
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
```

**Error view** (`!`). Every error reported this session (the newest 100), newest first and in
full: a toast gives an error four seconds and one line. Each shows how long ago it was, with the
message wrapped under it. `↑↓` scroll, `Esc` or `!` closes it, and global keys keep working
under it. From inline mode `!` switches to full screen to show it.

```
┏ Errors · 2 ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┓
┃ just now                                                        ┃
┃   Couldn't play Black Dog — skipped (unsupported codec)         ┃
┃                                                                 ┃
┃ 5 minutes ago                                                   ┃
┃   The scan of NAS stopped: /mnt/nas has no audio files now, so  ┃
┃   its 4102 tracks were kept (is it mounted?)                    ┃
┃                                                                 ┃
┃ ↑↓ scroll   Esc close                                           ┃
┗━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━┛
```

**Other overlays:** the picker's go-to-path row (§3.11).

### 3.13 Responsive layout rules

| Condition | Behavior |
|---|---|
| Height < manager minimum (6) + player + help + tab | Expanded player drops to compact. If still too small, the manager and tab bar are hidden and the screen looks like inline mode: the player above the help bar, which shows global keys, and only global keys work. |
| Width < 60 | Expanded player drops to compact, full screen and inline (the inline viewport shrinks with it). Library shows one pane with a breadcrumb. Queue shows Title + Time. Help bar shows the top 3 items + `?`. |
| Width < 40 | Artwork column hidden |
| Width < 30 | Help bar hidden (inline, the viewport shrinks by its row) |
| 3-line list entries in a pane narrower than 20 columns | That pane falls back to 1-line style for now (the saved preference doesn't change) |
| Terminal without graphics support | `blocks` artwork on a true-color terminal, else none. `NO_COLOR` or the `mono` theme shows no artwork. |

### 3.14 Themes

Themes are TOML files. A theme defines a **palette** (named colors) and **styles** keyed by
semantic element. Built-in themes are compiled in. User themes go in `~/.config/sap/themes/` and
can `extends` a built-in to override only a few keys.

```toml
# ~/.config/sap/themes/dusk.toml
name    = "dusk"
extends = "default"

[palette]
bg     = "#1e1e2e"     # hex, 0-255 index, or ANSI name ("blue", "bright-black")
fg     = "#cdd6f4"
accent = "#89b4fa"
dim    = "#6c7086"
warn   = "#f9e2af"
error  = "#f38ba8"

[styles]
"player.title"         = { fg = "accent", bold = true }
"player.artist"        = { fg = "fg", bold = true }
"player.label"         = { fg = "dim" }
"list.secondary"       = { fg = "dim" }              # 2nd/3rd lines of entries
"list.selected"        = { fg = "bg", bg = "accent" }
"list.selected.blur"   = { fg = "accent", reverse = false }
"list.playing"         = { fg = "accent", bold = true }
"list.match"           = { fg = "warn", underline = true }   # quick-find highlights
"list.heading"         = { fg = "accent", bold = true }      # a disc's heading in Tracks
"pane.query"           = { fg = "warn", bold = true }        # quick-find's query in the border
"progress.filled"      = { fg = "accent" }
"progress.knob"        = { fg = "fg", bold = true }
"progress.knob.paused" = { fg = "warn", bold = true }
"progress.empty"       = { fg = "dim" }
"border.focused"       = { fg = "accent" }
"help.key"             = { fg = "accent", bold = true }
```

Built-ins:

- `default`: ANSI colors only, so it inherits the terminal's own palette and always looks native.
- `mono`: bold, dim and reverse only.
- Dark: `catppuccin-mocha`, `dracula`, `everforest-dark`, `gruvbox-dark`, `nord`, `solarized-dark`,
  `tokyo-night`.
- Light: `catppuccin-latte`, `github-light`, `solarized-light`.
- Each of these ten is its palette's eight colors (`bg`, `fg`, `accent`, `dim`, `surface`,
  `panel`, `warn`, `error`) on one table of styles, and lays its background under the whole
  screen. In full screen the tab bar and the help bar are on `surface` (the `bar` style) and the
  player on `panel` (`player.panel`), a quieter shade: the palette's own darker background where
  it has one (Catppuccin's mantle), else `bg` darkened by hand. Toasts take the accent color
  with no background of their own, so they read on the bar.

How `extends` merges: palette entries override the parent's by name, so the parent's styles
that use `accent` take the new `accent`, and a style replaces the parent's style for that key
entirely. In a style, `true` adds an attribute and `false` takes it off whatever the style is
drawn over (`reverse = false` above). Give `list.selected` colors rather than `reverse`:
terminals brighten bold text and darken dim text before reversing it, each in its own way, so a
reversed row's bold or dim words show on another shade of the background. Under a reversed
selection (`mono`'s, which has no colors) a row's dim lines are drawn at full intensity. A style a
theme doesn't set is plain, so the built-ins set
every one. A theme is found by name in the themes directory first, then among the built-ins; a
user theme that `extends` its own name gets the built-in. Colors may also be `default`, the
terminal's own.

The `text` style is laid under everything before it's drawn, so a theme that gives it a background
has the whole screen in it (inline, the player's rows), and every other style draws over it,
keeping it unless the style sets its own; `default` and `mono` set none and show the terminal's.
In full screen, `bar` and `player.panel` are laid over it on their rows the same way, and what's
drawn there keeps them. Inline, the player and its help bar stay on `text`'s background.

The inline player can have a theme of its own, `ui.inline_theme`: `same` (the default) uses the
full screen's, anything else names a theme. A themes-directory file named `same.toml` can still be
the full screen's theme, but not the inline player's. Each frame is drawn in the theme of the
display mode it's in, and the artwork's text art follows that theme too (blocks, or none under
`mono`), changing as the mode does. `--theme` sets both for the run.

`NO_COLOR` (set and not empty) forces `mono`. `Ctrl-L` reloads the theme file, so you can edit a
theme while sap is running.

### 3.15 Configuration

`~/.config/sap/config.toml` is created on first run, fully commented, with every default spelled
out. Every key is optional. The Settings mode (§3.9a) edits the common keys from inside sap,
keeping the file's comments and layout. Highlights:

```toml
[ui]
theme          = "default"
start          = "last"          # last | fullscreen | inline
artwork        = "auto"          # auto | kitty | sixel | iterm2 | blocks | off
icons          = "unicode"       # unicode | ascii | nerd
keymap         = "default"       # default | vim
mouse          = true            # full screen only
media_controls = true            # MPRIS: the media keys, playerctl, desktop widgets
inline_exit    = "clear"         # clear | keep
borders        = "full"          # full | minimal — minimal keeps borders only on floating windows
inline_help    = true            # false: the inline player without its help bar
inline_theme   = "same"          # same: the full screen's theme, else a theme name
progress_style = "dots"          # dots | line | blocks | ascii — applies to every progress bar

[player]
layout     = "last"              # last | compact | expanded — last: as Ctrl-P left it
time_right = "total"             # total | remaining

[playback]
backend    = "auto"              # auto | pipewire | pulseaudio | alsa | jack (+ coreaudio / wasapi)
device     = "default"
seek_small = "10s"
seek_large = "60s"
gapless    = true
replaygain = "off"               # off | track | album
resume     = "paused"            # paused | playing | none — restore last position on start

[library]
db_path       = ""               # empty = platform data dir
enter         = "replace"        # replace | append | next — ⏎ in the Library
duplicates    = "best"           # best | all — show only the best copy of duplicate tracks
artists       = "last"           # last | album | track — what the Artists pane lists; last: as t left it
show_editions = false            # every album's edition after its title; false: only to tell same-titled albums apart
ignore_articles = ["The"]        # skipped when sorting names that have no sort tag
cover_names   = ["cover", "folder", "front", "album", "albumart"]
artist_images = ["artist"]
prefer_embedded_art = false
art_cache_size = "200 MB"        # thumbnail cache limit; least recently used evicted first
track_command = ""               # run by Ctrl-T on a track, with sh -c; empty: none (§3.6b)
album_command = ""               # run by Ctrl-T once per directory of an album; "$@" its files

[playlists]
dir        = ""                  # empty = <system music folder>/Playlists
paths      = "relative"          # relative | absolute
upgrade    = true                # play the preferred copy when an entry is an alternate

[keys]                           # overrides: action = key or [keys]
"queue.move_up"   = ["alt-up", "K"]
"global.next"     = [".", ">", "n"]
```

`[keys]` names are `context.action`: a context (`global`, `list`, `library`, `library.artists`,
`queue`, `playlists`, `sources`, `picker`, `filter`, `confirm`, `sort`, …) and an action
(`next`, `move_up`, `append`, …). The keys replace that action's keys in that context; `[]`
unbinds it. Keys are written `ctrl-r`, `alt-up`, `shift-tab`, `K`, `space`, `f5`, or a sequence
such as `g g`. A key taken from another action in the same context leaves it. sap warns about
unknown names and keys, printable keys bound in a text field, and keys a narrower context binds to
something else (so `n` for `next` doesn't work in Sources, where it renames).

The `vim` preset adds `j` `k` (down, up), `g g` `G` (first, last), `Ctrl-D` `Ctrl-U` (page) to
every list, `h` `l` to move between panes and folders, and moves the file picker's "type a path"
from `g` to `:`. The arrows keep working.

**ReplayGain** (`playback.replaygain`) uses the tags a ReplayGain tool wrote (rsgain, loudgain,
beets, foobar2000): the track's or the album's gain, and its peak. sap measures nothing; an
untagged file plays as it is.

- **Gain:** `track` takes the track's gain, else the album's; `album` the album's, else the
  track's. The gain in dB becomes a linear factor, applied to the track's samples as they're
  decoded, so gapless transitions stay seamless.
- **Clipping:** the factor is capped at 1 / the peak that goes with the gain used, so the loudest
  sample stays at or under full scale. Without a peak (Opus files tagged with `R128_*_GAIN`,
  some taggers), a cut applies in full and a boost is capped at 0 dB.
- **Changing it** in Settings applies at once: the playing track's level
  moves within the audio already decoded (about 0.2 s), ramped so it doesn't click, and the
  next track takes its new gain from its start (`PlayerCommand::SetGain` for each).

### 3.16 Command line

```
sap [OPTIONS] [ITEM]...          Play files, folders and playlists (inline by default).
                                 "-" reads paths from stdin.

Options:
  -p, --playlist <NAME>             Play the playlist listed as NAME (repeatable)
  -s, --sort <KEY>                  Sort the queue once it's loaded: artist, album, title, track,
                                    year or genre (KEY:desc for high to low), or shuffle
  -f, --fullscreen / -i, --inline   Override the starting display mode
      --theme <NAME>                Override the theme for this run
      --no-art                      Disable artwork
  -c, --config <FILE>               Use an alternate config file
  -v, --verbose                     Increase log verbosity (to the log file)
```

**What an ITEM is.** Each is taken in turn, the first of these that fits:

1. **A folder:** every audio file under it, by extension, in natural order (`Disc 2` before
   `Disc 10`), hidden files and folders left out. Playlist files in it aren't played: a music
   folder's stray `.m3u` would queue its tracks a second time.
2. **A playlist file** (`.m3u`, `.m3u8` or `.flt`, in any case): the playlist's tracks
   (*A playlist's tracks*, below). It needn't be listed in the Playlists view, and it isn't
   added to the list.
3. **Any other file:** played as audio, whatever its extension (the decoder looks at its
   contents).
4. **Not a file or folder:** the name of a playlist in the Playlists view (*Playlist names*,
   below): `sap "Road Trip"`.
5. **None of these:** `sap: Rok: no such file, folder or playlist`.

ITEMs and `-p` names play in the order they're given, each one's tracks in its place:
`sap intro.flac -p Rock ~/Music/Rush outro.flac`. A track given twice is queued twice, as asked.

**Playlist names.** A path comes first, so `sap Rock` plays a folder called `Rock` in the current
folder if there is one; `-p Rock` (`--playlist`) takes only names, for when a path is in the way.

- A name matches a listed playlist's name as the Playlists view shows it, without its
  extension: exactly, else ignoring case and accents, as sap's searches do (`bjork` finds
  `Björk`). Only the list is read to find it, not the playlists' files.
- Two kinds can share a name (`Rock.m3u8` and `Rock.flt`), and a playlist opened from another
  folder can share one with the playlist directory's. A name that matches more than one is
  refused, naming them: *sap: Rock: 2 playlists are called that (~/Music/Playlists/Rock.m3u8,
  ~/Music/Playlists/Rock.flt); give the file, or the name with its extension*.
- A name with its extension picks that kind: `-p Rock.flt`, or `sap Rock.flt` when the current
  folder has no `Rock.flt`.

**A playlist's tracks** are what loading it in the Playlists view (`⏎`, §3.8) queues:

- **An M3U:** its entries in order, each the library's track when the library has the file (the
  preferred copy with `playlists.upgrade`, §3.10), else the file with its own tags. A relative
  entry is relative to the playlist's folder. A file that's gone stays in, and the queue marks it
  missing when it's played (A19). A stream can't be played and is left out: *sap: Road Trip: 1
  stream left out*.
- **A filter playlist:** what each line matches in the library now, each track once, following
  `library.duplicates`. A line that doesn't parse is skipped: *sap: Seventies Rock: line 4
  skipped: unknown field 'yeer'*. One that matches nothing says so: *sap: Seventies Rock matches
  no tracks*.

**What goes wrong** is said as it is now: each problem on stderr, before the terminal is touched,
and the rest plays. Nothing at all to play is an error (`sap: nothing to play`, exit status 1).

**`-`** stands for the paths piped in, one a line, in its place among the others: `fd -e flac |
sap -`. They're read, and their files' tags, before the terminal is touched, so a bad path is
reported even without one; then the terminal (`/dev/tty`) takes stdin's place for keys. `-` with
nothing piped in is an error rather than a wait for typed paths. A line is a path only (a folder,
an audio file, or a playlist file by its extension), never a name, so a path in a list that's
mistyped or gone isn't looked up as a playlist.

**`--sort KEY`** sorts the whole queue once everything is loaded, with the sort menu's keys
(§3.7): `artist`, `album`, `title`, `track` (disc and track number), `year` and `genre`, low to
high, or high to low as `KEY:desc` (`year:desc`); and `shuffle`. Case doesn't matter.

- It sorts as the menu does: the key, then the tiebreak chain (artist → year → album → disc →
  track), names skipping `library.ignore_articles`, missing values last. A shuffle takes a new
  seed each run.
- The sort is a queue edit of its own after the loading, so `u` in the Queue view puts the
  command line's order back. Playing starts at the top of the sorted queue.
- A key it doesn't know is an error before anything starts, listing the keys; so is
  `shuffle:desc`.
- It needs something to play: `sap --sort shuffle` on its own is refused (*--sort needs files,
  folders or playlists to play*) rather than sorting the queue `sap` restores, which comes back
  as it was left.

Everything an ITEM needs is read before the terminal is touched: the files' tags, the playlist
files, and the library, which names and filter playlists need (opened as at any start, so a first
run has an empty one and every name is unknown). Playlists given any of these ways count as
paths for what's restored and saved (§3.17).

There are no subcommands. Arguments are paths to play, so a word such as `sources` could be a
folder. Sources are managed only in the Sources view. (Headless `sap sources add/scan/list`
commands were built and dropped for this reason: the UI covers their uses.)

### 3.17 Persistence and startup

| Launch | Restores | Saves on exit |
|---|---|---|
| `sap` | Display mode, manager mode, pane styles, filter, selections, queue, position (paused, per `playback.resume`), volume, repeat | Everything |
| `sap ITEM…` (paths, playlists, `-p`) | Preferences only, plus the queue built from the ITEMs (sorted with `--sort`) | Preferences only (C6) |

State is also saved on `SIGTERM` and `SIGHUP` (closing the terminal window). Nothing is written
while sap runs, so a crash, `kill -9` or a power cut goes back to the state of the last exit.

Two preferences are also config keys, `player.layout` and `library.artists`, and each takes
`"last"` (the default), as `ui.start` does for the display mode:

| Value | At start | `Ctrl-P` / `t` |
|---|---|---|
| `"last"` | As you left it (compact, album artists on the very first run) | Changes it, and it sticks |
| `"compact"`, `"album"`, … | That, every time | Changes it for this run only |

The config is always right: a value other than `"last"` means the saved one isn't looked at.

### 3.18 MPRIS and media keys

sap registers as `org.mpris.MediaPlayer2.sap`. A second instance gets `…sap.instance<pid>`: zbus
asks for names allowing takeover, so sap checks whether the name has an owner first rather than
take it from the first sap.

- **Controls:** PlayPause, Play, Pause, Stop, Next, Previous, Seek (past the end is Next),
  SetPosition (only for the track still playing, inside it), Volume, LoopStatus (repeat: None,
  Playlist, Track), Raise (switch to full screen from inline), Quit. Each is the intent its key
  would be. OpenUri isn't offered (`SupportedUriSchemes` is empty): `sap path` plays a file.
- **Published:** title, artists, album, album artist, track and disc number, the genres (every
  one, as `xesam:genre`'s list), length,
  `xesam:url`, `artUrl` (`file://` to the cover's thumbnail in the cache directory, so embedded
  art has a file too; looked up on the MPRIS thread when the track changes), the playback status, the volume (0 while muted) and the loop status, so desktop
  widgets and `playerctl` show the current track. The track id names the queue entry. Stopped,
  the entry that plays next is shown. `Seeked` is sent whenever the position jumps, whether the
  seek came from sap or a controller: the app tells a jump from playing on by where the position
  should have been.
- **Where it runs:** the app publishes a `MediaState` only when it changes, and the position
  after each update, cheaply; the adapter answers `Position` from that. `ui.media_controls =
  false` leaves sap off the bus altogether. The `sap-mpris` thread
  waits on a channel for what to signal and never polls; zbus serves calls in between. Without a session bus, or
  if the adapter can't start, sap runs without media controls and logs why.

Linux only for now: mpris-server is MPRIS only. macOS (Now Playing) and Windows (SMTC) get their
own adapters behind `MediaControls` when they're supported.

---

## 4. Software architecture

### 4.1 Architectural style

- **One owner of application state.** The UI thread owns the `App`: the queue, preferences, and the
  view tree. Every other component is a **service on its own thread**. Services receive commands
  over a channel and report back with events on a single merged `AppEvent` channel. There are no
  shared mutable data structures between threads, except for a few lock-free atomics (playback
  position, volume) where latency matters.
- **Unidirectional flow, Elm-style.**
  - `KeyEvent` → `Keymap` → `Action`
  - `Action` → the focused `Component` → `Intent`
  - `Intent` → `App` → state change + service commands
  - Service `Event` → `App` → state change → re-render

  Views never call services directly. That makes the whole UI testable with fake services.
- **Ports and adapters at the edges.** The core defines traits (`LibraryRead`, `ArtProvider`,
  `MediaControls`, `OutputBackend`). The real implementations sit behind them, and tests replace
  them with fakes.
- **No async runtime in the core.** The workload is a handful of long-lived workers, which plain
  threads plus `crossbeam-channel` handle simply and deterministically. Tokio isn't needed. The one
  async dependency (D-Bus for MPRIS) is contained inside its adapter.

### 4.2 Workspace and crates

```mermaid
graph TD
    bin["sap (binary)<br/>App, wiring, config, CLI,<br/>media controls, session"]
    ui["sap-ui<br/>views, widgets, theme,<br/>keymap, terminal, artwork"]
    lib["sap-library<br/>SQLite, sources and scanning,<br/>tags, dedup, art, playlists"]
    audio["sap-audio<br/>decode, resample,<br/>output, engine"]
    core["sap-core<br/>domain model, queue,<br/>filter language, M3U, ports"]
    bin --> ui
    bin --> lib
    bin --> audio
    bin --> core
    ui --> core
    lib --> core
    audio --> core
```

| Crate | Responsibility | Must not depend on |
|---|---|---|
| `sap-core` | Pure domain logic: models, `PlayQueue`, filter parser/AST, M3U codec, text formatting, port traits. No threads, no terminal, no DB. | anything below |
| `sap-library` | SQLite schema and queries, source adapters and scanning (folders in v1), duplicate resolution, tag reading, artwork lookup and thumbnailing, the playlist store | `sap-ui`, `sap-audio` |
| `sap-audio` | Playback engine: decoding, resampling, gain, output devices, gapless sequencing, clock | `sap-ui`, `sap-library` |
| `sap-ui` | Everything drawn: terminal session, components, widgets, themes, keymap, image protocols. Gets its data only through `sap-core` types and ports. | `sap-library`, `sap-audio` |
| `sap` (bin) | Composition root: CLI, config, paths, logging, `App` and its event loop, intent execution, MPRIS adapter, session persistence | — |

Splitting into crates enforces these boundaries at compile time, keeps incremental builds fast
(editing a view doesn't rebuild the audio stack), and lets `sap-core`'s tests run in milliseconds.

### 4.3 Threads and channels

```mermaid
flowchart LR
    subgraph UI["UI thread"]
        App["App<br/>(state + render loop)"]
    end
    Input["Input reader<br/>(crossterm)"] -- "AppEvent::Input" --> App
    Ticker["Ticker<br/>(the UI thread's wait)"] -- "AppEvent::Tick" --> App
    Signals["Signal handler<br/>(SIGTERM/HUP/TSTP)"] -- "AppEvent::Signal" --> App

    App -- "PlayerCommand" --> Engine["Audio engine thread<br/>(decode → resample → gain)"]
    Engine -- "PlayerEvent" --> App
    Engine -- "rtrb ring buffer" --> Cb["Device callback<br/>(cpal, real-time)"]
    Cb -.->|atomic frames taken| Engine
    Engine -- "SetNext" --> Opener["Next-track opener<br/>(one per SetNext)"]
    Opener -- "opened decoder" --> Engine

    App -- "LibraryCommand" --> LibSvc["Library service<br/>(write connection)"]
    LibSvc --> Pool["Scan thread<br/>(own connection, 8 tag readers)"]
    LibSvc -- "LibraryEvent" --> App
    App -.->|"read-only queries (WAL)"| DB[(SQLite)]
    LibSvc --> DB

    App -- "ArtRequest" --> Art["Artwork worker<br/>(resolve, decode, resize, encode)"]
    Art -- "AppEvent::ArtReady" --> App

    Media["MPRIS / media keys<br/>(D-Bus thread)"] -- "AppEvent::Media" --> App
    App -- "metadata / status" --> Media
```

- **Input reader.** Waits for input with `crossterm::event::poll` (100 ms at a time) and forwards
  keys and resizes (with the new size) to the merged channel. It's paused during suspend, and whenever the terminal is
  asked something: the startup graphics probe runs before it starts, and the run loop pauses it
  around the cursor-position query that places an inline viewport (switching to inline, a new
  inline height, an inline resize or redraw). Otherwise it takes the reply, and the query gives up
  after 2 s. A pause returns once the reader is between waits; keys typed meanwhile arrive after.
- **Ticker.** While playing, the UI thread's wait for the next event ends at the next
  whole-second boundary of the track position (and at 4 Hz while seeking), which refreshes the
  progress bar; it isn't a thread of its own. Otherwise the UI redraws only when an event marks
  it dirty.
- **Audio engine.** Not real-time itself. It keeps the ring buffer about 200 ms full. Only the cpal
  callback is real-time: it doesn't allocate, doesn't lock, and only copies from the ring buffer
  and applies volume. The next track is opened on a short-lived helper thread, so a slow source
  (a network share) can't hold up filling the ring; a load opens on the engine thread, since
  nothing plays meanwhile.
- **Library service.** Carries out source commands on its own connection, and runs scans one at
  a time on a scan thread with another, so a rename or a new source doesn't wait for a long scan.
  Scans are queued (one per source and mode); `Cancel` drops the queue and stops the running scan,
  and `LibraryHandle::cancel` stops it at once without waiting behind other commands. Removing or
  merging a source cancels its scan first. Write transactions take the lock when they begin
  (`BEGIN IMMEDIATE`) and wait up to 5 s for each other; a scan's transactions are one batch
  each, so the waits are short. Events go to a sink callback, from the service thread and the scan
  thread. Dropping the service cancels the running scan and joins its threads. UI-thread reads use
  a separate read-only connection. SQLite WAL mode lets reads proceed during a scan. Library queries are indexed and
  typically take under 5 ms on 100k tracks. If profiling shows otherwise, they can move to the
  service with request IDs; the `LibraryRead` port hides that change from the views.
- **Artwork worker.** Resolves the source, decodes, resizes to the exact cell box, and encodes for
  the active protocol. Results are cached: encoded images in an in-memory LRU, thumbnails on disk.

### 4.4 Module and type overview

The major types per crate are below. Names are indicative.

**`sap-core`**

| Module | Key types | Notes |
|---|---|---|
| `model` | `TrackId`, `AlbumId`, `ArtistId`, `SourceId`; `Track`; `Locator` (where a track lives: a file path now, a URI later); `AudioProperties`; `ArtistRow`, `AlbumRow`, `TrackRow`, `SourceRow`; `ArtKey` (an album, an artist, a file's cover from its folder or embedded, `Embedded(Locator)` a file's embedded picture only, a built-in image); `FileInfo` (File info, §3.6c: the container and MP4 brand, `AudioProperties`, duration, size, modified time, the tag formats, the encoder, the `PictureInfo`s (type, MIME, pixel size, bytes), the known fields, ReplayGain, MusicBrainz IDs, and the other items as key and value or binary size) | `Track` is the full metadata record. The `*Row` types are the list projections with counts. `AudioProperties` renders the short and long format strings. `FileInfo` is what a file holds, not what the library keeps. |
| `queue` | `PlayQueue`, `QueueEntry` (unique `EntryId` + `Arc<Track>` + availability), `Selection`, `QueueOp`, `SortSpec`, `RepeatMode`, `UndoStack` | Every edit is a `QueueOp` applied by `PlayQueue::apply`, which records undo snapshots and keeps the current entry's identity stable across moves and sorts. Answers "what is next/previous given repeat mode?" |
| `filter` | `Lexer`, `Parser`, `Query` (AST of `Term`s), `Field`, `Op`, `Value`, `ParseError { span, message, suggestion }` | Pure parsing. Producing SQL happens in `sap-library`. Matching in memory (for queue quick-filters in the future) can also run on the AST. |
| `playlist` | `M3u`, `M3uEntry`, `PathStyle`; `read`, `write`, `remove_entry`; `FilterList`, `FilterLine`; `read_filters`, `write_filters`, `remove_filter_line` | Extended M3U codec. Handles `#EXTINF`, comments, CRLF and CR line ends, relative/absolute/`file://` paths, BOM. The `.flt` codec (§3.8): each filter line's text with its line number, blank and `#` lines skipped, and the file's text kept so an append leaves it as it was. Parsing a line is `filter`'s job. Deleting a line (§3.8) works on the file's bytes: `remove_entry` cuts an entry's path line and its `#EXTINF`, `remove_filter_line` a filter's line, each only when it's still the entry it was, and leaves every other byte as it was. |
| `dedup` | `TrackIdentity` (normalized identity key), `QualityScore` (ordered ranking from `AudioProperties`), `CODEC_FACTORS`, `pick_preferred` | Pure implementation of §3.10, so the ranking rules are unit-tested without a DB. |
| `text` | `ellipsize_end`, `ellipsize_middle`, `fmt_duration`, `fmt_count`, `fmt_relative_time`, `natural_cmp` | Grapheme- and width-aware (CJK, combining marks). |
| `ports` | `LibraryRead` (sources, artists in the album- or track-artist `ArtistView`, albums and totals for an `ArtistScope`, track rows and full tracks for a `TrackSet`, all under `Browse` options that the filter joins in step 17; `locate(TrackId)` → `Located` (album artist, album, credited artists) for revealing a track; `file_state(&Locator)` → the size and mtime the last scan recorded, `None` outside the library, for File info's *Changed since the last scan*; `filter_history()`, newest first), `PlaylistRead` (`list()` → `PlaylistInfo` rows: `PlaylistId`, `PlaylistKind` (`M3u` or `Filter`), name, file, whether it's outside the playlist directory, tracks, missing, filters, length, modified, problem; `entries(id)` → the preview: `PlaylistEntry`s, or a filter playlist's `FilterEntry`s (text, line number, the tracks it adds, or why it doesn't parse); `tracks(id)` → the `Track` to queue for each entry, `None` for a stream, so an entry's index finds its track, or for a filter playlist the tracks with where each line's first is and the lines skipped; `file_named(name)` → the file in the playlist directory a new playlist by that name would be saved over, listed or not), `SourceProvider` and `StreamOpener` (§4.10), `Inspector` (`inspect(&Locator)` → `FileInfo` or why not, for File info, §3.6c), `ArtProvider` (bytes/image for an `ArtKey`; `file(key)`, the artwork as an image file, for what shows a file, none by default), `Clock` | Implemented in `sap-library` and `sap`. Faked in tests. |
| `status` | `PlayerStatus` (state, entry, position, duration, volume, muted), `PlayState` | Snapshot type shared by the engine, UI and MPRIS. |

**`sap-library`**

| Module | Key types | Notes |
|---|---|---|
| `db` | `LibraryDb` (open, migrate, pragmas), `ReadConn` (implements `LibraryRead`), `WriteConn` (one transaction: sources, track upserts by locator with their album, album artist and credits), `migrations` | Owns the schema (§4.7). |
| `query` | `SqlQuery` (filter AST → parameterized `WHERE` + joins) | Values are always bound parameters, never interpolated. |
| `tags` | `TagReader`, `TagWriter` | `TagWriter` applies `TagEdit`s to a file through a renamed copy (§4.11). `TagReader`: lofty → `Track`. Also used for files outside the library (CLI paths, playlist entries). The format comes from the contents, not the extension. Normalizes multi-value fields (joined with `; ` for display, with each artist value also kept separately), sort tags, the compilation flag, track/disc "n/N" forms, years from full dates (original release date first), ReplayGain gains (falling back to Opus `R128_*_GAIN`) and peaks, MusicBrainz IDs. Detects CBR vs VBR from the Xing/Info/VBRI header, and takes a CBR MP3's bitrate from its frame header. Cover art isn't read, so scanning doesn't record whether a file has any; the art resolver looks when it needs to. `TagReader::inspect` (implements `Inspector`) reads everything for File info (§3.6c): every tag in the file, its pictures (type, format, bytes, and pixel size from the image header, not decoded), the items no other row shows (from each format's own tag, which lofty's generic one drops), the ID3v2 version, the Vorbis vendor and the MP4 brand; the known fields come from the tag `read` takes them from. `read` and `inspect` share one parse, through lofty's concrete file types. |
| `sources` | `SourceRegistry` (kind → adapter, arrives with the library service), `FolderSource` (implements `SourceProvider` and `StreamOpener` for local folders), `place_folder` → `Placement` (new, same, inside a source, contains sources) | The only module that knows what a source kind is. New kinds are added here (§4.10). |
| `scanner` | `Scanner`, `ScanPlan` (diff of a source's listing vs the DB, step 15), `ScanProgress`, `ScanReport` (tracks written, skipped entries, failed items with their errors); `album::resolve` (§3.6 fallbacks and each album's year) | Generic over `SourceProvider`. Lists, groups items by directory into batches of about 500 (directories are never split, so an album's fallbacks and year see all its tracks), reads each batch with 8 threads, then writes it in one transaction. Tag reads skip read-ahead (`posix_fadvise(RANDOM)`). Emits progress at most 10× per second. Cancelling (`CancelToken`, in the ports) keeps batches already written. |
| `dedup` | `rerank` (run by `WriteConn::commit`) | Re-ranks every group of copies the transaction touched with `core::dedup` and updates `preferred` and `copy_group` in the same transaction. |
| `service` | `LibraryService` (thread), `LibraryHandle` (cheap clone), `LibraryCommand`, `LibraryEvent`, `SourceSpec`, `AddRefusal` | Commands: AddSource{spec, merge}, RemoveSource, RenameSource, ReorderSources(order), Rescan{source or all, mode}, WriteTags(edits) (§4.11), Reread(locators) (after a track or album command, §3.6b: each file read back as after a tag write, and the artwork of its album and of every artist it names forgotten; failures reported as a tag write's are), RememberFilter(query) (the filter history; no `Changed`), AddPlaylists(path) (a playlist file, or every one under a folder, walked on the service's thread; those listed are skipped), MovePlaylist{playlist, path} (after a rename), RemovePlaylist(PlaylistId) (the file stays), Cancel. Events: SourceAdded{source, merged}, AddRefused{path, reason: not a folder, already added, inside a source, would merge}, SourceRemoved, ScanStarted, ScanProgress, ScanFinished{result}, TagsProgress{done, total}, TagsWritten{written, failed}, Changed, PlaylistsAdded{from, playlists, new}, Failed. A folder is stored as an absolute path with `.` and `..` resolved by name (symlinks kept). Starting the service resets sources left `scanning` by a sap that was killed. `sources::provider(kind, location)` makes a source's provider; tests inject fakes. |
| `art` | `ArtResolver` (implements `ArtProvider`: album covers (cover file chain → embedded → generic) and artist images; `ArtKey::Embedded` the file's own picture through `TagReader::read_cover`, no folder searched and no fallback; `file` gives the cached thumbnail, so a cover file and embedded art are both a JPEG of at most 640 px a side), `ThumbCache` (disk, keyed by image path + mtime + size, LRU-evicted to `library.art_cache_size`) | The result is remembered in the albums and artists tables, so the search runs once per album and artist between scans; every scan forgets its source's results, and those of each directory it rewrites as it goes (§3.6). |
| `playlists` | `PlaylistStore` (implements `PlaylistRead`), `PlaylistSettings` (dir, `PathStyle`, upgrade), `PlaylistError` | Lists the library's `playlists` rows in natural order by name (a kind it doesn't know is listed with why), each file read again only when its size or modified time changes; `↗` when the file is outside the playlist directory. Saving a file doesn't list it: the executor sends `AddPlaylists`. `playlist_files(dir)` finds the playlist files under a folder (hidden entries skipped, links to folders not followed). Reads and writes through `core::playlist`. Resolves entries to library tracks by path (with `upgrade`, a hidden copy plays its group's preferred copy, §3.10); other files are read with `TagReader` only when queued (the preview shows the `#EXTINF` title or file name), a gone file is kept for the queue to mark missing, and streams count as missing. `save_new` (refusing a taken or unusable name; the directory is created then), `replace`, `append` (keeping the old entries), and `rename` (keeping the extension); nothing is deleted. Files are written whole through a temporary file and a rename. A filter playlist's lines are parsed with `core::filter` and run through the store's `ReadConn` (`TrackSet::AllAlbums(ArtistScope::All)` under each line's `Browse`), each track kept once; its counts are kept for the file's size and modified time and the library version. `save_filters_new`, `replace_filters`, `append_filter` and `replace_filter_line` (refused when the line isn't the text it had) write `.flt` files the same way. Line changes (§3.8) are held per playlist (`HeldLines`: the changed bytes, the digest of the file they started from, and up to 50 earlier versions for undo), and every read of the playlist reads them: `delete_entry` and `undo_line_change` change the held bytes, and `write_held(id)` (or `write_all_held` on quit) writes them once, only while the file's digest is still the one they started from; otherwise they're dropped and the error says so. `replace_filter_line` writes at once, held deletes included, and its old line goes on the history. A `w` replace or append starts from the held bytes and ends the history. |

**`sap-audio`**

| Module | Key types | Notes |
|---|---|---|
| `engine` | `AudioEngine` (thread), `PlayerHandle`, `PlayerCommand`, `PlayerEvent`, `EngineOptions`, `EventSink` | Commands: Load{entry, locator, gain, start_at, paused}, SetNext(Option<NextTrack{entry, locator, gain}>), Play, Pause, Toggle, Stop, Seek(to), SetGain{entry, gain} (ReplayGain: ramped for the track being decoded, from its start for the next track, kept for the heard one should it come back), SetVolume, SetMute, SetDevice. Events: Started{entry, duration}, Advanced{from, to, duration}, Paused, Resumed, Stopped, Finished(entry) (nothing set to follow), Error{entry, message}, DeviceLost{reason}, DeviceChanged{name}, DeviceRefused{device, kept, reason} (a SetDevice's device wouldn't open; the one before is used again), VolumeChanged{volume, muted} (once the status has it, so what shows the volume follows at once). An `Error` is for a track that couldn't be opened (by a load, which leaves the engine stopped, or as the next track, which leaves the current one playing) or that stopped partway, which still ends with `Advanced` or `Finished`. Load and Stop drop the next track. Gapless sequencing is described in §4.6. Spawning opens the device on the engine's thread (a cpal stream stays where it was made), at its default rate, and fails if it can't: a fatal startup error. A load reopens the device at the track's rate when the device can play it and isn't already, or back at its default rate when it can't; a device that plays one rate is never reopened. The thread takes commands from a `std::sync::mpsc` channel with a timeout (5 ms while audio moves, 50 ms otherwise), decodes, maps channels, applies the track gain (a `dsp::Gain`, so a change ramps), resamples to the device format when it differs, and keeps the ring 200 ms ahead. Pause and stop fade out; a load or seek fades in. `PlayerHandle::status()` reads the `PlayerStatus` the engine publishes each turn, its entry and position being what's been heard, from the `PlaybackClock`. A failed stream emits `DeviceLost`, is reopened with backoff from 100 ms to 5 s at the loaded track's rate, and playback resumes from the position heard (`DeviceChanged`), converted for the new device's format. |
| `decode` | `TrackDecoder` (symphonia `FormatReader` + `AudioDecoder` over a `MediaStream` from the `StreamOpener` port), `Block`, `AudioFormat`, `DecodeError`, `codecs()` (registry with the libopus adapter added) | Produces f32 interleaved blocks at the track's native rate. Never opens files itself, so it works unchanged for future network sources. Decodes the first block when opened, so a track that won't play fails before playback. Skips damaged packets (16 in a row is an error). Seeks exactly: from 100 ms before the target, dropping frames up to it by packet timestamps (Ogg Opus timestamps include the pre-skip). A seek after the reader has reached the end makes a new reader, since symphonia's MP4 and FLAC readers can't seek from there. AAC in MP4 is trimmed to what the file records (`decode::mp4`): the delay its edit list or `iTunSMPB` tag gives is dropped from the start, and decoding stops at the length they give, or else at the sample table's, which drops the end padding (§8.1). |
| `dsp` | `Resampler` (rubato, to the device rate), `ChannelMapper` (mono ↔ stereo, downmix), `Gain` (volume × ReplayGain, smoothed ramps to avoid clicks), `volume_gain` | `Resampler` is rubato's synchronous FFT resampler on 1,024-frame chunks, with its startup delay dropped, so a stream of `n` frames becomes exactly `round(n × to / from)` after `flush`; frames are copied when the rates match. Feeding consecutive tracks without flushing leaves no seam. `ChannelMapper` assumes the standard WAV channel order: mono plays on left and right, surround folds to stereo with centre and surrounds at −3 dB and no LFE, normalized so it can't clip; stereo to mono averages. `Gain` ramps linearly over 20 ms and doesn't allocate, so the device callback applies volume with it. The volume curve is cubic (50 % ≈ −18 dB), as in PulseAudio. |
| `output` | `OutputBackend` → `OutputDevice` → `OutputStream` traits, `ring()` → `Feeder` (engine) + `Renderer` (callback), `CpalOutput` + `Backend`, `NullOutput` / `CaptureOutput` + `Capture` (tests), `DeviceFormat`, `DeviceInfo` | Opening a device picks its format: the rate asked for (the track's) if the device offers it, else its default rate; its default channels; f32 when offered at that rate, else its default sample format, else the best one offered, converted. An opened device reports the rates it offers and its default rate, so the engine knows when a track's rate means reopening; starting it builds the stream around a `Renderer`, since cpal needs the callback then. The `Renderer` is lock- and allocation-free: it takes whole frames from the rtrb ring, applies the gain with a ramp, fades out over 20 ms on pause (or goes silent at once with `pause_now`) and stops reading, counts frames played, and drops what was pushed before a `clear` (for seeks). `Feeder::frames_pushed` and `frames_taken` index the ring for the clock. `NullOutput` plays any rate; `CaptureOutput` plays its format's rate and any others a test gives it, and records each open's rate. `CpalOutput` chooses the cpal host from `playback.backend` (`auto` = PipeWire, else PulseAudio, else ALSA) and the device by id, id without the host prefix, or name. Errors the stream survives (xruns, reroutes) are logged; others mark it failed, and the engine reopens it. |
| `clock` | `PlaybackClock`, `Heard`, `frames_to_time`, `time_to_frames` | Frames are indexed by their place in the ring. The callback counts the frames it takes (played, or dropped after a clear) in an atomic; the engine maps that count to (entry, position) using **segment markers**: `restart` after a load, seek or new device, and `mark` at each gapless track boundary as it's pushed. `advance` reports the boundaries the device has passed, which is how `Advanced` fires exactly when the audible track changes, not when decoding switches. Time to frames rounds to the nearest frame, so seeking to a reported position lands on its frame. |

**`sap-ui`**

| Module | Key types | Notes |
|---|---|---|
| `terminal` | `TerminalSession`, `DisplayMode { FullScreen, Inline { height } }`, `Console`, `ScreenHook`, `SessionOptions` | Raw mode, alternate screen, inline viewport, keyboard enhancement flags (only when the probe got the keyboard protocol's reply), mouse capture (full screen only), bracketed paste. Works through a small `Console` trait (crossterm on stdout, or a fake in tests) and turns its modes off newest first on close, drop or a failed setup. `switch(mode)` tears down and rebuilds the ratatui `Terminal` with a new `Viewport`, falling back to full screen when inline can't read the cursor position. Inline: tracks the viewport from the drawn buffer (`CompletedFrame::area` is the whole terminal), parks the hidden cursor on the viewport's top row, in column 1, after each frame (WezTerm moves a cursor in column 0 up a row when it re-wraps), and handles resizes itself by clearing from the start of the cursor's row and reopening the viewport there. ratatui's own handling moves it to the top and clears the screen, so ratatui's backend reports the size the viewport was placed for and never sees a resize. Known limit: kitty re-wrapping a full screen leaves the cursor below its line by the rows it scrolled after it, so the old player's top rows stay above the new one; sap keeps no rules for particular terminals to correct it. `force_redraw()` uses `Terminal::resize` in full screen (`Terminal::clear` queries the cursor). A `ScreenHook` (the `ArtworkCache`) is told before leaving a screen and after entering one, including when an inline viewport falls back to full screen; a fallback during a draw is reported by `take_screen_change`. `draw_queries` says when the next draw will ask for the cursor position, so the input reader can pause. `suspend()`/`resume()`. On quitting inline, `ui.inline_exit` clears the player or keeps it above the prompt. A panic hook always restores the terminal. |
| `graphics` | `GraphicsCaps` (protocol, cell pixel size, true-color, kitty keyboard protocol), `ImageRenderer`, `TextArt`, `ArtworkCache` | `GraphicsCaps` comes from sap's own probe: ratatui-image's query and response parser, read on the calling thread against a hard deadline. Inside tmux, the probe first turns on passthrough for sap's pane. The same exchange asks for the kitty keyboard protocol (`CSI ? u`, sent outside any tmux passthrough). `ImageRenderer` wraps the ratatui-image `Picker` for kitty, sixel and iTerm2. `TextArt` is sap's block and sextant renderer for `blocks`. Runs the artwork worker that calls `ArtProvider`, pre-resizes to the exact pixel box (or sample grid), and encodes. Remembers what each request (`ArtKey`, cell box) shows (up to 8,192), and caches one encoding per picture and cell box: albums sharing a cover, and all those showing the built-in image, count once against the capacity (256 pictures), and one the cache has seen draws at once without asking the worker. An encoding the worker made again (its own few were full) gives way to the one the cache has, so kitty isn't sent the picture again under a new id. The worker knows artwork by what it shows (a hash of the loaded bytes, or the built-in image's kind), so tracks sharing a cover, in the folder or embedded in each, share one decoded image and one encoded result per size; its encoded results are dropped with each cache generation, so a kitty image is sent again on the other screen. Every slot (a list row's artwork, the player's, known by its place on the screen) keeps the artwork it showed in the last frame until its next is ready, so scrolling doesn't flash; a slot that showed nothing stays blank until then, since a placeholder would flash against the image that follows. When the built-in image replaces the built-in image, the cells are the same and nothing is written. Artwork cut off at the bottom shows its top. Text art is clipped. An image can't be drawn in part, so the rows that show are encoded as an image of their own: the request's `shown` rows of the whole fitted picture, cropped (not squeezed), cached like any other size. A slot waiting for that part keeps what it showed only if that was the same part. An image cut off at the top or right shows the `░` placeholder, which lists never do. A list row cut off at the bottom is drawn whole into a scratch buffer and copied, so it draws its artwork with `ArtPainter::draw_cut_off`, told the part of the screen that shows. `refresh_library()` (the app's `Effect::RefreshArt`, after a scan or a source's removal or merge) has albums and artists loaded again as they're drawn, drawing the old result until the new one is ready. Drops cached kitty protocols on every switch between the main and alternate screens (kitty keeps separate images per screen), and deletes kitty images when the mode changes. `set_cell` follows a new cell size (`CellWatch` over `window_cell()`, checked after each resize): images are encoded again from scratch, kitty's old ones deleted first. |
| `theme` | `Theme`, `StyleKey`, `Loaded`, `ThemeError`, `Icons`, `IconSet` | Loads TOML from the themes directory, else the built-ins (`crates/sap-ui/assets/themes`, compiled in), and resolves `extends` (a user theme extending its own name gets the built-in; loops are errors). Unknown keys, style names and colors are warnings, not errors. `Theme::choose` gives `mono` under `NO_COLOR`. `uses_color()` tells the artwork to use the ASCII placeholder. `Icons` holds the state glyphs for each `ui.icons` set, and the row marks (`▌` `▸`, the queue's `!` and `›`, an external playlist's `↗`). |
| `keymap` | `Keymap`, `Binding`, `Lookup`, `KeyChord`, `KeyContext` (Global, List, Library, Library.Artists, Queue, Filter, Confirm, SortMenu, …), `Action` | Each context has a parent (pane → mode → List → Global; text fields → TextInput → Global; dialogs → Global), and lookup walks up from the focused context. In a text field, printable keys aren't looked up: they go to the field. A binding is a chord or a short sequence (vim's `g g`); the caller keeps the pending keys. `KeyChord` comes from crossterm's `KeyEvent` (shift folded into characters, `BackTab` as `Shift-Tab`), parses from `[keys]` text and shows long (`Ctrl-R`), short (`^R`) or in ASCII. `Keymap::build(preset, overrides)` starts from the defaults, applies the `Preset` (standard or vim), then `[keys]`, returning warnings. Also produces help-bar items (`help_bar`: keys from the bindings, labels and priorities per context) and help-overlay rows (`help_overlay`: every key that works in the context, grouped from the context up to Global), so the help text never drifts from the real bindings. |
| `component` | `Component` trait (`remember`/`recall` hand a view's part of `memory::ViewMemory` out and back, for the session; a pane's selection by id, falling back to the first row when it's gone): `context() -> KeyContext`, `handle(Action) -> Handled` (`Consumed`, `Intent(Intent)` or `Ignored`, which lets the screen treat it as a global key), `key(KeyChord)` for typing, `render(frame, area, ctx)`, `help() -> Vec<HelpItem>`, `wake_at() -> Option<Instant>` and `wake(ctx)` for work that's due with no event (the filter bar's pause), done whether the view is shown or not, `command(ViewCommand)` (the screen giving the Library a filter), `status(ctx)` for the tab bar's status area; `ViewCtx` (read-only `&PlayQueue`, `&PlayerStatus`, the entry being heard (kept by the app after it's removed from the queue, so the player still shows it), `&dyn LibraryRead` and `library_version` (bumped by the app on `LibraryEvent::Changed`, so views that keep what they read know to read it again), `&dyn PlaylistRead` (read again on the same version, since external playlists live in the library, and on `playlists_version`, bumped when sap renames or writes a playlist file), theme, icons, keymap, `UiState`, artwork while drawing, `now` and `wall` from the app's `Clock`, the scans under way (`Scan`: source, name, files read of how many)); `UiState` (mode, inline, player layout, repeat, progress style, time right, key labels), which the app keeps | |
| `views` | `LibraryView` (`LibraryOptions` from `library.artists`, `library.duplicates` and `library.enter` (`Enter`); `⏎` `a` `A` `i` ask for the focused entry's tracks, `w` opens the dialog that saves the filter to a filter playlist; editing a filter playlist's line (`LineEdit`: the playlist, the line number and its text) changes the bar's prompt and status, `w`'s first choice and `Esc`, `c` reveals the playing track; below 60 columns only the focused pane, titled with a breadcrumb; the filter bar's row (a `TextField` focused by `Tab`, applied `FILTER_PAUSE` after the last edit, the error and its underlined span on a bad filter); Artists (album- or track-artist view), Albums and Tracks panes at 3 : 3 : 4, each with its `EntryStyle`, the first two starting with an *All* row; rows kept per pane and read again lazily when the pane to the left moves; quick-find per pane), `QueueView` (`QueueStyle` one- or two-line rows; adaptive table columns; the sort menu overlay; quick-find), `PlaylistsView` (two-line rows read through `ViewCtx::playlists` again on `library_version`, the cursor kept by path; the highlighted playlist's preview (a filter playlist's lists its filters, and `e` edits one in the Library; `d` deletes the line from either kind and `u` undoes it, held until the cursor leaves the playlist or the view goes away, the preview's title marked `●` meanwhile), read when drawn or focused, showing its first entries and *… N more* until `→` focuses it; `v` hides it; below 60 columns only the focused pane; quick-find in both; `⏎` `a` `A` `i` load the playlist, `⏎` in the preview plays from its entry; `o` the picker, the cursor going to the first playlist added and a folder's count shown (`ViewCommand::PlaylistsAdded`, from the service's event); `n` a prompt, the name checked against the playlists listed from the same folder; `d` a confirm; refusals at the foot of the list until the next key), `SourcesView` (two-line rows read again on `library_version`, the cursor kept by source; the add entries; `⏎` browses a source, `a` `r` `F` `R` `x`), `FilePickerView` (a directory's entries for a `PickerPurpose`, read with `std::fs`; finishes with a `PickerOutcome` the screen takes) | Views keep only UI state (cursor, scroll, styles, quick-find). Data is re-queried through `LibraryRead` when `ViewCtx::library_version` changes, and the selection is restored by key, not by index. A read error shows once, across the Library. |
| `views::file_info` | `FileInfoDialog` (`Reading`, `Ready(FileInfo, stale)` or `Failed(why)`; the rows built from a `FileInfo` in §3.6c's groups; scroll; the embedded cover's slot) | Kept by the Library and the Queue views, which open it on `I` (`Action::FileInfo`) with `Intent::Inspect` and fill it from `ViewCommand::FileInfo` for the same locator. The cover is drawn with the player's `ArtPainter` at the expanded art box, asking for `ArtKey::Embedded` only when the `FileInfo` has a picture and the artwork is a protocol or `blocks`. `KeyContext::FileInfo` (`file_info.*` in `[keys]`). |
| `views::settings` | `SettingsView`, `SettingRow` (group, label, value text, `SettingKind`: on/off, choice with its values, duration; sample text; `unsaved`, `next_start`, a note such as *--theme dusk this run*; description, key and default for the footer), `ChooserOverlay` | §3.9a's list: heading rows the cursor skips, the footer under a rule, the chooser over it. The rows come from the app through `ViewCtx::settings` (it knows nothing of `Config`); `→` `←` `⏎` `r` `u` become `Intent::Setting(SettingEdit::{Next, Previous, Set(value), Reset, Undo})` and the chooser's moves `SettingEdit::Try(value)` / `Cancel`. `KeyContext::Settings` (`settings.*` in `[keys]`), `ManagerMode::Settings`, `Action::ShowSettings` (`5`); theme styles `settings.group`, `settings.value`, `settings.sample`. |
| Overlays | `widgets::ConfirmDialog`, `PromptDialog`; the Queue's save dialog and sort menu; `views::ErrorsView`, `HelpOverlay` | There's no overlay stack. A dialog or menu is kept by the view that opens it, and gets its keys through the view. The screen keeps two of its own over any mode: the error view, and the help overlay on top of everything. The top one gets the keys; what it doesn't use is a global key. |
| `mouse` | `Mouse`, `MouseKind`, `DOUBLE_CLICK` | The left button's press, drag and release, and the wheel, from crossterm's mouse events; the rest is dropped. Sent as `AppEvent::Mouse` in full screen when `ui.mouse` is on. In the lists (`Component::mouse`): the pane under the pointer takes focus, a click moves the cursor to the row there, a double click is `⏎`, and the wheel moves the cursor a row, stopping at the ends. Dialogs take no clicks. |
| `toast` | `Toasts`, `Toast`, `LoggedError`, `TOAST_FOR`, `ERRORS_KEPT` | The toast showing, info or error; a new one replaces it. Errors are also kept (the newest 100), dated at the end of their update, for the error view. Its four seconds start at the end of the update that made it (`Toasts::tick`, which also drops an expired one so the run loop isn't woken for it). The app keeps it in `AppState::toasts`, views see it as `ViewCtx::toasts`, and `App::wake_in` includes its expiry. |
| `widgets` | `PlayerPanel` (`NowPlaying` track, art key and queue place, or nothing playing; `PlayerLayout` compact or expanded; `TimeRight`; the artwork column from an `ArtPainter`, left out below 40 columns; when the compact title line is tight, the status gives up the volume, then repeat, then the queue position, before the title is cut below 20 columns), `ProgressBar` (ratio + optional knob + paused flag, drawn with the configured `ProgressStyle`; used by the player, Sources rows and the tab bar), `TabBar` (tabs with their keys, the active one in brackets; a `TabStatus` of scan progress or a toast, right-aligned; when it's tight the scan bar goes first, then the tab names, then the status text is cut, then the status), `PaneFrame` (panes side by side with their titles, statuses and focus, framed for `ui.borders`: boxes with the title in the top border and the status in the bottom one, heavy when focused; or a header row each and a `│` between neighbours; a quick-find query at the bottom left, or after the title, in `pane.query`; gives each pane its inner area), `HelpBar` (keymap `HelpItem`s; drops the lowest priority first, keeps help, top 3 below 60 columns), `RichList<T: ListRow>` with a `ListState` (variable-height rows; only rows in view are drawn, a row cut off at the bottom is clipped; the cursor row is always wholly in view; wrap-around `↑`/`↓`, paging by the rows in view; the `▌`/`▸` gutter in `list.gutter`, `list.selected` or `list.selected.blur` over the row, and marked rows, leaving a row's artwork columns (`ListRow::art_width`) their own colors; quick-find highlighting; artwork through `RowContext::draw_art`, cut-off rows drawing it with `ArtPainter::draw_cut_off`), `QuickFind` (nucleo-matcher over each row's `search_text`, with fzf syntax and smart case; matches best first, ties in list order, shown through `RichList::view`; `highlighted` draws matched graphemes in `list.match`; the cursor goes to the best match as the query changes, and opening and closing keep it on its entry; when rows change, the view passes the entry's new index, found by key; the border's query (`/fl▏` while typing, `/fl` once kept) and count (`6 of 318`)), `ConfirmDialog` and `PromptDialog` (§3.12's dialogs: lines or a labelled field over a hint, then the keys from the keymap centered on the last line, e.g. `y remove      n / Esc cancel`; answering `Answer::Yes(text)`, `No` or `Open`), `OverlayFrame` and `centered` (a floating window's heavy box in `overlay.border`, cleared and centered over what's behind, its title in `overlay.title`; the same in both border modes), `TextField` (tui-input, fed sap's own `KeyChord`s and the keymap's `clear_line`/`delete_word`; `Ctrl-W` deletes back to a space, so it takes one filter term) | `RichList` is the workhorse behind every list in the app. |
| `screen` | `Screen` (one view per mode; composes tab bar / manager / player / help per `DisplayMode` and size, applies §3.13; a key goes to the focused view's context first, then becomes a global `Intent`; inline, only global keys; `Screen::mouse` takes clicks on the tabs, the position bar and the rest of the player (play/pause), from where the last frame drew them, makes a second press on the same cell within 400 ms a double click, and passes presses and the wheel over the manager area to what has focus there; the help overlay only scrolls), `EmptyView` (each mode's place-holder until its view exists); the open `FilePickerView` and the mode it covers (opened by a view's `Intent::OpenPicker`, which the screen keeps; when it finishes, `Intent::Picked` goes to the app), with the tab bar's breadcrumb; `Places` (home, music folder) for it, and the directory *open playlist* was last left in; `Intent::Browse(filter)` given to the Library view, then shown; the tab bar's status: a toast, else the first scan under way, else the shown view's `status`; `?` and `!` open the help overlay and the error view (from inline, with `Intent::Show` to go full screen); a command the help overlay runs goes through the same path as its key (`act`: the focused component, then the global keys) | |
| `intent` | `Intent`, `ManagerMode`, `Transport`, `QueueSelect`, `QueueEdit`, `QueueSort` | What a view asks for: Quit, Show(ManagerMode), ToggleDisplay, ToggleLayout, Redraw, Suspend, Transport(Transport), QueueSelect(QueueSelect) (the queue's cursor and block selection), QueueEdit(QueueEdit) (move, remove, clear, sort (`QueueSort`: a key and direction, or a shuffle), undo: the Queue view's edits, applied as `QueueOp`s), PlayEntry(EntryId), Enqueue{LibraryTracks, Where} and Play{LibraryTracks, Where, from: Option<TrackId>} (`LibraryTracks`: a `TrackSet` and the view's `Browse`; `Where`: end, start, next, replace), and as the views arrive AddSource(SourceSpec), RemoveSource(SourceId), RenameSource, MoveSource, Rescan(…), OpenPicker(PickerRequest { purpose, start }), Picked { purpose, path } (`PickerPurpose`: add source, open playlist), Browse(filter), Rescan { source, full }, CancelScan, AddSource { path, merge }, RemoveSource, RenameSource, ReorderSources(order), EnqueuePlaylist { playlist, at } and PlayPlaylist { playlist, at, from: Option<usize> } (from the entry at that index), SaveQueue(SaveTo: New(name), or Update { into: a listed playlist or an unlisted file, append }), RenamePlaylist { playlist, name }, RemovePlaylist(PlaylistId) (it leaves the list; its file stays), SwitchMode, ToggleDisplay, Transport(TransportOp), Inspect(Locator) (File info, §3.6c)… |

**`sap` (binary)**

| Module | Key types | Notes |
|---|---|---|
| `main`, `cli` | `Cli` (clap) | Parses arguments and dispatches to `run_tui`. `main.rs` is a thin wrapper around the package's library target, where everything else lives so it can be tested. |
| `run`, `play_paths`, `input` | `run_tui`, `collect`, `InputReader` | `run_tui` checks for a terminal, opens the library and reads what the ITEMs name (the files' tags, the playlists), probes the terminal, starts the engine, sets up artwork (`--no-art`; `NO_COLOR` and `mono`, as the theme on screen, get no artwork instead of text art), picks the display mode (`-f`/`-i`, paths mean inline, else `ui.start`; inline needs a terminal that answered the probe), and runs `recv → update → apply effects → draw` with an input thread, waiting for an event no longer than the next whole second while playing, or than `App::wake_in` (a view's `wake_at`). `Ctrl-Z` puts the terminal back and raises `SIGTSTP`. A track or album command (§3.6b) puts the terminal back the same way, runs on a worker thread with `SIGINT` ignored while the loop goes on handling events without drawing or reading keys, waits for a key, takes the terminal back and sends `Reread`. `collect` turns `ITEM…` into what to queue, in order: named audio files as they are, folders' audio files (by extension, no hidden ones, links followed) in natural order, playlist files by extension, and anything else a playlist name (`-p` only names), matched against the listed playlists. The library and the `PlaylistStore` are opened before the ITEMs are read, since names and filter playlists need them; a playlist's tracks come from `PlaylistStore::file_tracks`, listed or not. `--sort` is a `SortSpec` (or a shuffle) applied as its own queue edit after the loading. |
| `bootstrap` | `Paths` (config/data/state/cache dirs), logging setup, DB open + migrate, graphics probe | Runs the startup order in §4.6. |
| `config` | `Config` (+ sections), `load`, `write_default`, `save_changes` | serde with defaults. Unknown keys (found with `serde_ignored`) produce a warning toast and are otherwise ignored. A known key with a bad value stops startup with the file and line. Paths in the file expand `~`, and relative paths are relative to the config file. `save_changes` (§3.9a) reads the file again into a `toml_edit` document, replaces or adds only the changed keys, and writes it through a temporary file; a file that doesn't parse isn't written. |
| `app` | `App`, `AppState`, `AppEvent`, `EventBus`, `Effect`, `Services`, `Player`, `Settings` | The event loop: `recv → update → maybe render`. `App::update(event)` returns `Effect`s (switch display mode, redraw, suspend, quit) that the run loop applies to the `TerminalSession`, so the app runs headless in tests. `EventBus` is an `mpsc` channel with sinks for the engine and the library service; a service's end is a `BusSender`, which stamps each event with its send time when frame timings are on (§7.7). `Player` is the app's port to the engine (`PlayerHandle` implements it). `Playlists` is the app's port to the playlist files (`PlaylistRead` plus renaming by id, saving a new playlist, and replacing or appending to one; `PlaylistStore` implements it). `PlaylistsAdded` goes to the Playlists view. `LibraryControl` is the app's port to the library service (`LibraryHandle` implements it; `run_tui` starts the service on the app's bus), for intents that change the library. `Settings` turns the config into the keymap, theme, icons and starting `UiState`, with warnings. After every event the status is read from the player. `Services` carries a `Clock` (`SystemClock`, or a `ManualClock` in the harness) for `ViewCtx::now` and `wall`; `AppState::scans` follows `ScanStarted`, `ScanProgress` and `ScanFinished`, reading the source's name when one starts; `AddRefused` goes to the Sources view (`ViewCommand::AddRefused`); a `Tick` lets every view do what's due (`Screen::wake`); `Intent::Inspect` notes the library's `file_state` for the file and has it read through `Services::inspections` (the app's `Inspections` port: `BackgroundInspections` reads with the `TagReader` on a thread of its own, the harness's fake only notes what was asked), and the answer comes back as `AppEvent::Inspected`, compared with the noted state for *Changed since the last scan*, for the view that asked (`ViewCommand::FileInfo`); an answer for another file, or after the dialog closed, is dropped. The app keeps the terminal size from resize events (and from the terminal at startup); inline, a resize that changes the screen's `Arrangement` (expanded ↔ compact, the help bar) asks for the new viewport height. |
| `settings_editor` | `SettingsEditor`, `SETTINGS` (one `Spec` a row: key, group, label, kind, the file's comment, how to read it from and write it to a `Config`, `Applies::{Now, NextStart, NextRescan}`), `Held` | The config as loaded, the changes held (key → value), and the undo history (50). `apply` makes a change live: `UiState` fields, the theme (`Theme::load`), icons, the keymap (rebuilt with `[keys]`), `LibraryOptions`, the executor's seek steps, gapless and ReplayGain, the playlist store's settings, `PlayerCommand::SetDevice`, and `Effect::{Artwork, Mouse, MediaControls}` for what `run` owns. Leaving `ManagerMode::Settings` (and quitting, signals, `Ctrl-Z`) writes the changes with `config::save_changes`, once on the way out: a failed write isn't tried again until Settings is left again. A test checks every row's key is in the config template. |
| `executor` | `IntentExecutor`, `ExecutorOptions` (`PlaybackOptions`, `library.ignore_articles`, `Seeds`) | `Intent` → state changes + service commands + `Effect`s. The only place that knows every service. Seeks stay inside the track and the volume between 0 and 100 %; a mode key from inline goes full screen; changing the layout inline resizes the viewport. A queue sort skips `library.ignore_articles`; a shuffle takes a seed from `Seeds` (random, or fixed in tests). A picked folder becomes `LibraryCommand::AddSource`; `Rescan` and `CancelScan` become `LibraryCommand::Rescan` and `Cancel`, and the source edits their `LibraryCommand`s. Library tracks are read through `LibraryRead` and added as one undoable `QueueOp`; a play starts from `from`'s entry, else the first added. A playlist's tracks are read through `PlaylistRead` the same way, streams left out; a play starts from the entry asked for, or the next one queued. A picked playlist file or folder becomes `AddPlaylists`; a rename goes through the app's `Playlists` port (the store), then `MovePlaylist` points the row at the new path and `playlists_version` goes up; a removal is `RemovePlaylist`. Saving the queue writes the queued tracks' files: a new playlist, or an unlisted file saved over after asking, is then listed with `AddPlaylists`, and replacing or appending bumps `playlists_version`. A read error adds nothing and is logged (a toast with step 39). A playlist's held line changes are written (`Intent::WriteHeld`, which the Playlists view sends when its cursor leaves the playlist or the view goes away) before a rename, a removal, quitting, `SIGTERM`/`SIGHUP` and `Ctrl-Z`. |
| `playback` | `PlaybackController` | Glue between `PlayQueue` and the `Player` port, owned by the `IntentExecutor`. Issues Load/SetNext when the queue, the current entry or the repeat mode changes (`refresh_next`), applies Started/Advanced/Finished to the queue, handles repeat, "previous restarts", play from the queue, and skipping missing files. Repeat one, and repeat all on a one-entry queue, load the track again when it finishes: the engine follows a track with another entry, not with itself. With `playback.gapless = false` each track loads when the one before finishes. A track that won't load, or won't open as the next one, is marked missing and skipped; one that stops partway ends as usual. Each failure returns a message for a toast. |
| `media` | `MediaControls` trait, `MediaEvent`, `MediaState`, `SeekWatch`, `NoopControls`, `MprisControls` (Linux, `mpris` feature) | Translates OS media events into `AppEvent::Media` (each is the intent its key would be) and publishes metadata and status when they change; `SeekWatch` tells a seek from playing on, for `Seeked`. |
| `session` | `SessionStore`, `Session`, `Preferences`, `Loaded` (and `App::save`/`restore` in `app`) | Three files in the state directory: `preferences.toml`, `session.toml`, and `queue.m3u8` (the queue reuses the M3U codec, so it's human-readable). Saved atomically (write temp + rename). A missing file is the defaults; one that can't be read is the defaults and a warning for a toast. Every key is optional and unknown keys are ignored. |

### 4.5 Core relationships

```mermaid
classDiagram
    class App {
        AppState state
        Screen screen
        TerminalSession term
        IntentExecutor exec
        run()
    }
    class AppState {
        PlayQueue queue
        PlayerStatus status
        Preferences prefs
    }
    class Screen {
        TabBar tabs
        ManagerStack manager
        OverlayStack overlays
        PlayerPanel player
        HelpBar help
    }
    class Component {
        <<trait>>
        handle(Action) Handled~Intent~
        render(Frame, Rect, ViewCtx)
        help() HelpItems
    }
    class IntentExecutor {
        execute(Intent)
    }
    class PlaybackController
    class PlayerHandle
    class LibraryHandle
    class SourceProvider {
        <<trait>>
    }
    class LibraryRead {
        <<trait>>
    }
    class MediaControls {
        <<trait>>
    }
    class ArtProvider {
        <<trait>>
    }
    class PlayQueue {
        apply(QueueOp)
        undo()
        next_entry() EntryId
    }

    App *-- AppState
    App *-- Screen
    App *-- IntentExecutor
    App --> Keymap : resolves keys
    Screen o-- Component : views & overlays
    Component ..> Intent : emits
    IntentExecutor --> PlaybackController
    IntentExecutor --> LibraryHandle
    IntentExecutor --> PlaylistStore
    IntentExecutor --> MediaControls
    PlaybackController --> PlayerHandle
    PlaybackController --> PlayQueue
    AppState *-- PlayQueue
    Component ..> LibraryRead : queries via ViewCtx
    ReadConn ..|> LibraryRead
    ArtResolver ..|> ArtProvider
    LibraryService --> SourceProvider : scans via
    FolderSource ..|> SourceProvider
    ArtworkCache --> ArtProvider
    PlayerHandle --> AudioEngine : commands
    LibraryHandle --> LibraryService : commands
    MprisControls ..|> MediaControls
```

### 4.6 Key flows

**Startup**

1. Parse the CLI.
2. Resolve `Paths`, load the config (writing the commented default on first run), and set up
   logging to the state directory.
3. Open the DB and migrate. On failure, back up the DB file and offer to rebuild it.
4. Load the session, or only preferences if PATHs were given.
5. Probe the terminal: graphics protocol, cell size, keyboard protocol. This is a short query with
   a hard 200 ms deadline, read on the main thread *before* the input reader starts, so nothing is
   left reading stdin afterwards. Once the terminal has started answering, the deadline extends to
   1 s, so the rest of its replies aren't read as keypresses. The Linux console and dumb terminals
   aren't queried. Inside tmux (`TMUX` set), sap first turns on passthrough for its pane
   (`tmux set -p allow-passthrough on`, as ratatui-image's `Picker` does), since with it off tmux
   drops the image queries; if tmux refuses, the probe goes on without it.
6. Start services: audio engine, library service, artwork worker, media controls, input reader,
   signal handler.
7. Without a terminal (input or output redirected), stop here with one line. Otherwise enter
   the display mode, render, and start playback if PATHs were given. If inline mode can't
   read the cursor position, start in full screen. crossterm waits 2 s for that reply, so a
   terminal that didn't answer the probe starts in full screen without asking.

**Play an album from the Library**

```mermaid
sequenceDiagram
    participant U as User
    participant B as LibraryView
    participant A as App / IntentExecutor
    participant P as PlaybackController
    participant E as AudioEngine
    participant M as MediaControls
    U->>B: ⏎ on "Wish You Were Here"
    B->>A: Intent::Play(TrackSet::Album(id), start=0)
    A->>A: LibraryRead::tracks_for(set) returns tracks
    A->>A: queue.apply(Append(tracks)) (undo snapshot)
    A->>P: queue changed, current = first appended entry
    P->>E: Load(first) + SetNext(second)
    E-->>A: PlayerEvent::Started(first)
    A->>M: set_metadata + Playing
    A->>A: request art, then ArtReady, then redraw
```

**Gapless transition**

1. `SetNext(#2)` starts opening entry #2 on a helper thread. When the engine finishes decoding
   entry #1 and #2 is open, #2's audio follows in the ring: through the same resampler when the
   source format matches, so there's no seam, else after flushing it. It marks the
   `PlaybackClock` at #2's first frame and keeps filling the ring buffer. If #2 isn't open yet,
   it follows as soon as it is (a gap only if #1 has played out by then).
2. When the callback's count of frames taken passes the mark, the engine emits
   `Advanced{from: #1, to: #2, duration}`.
3. `PlaybackController` advances `PlayQueue` and sends `SetNext(#3)`.
4. The UI and MPRIS update.

The device plays at the track's rate when it can (step 22c), so sap resamples only what the device
can't play. Tracks at the same rate, as an album's almost always are, stay gapless. When the next
track's rate differs and the device can play it, the engine lets the current track play out and
reopens the device at the new rate: a short gap where the rate changes, usually between albums,
rather than resampling the rest of the queue.

Until #2 is heard, #1 can still be moved: a seek, a lost device, or a `SetNext` naming another
track (or none) brings #1 back as the decoded track, from where it's heard, and #2 is opened again
(or dropped). For a changed `SetNext` that's seamless, except that a device callback in the
moment between reading the position and clearing the ring is heard twice: a period at most, and
only when the queue changes in the last moments of a track. A track that can't seek can't be
brought back, so #2 stays.

**Add a folder source**

1. In Sources, `a` returns `Intent::OpenPicker(PickerRequest { purpose: AddSource, start })`.
   The `Screen` takes it and opens a `FilePickerView` over Sources.
2. `⏎` on a directory finishes the picker; the screen closes it and gives the app
   `Intent::Picked { purpose: AddSource, path }` (`Esc` just closes it).
3. The executor sends `LibraryCommand::AddSource { spec: SourceSpec::Folder(path), merge }`.
4. The service validates nesting, inserts the source (at the bottom of the priority order), and
   starts a scan.
5. As each batch of tracks is committed, the `Deduplicator` re-ranks the affected identity groups
   in the same transaction. The service emits `ScanProgress` events, which update the source's row
   and the tab-bar status, then `Changed`, which makes views re-query. A track that gained a better
   copy keeps its place in the Library; only its format changes.

**Switch display mode (`Ctrl-F`)**

1. The App asks `TerminalSession` to switch, passing the `ArtworkCache` as its `ScreenHook`.
   From full screen to inline: the hook deletes kitty images, the alternate screen is left (the
   shell screen comes back, with the cursor where the inline viewport was), the terminal is
   rebuilt with `Viewport::Inline(player + help height)` at the cursor, and the hook drops the
   cached kitty protocols. From inline to full screen, the inline viewport is cleared first.
2. The `Screen` re-lays out for the new mode.
3. A full redraw follows.

Playback isn't affected, because the engine never knew the display mode changed.

### 4.7 Data model (SQLite)

```mermaid
erDiagram
    sources ||--o{ tracks : supplies
    artists ||--o{ albums : "album artist"
    albums ||--o{ tracks : contains
    tracks ||--o{ track_artists : credits
    tracks ||--o{ track_genres : "genre of"
    artists ||--o{ track_artists : "credited on"
    sources {
        int id PK
        text kind "folder (v1)"
        text name "display name"
        text location UK "path or URI"
        int priority "list order, tie-breaker"
        text settings "kind-specific JSON"
        int added_at
        int last_scan_at
        text status "ok | scanning | missing | error"
    }
    artists {
        int id PK
        text key UK "normalized name"
        text name
        text sort_name
        text image_path "NULL until searched, empty for none"
    }
    albums {
        int id PK
        text key UK "album identity"
        int artist_id FK
        text title
        text sort_title
        text title_key "normalized title, for same-titled albums"
        text edition "nullable"
        int year
        text art_path "image or audio file, nullable"
        text art_source "file | embedded | none, NULL until searched"
        text mb_release_group_id "nullable"
    }
    tracks {
        int id PK
        int source_id FK
        int album_id FK
        text locator UK "path or URI"
        text directory
        int mtime
        int size
        text identity_key "nullable, indexed"
        text recording_id "MusicBrainz"
        int quality "sortable QualityScore"
        int preferred "1 = shown in Library"
        text title
        text artist
        text album_artist
        text edition
        text genre "the genres joined with ; "
        int year
        int track_no
        int track_total
        int disc_no
        int disc_total
        int duration_ms
        text codec
        text bitrate_mode
        int bitrate_kbps
        int sample_rate
        int bit_depth
        int channels
        real rg_track_gain
        real rg_album_gain
        real rg_track_peak
        real rg_album_peak
    }
    track_artists {
        int track_id FK
        int artist_id FK
        int position "order within the tag"
    }
    track_genres {
        int track_id FK
        int position "order as read"
        text name
    }
    playlists {
        int id PK
        text kind "m3u or filter"
        text path UK "the file, for a kind with one"
        text name "its own name, for a kind with no file"
        int added_at
    }
    filter_history {
        int id PK
        text query
        int used_at
    }
```

- `tracks` stores every field of `Track` (the diagram shows the main ones), so a track is
  rebuilt from its row without reading the file. Tables are `STRICT`. Times are nanoseconds
  since the Unix epoch. Paths are `TEXT`, so a file whose path isn't UTF-8 is skipped and
  counted by the scanner.
- Artists and albums have a unique `key`: the normalized name and the album identity below. The
  same artist or album from two sources is one row.
- `playlists` lists every playlist the Playlists view shows (§3.8). An `m3u` or `filter` row has
  its `path` and no `name` (the file's name is used); the kind comes from the file's extension
  when it's added (`.flt` is `filter`). A kind without a file would keep its own `name`, with
  what defines it in columns of its own.
- `track_genres` holds each of a track's genres (§3.6, *Genres*), for the filter to match one at
  a time; its rows go with their track (`ON DELETE CASCADE`). `tracks.genre` keeps them joined
  with `; `, which splits back into the same list since no genre holds a `;`, so a track is
  still rebuilt from its row alone, and sorting needs no join. There's no shared `genres` table
  while nothing lists genres; a Genres view would add one.
- Editions (§3.6, *Editions*): `tracks.edition` as read and `albums.edition`, which is part of
  the album's key. `albums.title_key` is the normalized title, indexed with `artist_id`, so a read
  can tell whether another album of the artist has the same title (`AlbumRow::title_shared`, and
  `Track`'s, like `multi_disc`).
- **Migrations.** The schema version is tracked with `user_version` through
  `rusqlite_migration`. Each release that changes the schema adds one migration from the release
  before it, and released migrations are never edited. While developing, a schema change is a new
  migration, so a development database keeps upgrading. Before a release, the migrations added
  since the last release are squashed into one; a development database made since then is
  rebuilt. The first release's schema is `0001`. A migration that adds something only a file can
  supply sets the `mtime` of the tracks concerned to -1, a time no file has, so the next scan
  reads those files again.
- `PRAGMA journal_mode=WAL`, `foreign_keys=ON`. Write transactions begin `IMMEDIATE`: with two
  writers (the service and a scan), a transaction that read before its first write would
  otherwise fail at once with `SQLITE_BUSY_SNAPSHOT` instead of waiting.
- Indexes on `tracks(album_id, preferred)`, `track_artists(artist_id)`, `tracks(source_id)`,
  `tracks(identity_key)`, `tracks(copy_group)`, `tracks(genre)`, `tracks(year)` and
  `albums(artist_id, title_key)`, which also serves lookups by `artist_id`. Case-insensitive
  comparisons use `COLLATE NOCASE`. There's no index on `tracks(preferred)` alone: it matches
  nearly every track, and with no statistics SQLite chose it for one artist's queries, reading
  the whole library (step 46c, F1). Tests check the plans of the queries for one artist and one
  album.
- **Sorting** happens in `ReadConn` after the query, not in SQL. Each row's key (`SortKey`) is
  computed once from the sort tag, or from the name without an ignored article, so changing
  `library.ignore_articles` needs no rebuild of stored keys. Keys follow `natural_cmp`'s order with
  case and accents folded (NFD, combining marks dropped), so *Émilie Simon* sorts with the Es.
  Letters that aren't an accented base letter (`ø`, `æ`, `ß`) are kept, and there is no
  locale-specific collation. Comparing keys is a byte comparison: 100,000 names sort in about
  30 ms, against about 200 ms with `natural_cmp` per comparison.
- **Album identity** spans sources, so the same album from two sources merges (§3.10). It's the
  MusicBrainz release-group ID when present. Otherwise it's the normalized (album artist, album
  title), split by year when copies carry different years. Either way the edition is part of it. That keeps two albums called
  *Greatest Hits* by different artists apart, and keeps Peter Gabriel's four self-titled albums
  apart, while the FLAC and MP3 copies of one album merge.
  - **An album's year is its latest track's.** An album comes out no earlier than its newest
    song, and a compilation's tracks often carry each song's own year: *Who Made Who* has tracks
    from 1976 to 1986 and is one album of 1986. The year is worked out per album as §3.6's
    fallbacks see it (the tracks with the same album title in one directory), and each track
    keeps its own year for filters.
  - **Each edition is an album.** A release group holds every edition of an album, so the
    original and its remaster would otherwise merge, and §3.10 would hide one's tracks behind the
    other's. A track joins only an album of its own edition (normalized; no edition matches only
    no edition), by either path below. A retagged edition moves the track like a retagged album
    artist.
  - **Precisely:** a track joins the album with its release group, album artist and edition; else one
    with its (album artist, title, edition) whose year is equal to its album's year or unknown on either side (equal
    preferred) and whose release group doesn't differ; else a new album. A copy without a year
    joins its album, and an album fills in a year or release group it lacked. When a directory
    is rewritten (a later track added, say), its tracks move to the album of the new year and an
    emptied album is removed.
  - **An album stays with its artist.** A release group joins copies whatever their titles
    (*Abbey Road* and *Abbey Road (Remastered 2009)*), but not across album artists: a retagged
    album artist, in sap or another tagger, moves the album, and the emptied one is removed.
    Copies whose album artist is spelled differently are two albums, as they're two artists.
  - **An album's title follows its tracks.** Once no track carries an album's title any more
    (retitled on every track, the case fixed, or the first copy's source removed), it takes the
    most common of its tracks' titles, the first added on a tie, with that title's sort title.
    It keeps its id, so its art stays. This runs after a scan, an edit or a reread has put all
    its tracks, beside the removal of emptied albums, not per track.
  - **Trade-off:** two same-titled albums by one artist kept loose in one directory are one
    album.
  - The `albums.key` (artist, title, year, release group, edition) only keeps rows unique. The
    edition comes last and only when there is one, as in the tracks' identity key, so keys
    stored before editions stay valid.
  - **An edition's spelling follows its tracks** as the title does: copies join by normalized
    edition, so once no track carries the album's spelling, it takes their most common one.
- **Duplicates:** every file is a row in `tracks`. Copies are grouped by §3.10's rules (identity
  key, numbers, duration and MusicBrainz recording), and exactly one per group has
  `preferred = 1`; every copy in a group of two or more has the preferred copy's id in
  `copy_group`, which the alternates count uses. Library queries add `preferred = 1` (unless
  `library.duplicates = "all"`), so alternates cost nothing at browse time.
- **Re-ranking** is built into `WriteConn`: each change records the identity keys it touches (old
  and new, so a re-tagged file leaves its group) and the rows it writes (so a file that loses its
  key is shown again), and `commit` re-ranks just those groups. Copies always share a key, so a
  group never reaches past the rows with its key. Scans, source removal
  and merges all stay consistent without calling anything extra. Tag completeness (§3.10 step 5)
  counts artwork as absent for every copy, since embedded art isn't known while scanning.
- **Artists:** `albums.artist_id` is the album artist, resolved with the fallbacks in §3.6
  (*Various Artists* is an ordinary row). `track_artists` has one row per credited artist value on
  a track. It backs the track-artist view and `artist=` filters. The `artist` and `album_artist`
  text columns keep the tags as written, for display.
- Counts in list rows (albums per artist, tracks per album) come from aggregate queries over the
  current filter, not stored columns, so they're always consistent with the filter bar.

### 4.8 Files on disk (Linux)

| Path | Contents |
|---|---|
| `~/.config/sap/config.toml` | User configuration |
| `~/.config/sap/themes/*.toml` | User themes |
| `~/.local/share/sap/library.db` | Library database (+ `-wal`, `-shm`) |
| `~/Music/Playlists/*.m3u8`, `*.flt` | Default playlist directory (`playlists.dir`). Falls back to `~/.local/share/sap/playlists/` when there's no system music folder. |
| `~/.local/state/sap/preferences.toml` | Preferences, saved after every run |
| `~/.local/state/sap/session.toml`, `queue.m3u8` | Restorable session, saved after runs without paths |
| `~/.local/state/sap/sap.log` | Log (`SAP_LOG=debug` or `-v` for more). Set aside as `sap.log.1` at startup once it reaches 8 MB. |
| `~/.cache/sap/art/` | Thumbnails, of cover files and embedded art alike, which MPRIS's `artUrl` points to, at most `library.art_cache_size`, least recently used evicted first. Safe to delete. |

The `XDG_*` variables are honored. `SAP_CONFIG_DIR` overrides the config directory. On macOS and
Windows the `directories` crate supplies the native equivalents. The state directory falls back to
the local data directory where the platform has none.

### 4.9 Error handling and logging

- Lower-level crates return typed errors (`thiserror`). The binary uses `anyhow` with context at the
  composition layer.
- **Per-item errors never abort the operation that contains them:**
  - A corrupt file during a scan is logged, counted ("3 files skipped"), and the scan continues.
  - An undecodable track during playback produces a toast and a skip to the next track.
- **Fatal startup errors** (unopenable DB, no audio device) are printed in plain text *before* the
  TUI starts. An audio device failure while running shows a persistent status ("Audio device lost
  — retrying") and the engine retries with backoff.
- Logging uses `tracing` to a file. Nothing is ever written to stdout or stderr while the TUI is
  active. By default sap's own crates log at `info` and everything else at `warn`. Each `-v`
  raises sap's level (`debug`, then `trace`). `SAP_LOG` takes `tracing` target directives (such
  as `warn,sap_library=trace`) and replaces the default, and an invalid value is logged and
  ignored. The `sap_timing` target logs frame timings (§7.7). It's off unless `SAP_LOG` turns it
  on: `-v` doesn't. A panic hook restores the terminal, writes the panic and backtrace to the log, and
  prints a short message with the log path.

### 4.10 Sources: designed for more than folders

v1 has one source kind, but the rest of the app is written against three small ports. Adding a
kind (DLNA/UPnP, an internet service) means adding an adapter in `sap-library::sources` and
nothing else.

| Port | Responsibility | Folder implementation (v1) |
|---|---|---|
| `SourceProvider` | Describes the source (kind, location, capabilities). Lists its items with a change token each, for incremental rescans, plus what it skipped and why. Reads an item's metadata into a `Track`. Artwork is added with the art resolver (step 18). | Walks the folder with 8 threads (one round trip per directory on a network mount, so parallelism is what makes a cold listing fast): files with an audio extension (the tag reader then goes by contents), skipping hidden entries such as macOS `._` files. Only audio files, links and directories are `stat`ed. Follows symlinked directories in sorted rounds after the real tree, each directory once by device and inode, so locators are stable. Unreadable entries, dangling links, repeat links and non-UTF-8 paths are skipped and reported. Change token = size + mtime. lofty for tags. |
| `StreamOpener` | Opens a `Locator` as a `MediaStream` (read and seek, `is_seekable`, `byte_len`: the shape of symphonia's `MediaSource`) for the decoder | `std::fs::File`, for any local file |
| Capabilities | What the UI may offer: `seekable`, `known_durations`, `offline_ok`, `can_write_tags` (§4.11) | All true |

How the rest of the app stays independent of source kinds:

- **Tracks are identified by (source, `Locator`), never by a bare path.** Queue entries, playlists
  and the session store locators. M3U stores paths for files and URIs for anything else, which the
  format already allows.
- **The audio engine decodes whatever stream the opener returns.** A non-seekable stream disables
  seeking for that track. An unknown duration replaces the progress bar with elapsed time.
- **The UI asks about capabilities, not kinds.** For example, "rescan" means "sync" for a
  remote source, and tag editing is offered only where tags can be written.
- **Duplicate resolution works on tags and audio properties**, not on where a file lives. A local
  FLAC naturally outranks the same track streamed as MP3 from a server, and source priority lets
  you prefer local copies when quality ties.
- **Adding a source when more than one kind is registered shows a kind menu first.** Each kind
  supplies its own "add" flow: folder picker, server discovery list, or URL prompt.

Likely future kinds, to check the abstraction against:

- **DLNA/UPnP media servers:** browse the ContentDirectory service, stream over HTTP with range
  requests (seekable).
- **Internet radio:** a list of stream URLs. Live and non-seekable, with metadata from ICY headers.
- **Subscription streaming services** are a much bigger step (accounts, DRM) and aren't a design
  target.

### 4.11 Writing tags

The tag dialogs (§3.6a) build a list of edits; the library service writes them. v1's choices
(the library thread, rows rebuilt from files, size and mtime per file) keep it contained.

- **The edits:** `TagEdit` (in `sap-core::model`) is a field and what to do with it: set it to
  these values, or remove it. The fields are `Title`, `Artist`, `Artists`, `AlbumArtist`, `Album`,
  `Edition`, `Genre`, `Year`, `TrackNumber`, `TrackTotal`, `DiscNumber`, `DiscTotal`. A track edit is its
  `TrackId` and its edits; an album edit is the same edits for each of its tracks. An artist
  rename works per track too: the service finds every track with a value equal to the name (by
  the artists' `key`), and replaces just that value, keeping the others and their order. The
  service adds each track's copies (`copy_group`).
- **Writing (`sap-library::tags::TagWriter`):** lofty reads the file as its own format, and
  each edit changes only its field's items in the file's own tag type: Vorbis comments by name,
  ID3v2 frames, MP4 atoms. A field is found by lofty's key mapping, the one the reader goes
  through, so every name a format gives it goes (ID3's `TPE2` and `TXXX:ALBUMARTIST` are both the
  album artist). Every other item, the pictures and everything outside the tag are written back as
  lofty read them. lofty's generic tag (`SplitTag`/`MergeTag`) isn't used: it rewrites every
  field, turning `TRCK=01/12` into `1/12`, splitting `TRACKNUMBER=1/3` and dropping a Vorbis
  `ENCODER` comment.
  - **Read as written:** strictly, so a file lofty could only read by skipping what it doesn't
    understand is refused (writing it back would leave that out), and without lofty's implicit
    conversions (ID3v2.3 frames upgraded to 2.4's, MP4's numbered `gnre` genre made a `©gen`).
    ID3v2.2 can't be written back as itself, so it's refused too.
  - **An edited field keeps its form:** a Vorbis comment its place and name as spelled
    (`title` stays lowercase), an ID3 text frame its encoding when the text still fits it. A
    number or total is rewritten with its partner, and only when one of the two is edited. A
    new genre in an MP4 also removes the numbered `gnre` atom.
  - **FLAC:** lofty writes the comment block and pictures after the file's other metadata blocks
    (seek table, cue sheet and the rest, kept in order), and no comment block when no comments
    are left.
  - **The other tags** (ID3v1 or APE beside an MP3's ID3v2, RIFF INFO in a WAV, AIFF text
    chunks, an ID3v2 tag in a FLAC file): the main tag always gets the edit, made if the file has
    none, and each other tag that already holds the field gets it too, so a player that reads
    only that tag sees the fix. Nothing new goes into them. They keep one value per name, so
    several are joined with `; `; ID3v1 cuts text to its 30 bytes and keeps only a genre on its
    list. A cleared field goes from all of them, or the reader would fall back to an old value.
    A pair edited in the main tag takes the half it lacks from them, as the reader does, so a new
    total in a WAV whose number is only in RIFF INFO keeps that number.
  - **ID3v2.3 stays 2.3** (lofty's `use_id3v23`); otherwise lofty would write 2.4, which some
    players and car stereos don't read.
  - **Numbers:** track and disc numbers go where the format keeps them: ID3 `TRCK`/`TPOS` as
    `n/N`, MP4's `trkn`/`disk` pairs, Vorbis comments as separate `TRACKNUMBER` and
    `TRACKTOTAL`. Removing a number keeps its total, and the other way round.
  - **Year:** the reader takes it from the first of four date tags (original release, recording,
    year, release) that has one. Saving a year writes it to that date only, in each tag: the
    others may be right as they are (a reissue's original release date beside its recording
    date). A full date keeps its month and day when its year is unchanged, and becomes just the
    year otherwise. A file with none gets the recording date (ID3 `TDRC`, or `TYER` in 2.3;
    Vorbis `DATE`; MP4 `©day`). Removing the year removes all four, or the reader would take the
    year from the next. An ID3 date is a timestamp frame, which lofty
    writes as 2.3's `TYER`; a changed 2.3 recording date also loses its `TDAT` and `TIME`, the
    day and time of the old one.
  - **Multiple values** are written the way the format keeps them: repeated Vorbis comments and
    APE items, ID3v2's null-separated values (lofty writes them in 2.3 too), several MP4 atoms.
    A 2.3 genre is the exception: lofty would write several as `(Rock)Blues`, the form of ID3v1
    genre numbers, which other players show as it is, so they're one value joined with `; `.
    Genres read from one joined value (§3.6, *Genres*) are written as separate values too, once
    the genre is edited: a 2.3 tag's `Rock/Blues` becomes `Rock; Blues`, which reads back the
    same. An unedited genre isn't touched.
  - **Edition:** lofty has no key for it, so it's written as the reader reads it (§3.6,
    *Editions*): `EDITION` in Vorbis comments and APE, `TXXX:EDITION` in ID3v2, and
    `----:com.apple.iTunes:EDITION` in MP4, in the main tag and in each other tag that holds it.
    Emptied, it's removed from all of them.
  - **Credited artists:** an Artist edit also rewrites an `ARTISTS` tag that held the same values
    as the old Artist, so the two stay in step; one that differed was its own row in the dialog.
- **Writing only the tag's bytes:** an edit writes as little of the file as it can, on any
  filesystem. A network mount (sshfs, NFS, SMB) moves every byte read or written, and a local
  disk still writes them: copying an 8 MB track and rewriting it took 1.6–3.1 s over sshfs, where
  rewriting just its tag took 30–55 ms (measured 2026-11-19). In order:
  1. **In place.** lofty writes with `shift_data(false)` (a patch in `shumatech/lofty-rs`). A
     new tag that fits the old one's space with its padding is written over it, the padding
     taking up the difference: FLAC's padding block, ID3v2's padding, an MP4 `free` atom beside
     `ilst`. A tag at the end of the file (an MP4 whose `moov` is last, ID3v1) is rewritten to
     the end, the file growing or shrinking there. Nothing after the tag moves, so the audio is
     neither read nor written and a track that's playing keeps playing. The MP4 writer reads
     and writes only `moov`. Not synced: nothing depends on it reaching the disk first, and on
     a network mount the sync is another round trip.
  2. **Rewritten.** When the tag would have to move what follows it, lofty writes nothing and
     says so with the splice it would make (a `WouldShiftError`: the range and what replaces
     it). sap builds `.<name>.sap-tmp` beside the file from the part before, the new bytes and
     the part after, copying the unchanged parts with `copy_file_range` (which NFS 4.2, SMB3,
     btrfs and XFS do without the data passing through sap; sshfs doesn't), and finishes the
     write on it: the tags before the splice are already as wanted, so only those after it are
     written, and one of those that doesn't fit either is moved within the copy (a FLAC file's
     comments after an ID3v2 tag that grew). Then it syncs the copy, gives it the original's
     permissions and renames it over the original. A failed rewrite leaves the original as it
     was (bar a tag in front that fit and was written first), and a playing track keeps playing
     from the old file. Hard links and extended attributes don't survive the rename.
  3. **Whole-file writers.** lofty's Ogg, WAV and AIFF writers, and its APE writer (an MP3 with an
     APE tag), read the whole file and write all of it back, so those files are written as before:
     a copy, lofty on the copy, the rename.
  - **Padding** follows Mutagen's rule (Picard's tag library): a tag that's rewritten gets 1 KiB
    plus 0.1% of the file, so the file's next edits fit in place. Padding already there is kept
    however large: trimming it would mean a rewrite.
  - **Measured** over sshfs (2026-11-19): an edit to a 5–10 MB M4A took 0.75–1.4 s through a
    copy and takes 26–55 ms in place, growing at the end included. A 35 MB FLAC took 4.5 s for
    an edit that fit (12.4 s for one that didn't) and takes 9–28 ms (4.2 s rewritten, the copy
    passing through sap).
  - **Unchanged bytes aren't written:** a tag that comes out as the file already has it (a
    rename that changes nothing in it) leaves the file alone.
  - **The risk accepted:** an in-place write that's cut off (a crash, a dropped mount) can leave
    that file's tag damaged; its audio isn't touched. Libraries are backed up and it's rare, so
    there's no journal of the old bytes (decided 2026-11-19). This is how Picard (Mutagen),
    foobar2000 and Mp3tag write a tag that fits.
- **The library:** `LibraryCommand::WriteTags(Vec<TrackEdits>)` is a job in the queue scans
  wait in, on the job thread, so it never runs beside a scan (which could write back an older
  reading of a file it just edited); cancelling scans leaves it. The edits are planned first
  (each track with its copies; a rename as each track holding the name), then each directory in
  turn: its files are written outside any transaction (a network mount can be slow), read back
  through the source's provider, and the directory is rewritten as a scan rewrites one
  (`put_directory`: album artists, album grouping and years re-resolved over the directory,
  duplicates re-ranked at commit) in one transaction, with each file's new size and mtime, so
  the next rescan skips it. A failure stops only its file. Events: `TagsProgress{total, done}`,
  then `TagsWritten{written, failed}` (each failure with its file and why), then the usual
  `Changed` when anything was written.
- **The UI after a change:** the Library reads again, as after a scan, and moves its highlight to
  the album and artist the first edited track is in now (after a rename, to the artist with the
  new name). On every `Changed` (a scan's too) the
  app reads the queue's library tracks again by id, so the queue and the player show what the
  library has.
- **Capabilities:** a source reports `can_write_tags` (true for folders). The UI offers editing
  only where it's true, so a future DLNA source simply doesn't show it: `LibraryRead::edit_reach`
  says whether the tracks' sources can write tags, and how many files (copies included) an edit
  writes, for the dialog's footer. `LibraryRead::artist_usage` does the same for a rename,
  counting only the tracks whose tags name the artist (none for a made-up one), and
  `LibraryRead::artist_named` finds the artist a new name would merge with.
- **Scanning:** files edited outside sap are picked up by an ordinary rescan. `F` (full rescan)
  remains for tools that preserve mtimes.

---

## 5. Third-party crates

Selection criteria, in order:

1. Fit for the requirement.
2. Maintenance and popularity (downloads, dependents, recent releases).
3. Pure Rust where it doesn't compromise 1 (simpler cross-compiling, no system packages).
4. License compatible with permissive distribution (MIT/Apache-2.0/MPL-2.0).

Versions are current as of this writing and will be pinned in `Cargo.lock`.

### 5.1 Summary

| Area | Crate | Version | License |
|---|---|---|---|
| TUI framework | `ratatui` | 0.30 | MIT |
| Terminal backend | `crossterm` | 0.29 | MIT |
| Terminal images | `ratatui-image` (no default features) | 11 (12 when stable) | MIT |
| Image decode/resize | `image` (`jpeg`, `png`, `webp`) | 0.25 | MIT/Apache-2.0 |
| Terminal probe I/O (Unix) | `rustix` (`event`, `termios`) | 1 | MIT/Apache-2.0 |
| Text input | `tui-input` | 0.15 | MIT |
| Fuzzy matching | `nucleo-matcher` | 0.3 | MPL-2.0 |
| Audio decoding | `symphonia` | 0.6 | MPL-2.0 |
| Opus decoding | `symphonia-adapter-libopus` | 0.3 | MIT/Apache-2.0 (libopus: BSD) |
| Audio output | `cpal` (fork: `shumatech/cpal`, branch `pipewire-node-rate`, until a release has upstream's fix) | 0.18 | Apache-2.0 |
| Resampling | `rubato` | 5 | MIT |
| Real-time ring buffer | `rtrb` | 0.4 | MIT/Apache-2.0 |
| Tags | `lofty` (fork: `shumatech/lofty-rs`, branch `skip-cover-art`, until upstream has it) | 0.25 | MIT/Apache-2.0 |
| SQLite | `rusqlite` (`bundled`) | 0.40 (0.41 once `rusqlite_migration` supports it) | MIT |
| Migrations | `rusqlite_migration` | 2.6 | Apache-2.0 |
| Media controls / MPRIS | `mpris-server` (on `zbus`) | 0.11 | MPL-2.0 |
| Directory walking | `walkdir` | 2.5 | MIT/Unlicense |
| Parallelism | `rayon` | 1.12 | MIT/Apache-2.0 |
| Channels | `crossbeam-channel` | 0.5 | MIT/Apache-2.0 |
| Config | `serde`, `toml`, `humantime-serde`, `serde_ignored` (and `humantime` itself in `sap-ui`, for durations typed in Settings) | 1 / 1.2 / 1.1 / 0.1 (2.4) | MIT/Apache-2.0 |
| Config writing (Settings) | `toml_edit` | 0.25 | MIT/Apache-2.0 |
| Platform dirs | `directories` | 6 | MIT/Apache-2.0 |
| CLI | `clap` (derive) | 4.6 | MIT/Apache-2.0 |
| Logging | `tracing`, `tracing-subscriber`, `tracing-appender` | 0.1 / 0.3 / 0.2 | MIT |
| Errors | `thiserror`, `anyhow` | 2 / 1 | MIT/Apache-2.0 |
| Signals | `signal-hook` | 0.3 (crossterm's, so it builds once) | MIT/Apache-2.0 |
| Unicode text | `unicode-width`, `unicode-segmentation`, `unicode-normalization` | 0.2 / 1.13 / 0.1 | MIT/Apache-2.0 |
| Misc | `rand`, `lru`, `pathdiff` | 0.10 / 0.18 / 0.2 | MIT/Apache-2.0, MIT |

### 5.2 Justifications and alternatives

#### TUI and terminal

**`ratatui`.** The TUI framework.
- *Why:* The de facto standard Rust TUI library, actively maintained, with a large widget
  ecosystem. It supports immediate-mode rendering and both `Viewport::Fullscreen` and
  `Viewport::Inline(n)` natively. Inline viewports are what make the inline-mode requirement straightforward. `TestBackend` enables
  snapshot testing.
- *Alternatives:*
  - `cursive`: retained-mode, callback-heavy, weaker inline support.
  - `tui-realm`: a component framework on top of ratatui. It adds a layer we'd rather own, since
    our component model is simple.
  - `iocraft`: React-like and appealing, but young with a small ecosystem.
  - `r3bl_tui`: opinionated, smaller community.

**`crossterm`.** The terminal backend.
- *Why:* Ratatui's default backend and cross-platform (Windows included). Supports raw mode, the
  alternate screen, mouse, bracketed paste, and kitty keyboard enhancement flags.
- *Alternatives:*
  - `termion`: Unix only, so it fails the cross-platform goal.
  - `termwiz` (from WezTerm): capable, but heavier and less common with ratatui.

**`ratatui-image`.** Terminal graphics.
- *Why:* Implements exactly the protocols we need (kitty, sixel, iTerm2). A `Protocol` is
  `Send + Sync`, so it can be encoded on a worker and cached, and the stateless `Image` widget
  draws it cheaply. Its kitty protocol uses Unicode placeholders, so images move with the text in
  inline mode. Building this ourselves would be weeks of protocol and edge-case work (tmux
  passthrough, kitty placement cleanup).
- *What we don't use* (step 3 findings):
  - Its terminal query (`Picker::from_query_stdio*`): when the terminal is slow or silent, its
    reader thread outlives the timeout, swallows a keypress and undoes raw mode. sap reuses its
    public query string and parser in its own probe instead.
  - Its halfblocks and chafa text rendering: sap's `TextArt` is close to chafa's quality without
    a C library.
- *Side effect:* inside tmux, creating any `Picker` runs `tmux set -p allow-passthrough on` for
  the current pane, which stays on after sap exits. It can't be avoided with version 11, so it's
  documented. sap's probe runs the same command before its query (§4.6), which needs passthrough
  to reach the terminal outside tmux.
- *Alternatives:*
  - `viuer`: prints images directly, so it doesn't integrate with ratatui's buffer or layout.
  - Hand-rolled protocol encoders: full control, significant effort and bug surface.
  - chafa for the text art, through `ratatui-image`'s `chafa-dyn` or `chafa-static`: rejected.
    `chafa-dyn` links libchafa at build time, so the binary won't start without it. `chafa-static`
    needs static libchafa and glib, which distributions like Arch don't ship. Loading it only when
    present would need our own `unsafe` bindings.

**`image`.** Decoding JPEG/PNG/WebP cover art and resizing.
- *Why:* The standard. ratatui-image already depends on it. Only the `jpeg`, `png` and `webp`
  decoders are enabled: the default features add many formats and an AVIF encoder whose
  dependency has a license cargo-deny rejects.
- *Alternatives:*
  - `zune-image`: faster decoders, less ubiquitous.
  - `fast_image_resize`: an optional speed-up for resizing many thumbnails. Revisit if profiling of
    art-heavy Library scrolling calls for it.

**`tui-input`.** Single-line text fields (filter bar, prompts).
- *Why:* Small, popular, backend-agnostic. Handles cursor movement, word deletion and Unicode.
- *Alternatives:*
  - `tui-textarea`: multi-line, more than we need.
  - Hand-rolled: easy to start, but the edge cases (grapheme deletion, wide chars) add up.
- *Use:* without default features (no backend); sap maps its own `KeyChord`s to its requests.

**`nucleo-matcher`.** Fuzzy matching for `/` quick-find.
- *Why:* The matcher from the Helix editor. Very fast, fzf-compatible scoring, returns match
  indices for highlighting, Unicode-aware. Lists of 50k+ entries (all tracks) still filter per
  keystroke.
- *Alternatives:*
  - `fuzzy-matcher` (skim): popular but older and slower.
  - `sublime_fuzzy`: simple, less maintained.
  - `nucleo` (full): adds a threaded worker we don't need at our list sizes.
- *Workaround:* 0.3.1's `Utf32Str::new` matches a string's raw bytes when every grapheme starts
  with an ASCII character (`e` and a combining accent), so match positions count bytes. sap builds
  the grapheme form itself.

#### Audio

**`symphonia`.** Demuxing and decoding.
- *Why:* Pure Rust, well maintained, and covers MP3, AAC-LC (MP4/ADTS), FLAC, ALAC, Vorbis, WAV,
  AIFF and CAF with accurate seeking, and trims encoder delay and padding for MP3 (LAME header),
  Vorbis and Opus. It doesn't for AAC in MP4: sap trims the padding itself, not yet the delay
  (§8.1). Pure Rust means no FFmpeg or GStreamer system
  dependency. Built with only these formats, plus its metadata readers so the probe steps over a
  leading ID3v2 tag rather than scanning through it (lofty reads the tags).
- *Alternatives:*
  - `gstreamer-rs`: supports everything, but it's a heavyweight system dependency and its own
    threading model, and harder to make gapless and position-accurate in our own engine.
  - `ffmpeg-next`: same system-dependency problem, licensing complexity.
  - `libmpv` bindings: a whole player in a box. Great results, but we'd be wrapping mpv rather than
    building sap, and inline-mode/engine control would be indirect.
  - Per-format decoders (`minimp3`, `claxon`, `lewton`): more integration work, inconsistent APIs.

**`symphonia-adapter-libopus`.** Opus.
- *Why:* Symphonia still has no native Opus decoder. This adapter registers a libopus-backed
  decoder into Symphonia's codec registry, so Opus in Ogg (and MKV/WebM) flows through the same
  pipeline. Its default `bundled` feature compiles libopus from source, so users need no system
  package.
- *Alternatives:*
  - `opus` / `audiopus` crates with our own adapter: viable fallback if the adapter stalls (it's a
    small trait implementation).
  - A pure-Rust Opus port: none is mature yet. We'll drop the adapter if Symphonia ships one.

**`cpal`.** Audio output.
- *Why:* The standard cross-platform audio I/O crate. Version 0.18 offers native **PipeWire** and
  **PulseAudio** hosts (features `pipewire`, `pulseaudio`) alongside **ALSA** and **JACK**
  (`jack`), which covers every Linux output in the requirements directly. It also provides
  CoreAudio and WASAPI for later. It gives us a raw callback, which we need for precise position
  and gapless output.
- *Fork:* until a release has it, sap uses `shumatech/cpal` (branch `pipewire-node-rate`: 0.18.2
  plus upstream's commit `ec35008`) through `[patch.crates-io]`. 0.18.2's PipeWire host doesn't set
  `node.rate` on its streams, so PipeWire resamples every stream to its clock rate instead of
  switching the device to the stream's rate (found in step 22c: a 48 kHz stream played at 96 kHz).
  The PulseAudio and ALSA hosts don't need it. Nothing in sap's tests notices if the patch is lost;
  the manual check is a DAC that shows its rate.
- *Alternatives:*
  - `rodio`: built on cpal and much easier, but its `Sink`/`Source` abstraction makes sample-exact
    track boundaries, accurate position and custom gain staging awkward. We'd fight it for gapless
    playback.
  - `kira`: game-audio oriented.
  - `pipewire-rs` / `libpulse-binding` directly: native but per-backend, so we'd reimplement what
    cpal already unifies.
  - `alsa` crate directly: same problem.

**`rubato`.** Sample-rate conversion.
- *Why:* cpal doesn't resample. sap opens the device at the track's rate when it can, but some
  devices can't play every rate (22.05 kHz, or 88.2 kHz on a PipeWire whose allowed rates leave it
  out), and a chained stream can change rate partway. rubato is pure Rust with high-quality sinc and
  fast polynomial resamplers, and it's widely used.
- *Alternatives:*
  - `samplerate` (libsamplerate bindings): C dependency.
  - `dasp`: basic interpolators, lower quality.
  - `speexdsp` bindings: C dependency.

**`rtrb`.** Decoder → callback transport.
- *Why:* A wait-free single-producer single-consumer ring buffer designed for real-time audio
  threads. No allocation or locking in the callback.
- *Alternatives:*
  - `ringbuf`: also good. rtrb's chunk API fits block copies slightly better.
  - `crossbeam::ArrayQueue`: MPMC and per-item, so more overhead per sample.

#### Library, metadata, storage

**`lofty`.** Reading (and later writing) tags.
- *Fork:* until upstream has it, sap uses `shumatech/lofty-rs` (branch `skip-cover-art`, based on
  0.25.5) through `[patch.crates-io]`. With `read_cover_art(false)`, upstream still transfers every
  cover except FLAC's (ID3v2 reads picture frames to discard them, MP4 reads the whole `ilst`); on a
  network share that was over half of what a scan read. The fork seeks over them for ID3v2 (MP3,
  WAV, AIFF) and MP4. Ogg is not done yet. A sap test fails if the patch is lost.
- *Why:* One pure-Rust API across ID3v1/v2, APE, Vorbis Comments (FLAC/Ogg/Opus), MP4 ilst, RIFF
  INFO and AIFF. Also gives audio properties (duration, bitrate, sample rate, bit depth, channels)
  and embedded pictures, without decoding. Actively maintained, and supports writing, which tag
  editing uses (§4.11).
- *Alternatives:*
  - `id3` + `metaflac` + `mp4ameta` + `ogg` metadata: several crates, several APIs.
  - Symphonia's metadata: read-only, and it requires probing through the decoder stack. Slower for
    scanning.
  - `taglib` bindings: mature, but a C++ dependency.

**`rusqlite` with `bundled`.** SQLite access (a requirement).
- *Why:* The standard, thin and synchronous SQLite binding. Fits our threaded design. `bundled`
  compiles a known SQLite version in, so there's no system version skew, and FTS5 is available if
  wanted later.
- *Alternatives:*
  - `sqlx`: async-first, so it would pull in an async runtime for no benefit.
  - `diesel`: compile-time ORM. Heavy for about 6 tables and dynamic filter queries.
  - `sea-orm`: async, heavier still.
  - `limbo`/`turso`: a SQLite rewrite, not yet proven.

**`rusqlite_migration`.** Schema migrations.
- *Why:* Tiny, uses `PRAGMA user_version`, migrations are plain SQL strings checked in tests.
- *Alternatives:*
  - `refinery`: more features (file-based, multi-DB) than we need.
  - Hand-rolled `user_version` switch: possible, but the crate costs almost nothing.
- *Cost:* it holds rusqlite at 0.40, whose bundled SQLite has RUSTSEC-2026-0459 (stale memory
  from a crafted database and `-wal` pair). sap only opens its own database, so `deny.toml`
  ignores it until rusqlite_migration supports 0.41. If that drags on, the hand-rolled switch is
  the way out.

**`walkdir` + `rayon`.** Scanning.
- *Why:* walkdir is the canonical recursive walker (symlink-loop safe, sorted output). Tag reading,
  not walking, is the bottleneck, so we fan out file reads with rayon's `par_iter` and keep DB
  writes on one thread.
- *Alternatives:*
  - `jwalk`: parallel walking, but its maintainer now points to other projects.
  - `ignore`: parallel and .gitignore-aware. Gitignore semantics aren't wanted for music folders.
  - Tokio tasks: unnecessary async.

#### System integration

**`mpris-server`** (on `zbus`, pure Rust: no libdbus). MPRIS and the media keys on Linux.
- *Why:* All of MPRIS's player interface: every metadata field, `Seeked`, the loop status,
  Raise and Quit. Errors come back as results, so a missing session bus or a bus name already
  taken leaves sap running without media controls. MPL-2.0, which is per file and fine beside
  MIT.
- *Changed in step 42:* the design first chose `souvlaki` (`use_zbus`) for one API across Linux,
  macOS and Windows. Its zbus backend unwraps on its D-Bus thread, so no session bus, or a second
  sap taking the same name, panics there, and sap's panic hook would tear down the terminal while
  sap kept running. It also wakes every 10 ms to poll its channel, publishes only title, artist,
  album, art and length, and never sends `Seeked`.
- *Alternatives:*
  - `souvlaki`: cross-platform, but the above.
  - `zbus` directly: the same coverage, with the two interfaces written here (about 400 lines).
  - `dbus` crate: needs libdbus.

**`signal-hook`.** Graceful save on `SIGTERM`/`SIGHUP`, and suspend/resume for `Ctrl-Z`.
- *Alternatives:* `ctrlc` (SIGINT only). `nix` (broader than needed).

**`directories`.** Platform config, data, state and cache directories (C1).
- *Why:* Widely used. Implements the XDG Base Directory spec on Linux and native locations
  elsewhere. `UserDirs::audio_dir()` provides the "detected music folder" for first run.
- *Alternatives:*
  - `etcetera`: can force XDG-style paths on macOS. Worth revisiting if macOS users prefer
    `~/.config`.
  - `dirs`: the same author's lower-level API.
  - `xdg`: Linux only.

#### Configuration, CLI, diagnostics, utilities

- **`serde` + `toml` + `humantime-serde`.** TOML is the Rust ecosystem's config lingua franca and is
  pleasant to hand-edit. humantime lets users write `"10s"`. `serde_ignored` (dtolnay, tiny)
  reports the keys serde skipped, so unknown keys can warn instead of failing as
  `deny_unknown_fields` would. *Alternatives:* `figment` or `config`
  (layered config, more than we need); RON, YAML (`serde_yaml` is deprecated), or JSON (no
  comments).
- **`toml_edit`.** The Settings mode (§3.9a) writes `config.toml`, which people also edit by hand,
  so the write has to keep their comments, order and formatting and change only the keys that
  changed. `toml_edit` is the format-preserving document model from the same toml-rs project as
  `toml` 1.x, sharing its parser crates (`toml_parser`, `toml_datetime`), so it adds little to the
  build. *Alternatives:* serializing the whole `Config` with `toml` (loses every comment and the
  user's layout), or patching lines with string edits (breaks on multi-line arrays, inline tables
  and odd spacing).
- **`clap` (derive).** Standard, with shell completions
  (`clap_complete`) and man pages (`clap_mangen`). *Alternatives:* `argh` (smaller, fewer
  features), `lexopt` and `pico-args` (minimal, hand-written help).
- **`tracing` + `tracing-subscriber` + `tracing-appender`.** Structured, leveled, span-aware
  logging to a non-blocking rolling file. Spans make scan and engine timing easy to profile.
  *Alternatives:* `log` + `simplelog`/`flexi_logger` (simpler, no spans); `env_logger` (stderr,
  which a TUI can't use).
- **`thiserror` / `anyhow`.** Typed errors in libraries, contextual errors in the binary. The
  idiomatic split. *Alternatives:* `snafu` (more ceremony), `eyre`/`color-eyre` (nice reports,
  redundant here).
- **`crossbeam-channel`.** Bounded channels and `select!` (the engine waits on commands and timers).
  *Alternatives:* `std::sync::mpsc` (no `select!`), `flume` (comparable; crossbeam is more
  established).
- **`unicode-width` + `unicode-segmentation`.** Correct column widths and grapheme-safe ellipsis for
  CJK and combining characters. Both are already transitive dependencies of ratatui.
- **`unicode-normalization`.** NFKC normalization for duplicate-track identity keys (§3.10).
  *Alternatives:* `icu_normalizer` (part of ICU4X; heavier, worth it only if we adopt ICU collation
  for sorting).
- **`rand`.** The seed for the queue shuffle, which `sap-core` runs with a small seeded generator
  of its own so a seed always gives the same order (step 7). **`lru`.** Encoded-image cache.
  **`pathdiff`.** Relative paths in M3U.
- **Filter parser: no crate (hand-written).** The grammar is about a dozen productions. A
  hand-written lexer and recursive-descent parser gives the best error spans and "did you mean"
  suggestions with zero dependencies. *Alternatives:* `winnow`/`nom` (good for bigger grammars),
  `chumsky` (excellent errors, heavier), `pest` (separate grammar file).
- **M3U: no crate.** The format is trivial and the existing crates (`m3u`, `m3u8-rs`) are either
  unmaintained or focused on HLS streaming.

#### Development and test tooling

| Tool / crate | Purpose | Alternatives |
|---|---|---|
| `insta` | Snapshot tests of rendered screens and parser output | `expect-test` (inline only), `goldenfile` |
| `proptest` | Property tests (queue invariants, M3U and filter round-trips) | `quickcheck` (weaker shrinking) |
| `tempfile` | Temporary library and config directories in tests | `assert_fs` |
| `dhat` | Allocation counts in the work budgets (§7.7), in its testing mode | A hand-written counting allocator (needs `unsafe`) |
| `gungraun` | On-demand instruction-count benchmarks under Cachegrind (§7.7) | `divan`, `criterion` (wall-clock, so the results depend on the machine) |
| `perf` + `cargo-flamegraph` | Profiling the §7.7 workloads | `samply` |
| `cargo-nextest` | Faster, isolated test runner | `cargo test` |
| `cargo-llvm-cov` | Coverage | `tarpaulin` |
| `cargo-deny` | License, advisory, duplicate-dependency policy | `cargo-audit` (advisories only) |
| `cargo-fuzz` | Fuzzing the filter parser, M3U reader and tag reader (`fuzz/`, nightly) | `afl.rs` |
| `typos-cli` | Spell-check code and docs | — |

---

## 6. Build methodology

### 6.1 Layout and toolchain

```
sap/
├── Cargo.toml              # [workspace], shared [workspace.dependencies], lints, profiles
├── rust-toolchain.toml     # pinned stable channel + rustfmt, clippy
├── deny.toml               # cargo-deny policy
├── crates/
│   ├── sap/                # binary
│   ├── sap-core/
│   ├── sap-library/
│   ├── sap-audio/
│   └── sap-ui/             # assets/themes: the built-in themes (include_str!)
├── fuzz/                   # cargo-fuzz targets (a workspace member, built on nightly)
├── xtask/                  # cargo xtask: fixtures, fuzz, dist, completions/man pages
└── tests/fixtures/         # tiny tagged audio files, playlists, art images
```

- **Rust 2024 edition, stable toolchain**, pinned in `rust-toolchain.toml`. Declared MSRV is about
  the latest stable minus two releases, checked in CI.
- **Workspace-wide lints** in `[workspace.lints]`: `clippy::all` and selected `pedantic` lints
  denied in CI, `unsafe_code = "forbid"` everywhere except a possible small allowance in
  `sap-audio` (and preferably none).
- **`cargo xtask`** for project tasks, so contributors need nothing beyond cargo:
  - `xtask fixtures`: regenerates test audio (needs ffmpeg). The output is committed.
  - `xtask profile [workload [options]]` and `xtask perf [--against rev] [--tracks n]`: the
    performance tools (§7.7).
  - `xtask fuzz [target] [--time seconds]`: runs the fuzz targets (needs nightly and
    cargo-fuzz), 300 s each by default. The gate runs each for 10 s when nightly is installed.
  - `xtask dist`: release build, completions, man page, tarball (`target/dist`, with a `.sha256`).
  - `xtask ci`: runs the same checks as CI, locally.

### 6.2 Feature flags (binary crate)

| Feature | Default | Effect |
|---|---|---|
| `pipewire`, `pulseaudio` | on (Linux) | cpal native hosts |
| `alsa` | always (Linux) | cpal base host |
| `jack` | off | cpal JACK host (needs libjack). Packagers can enable it. |
| `opus` | on | libopus adapter (bundled build) |
| `mpris` | on (Linux) | MPRIS media controls (mpris-server) |
| `dist` | off | `sap::dist` and the `dist-assets` example: the shell completions and man page (`clap_complete`, `clap_mangen`) for `xtask dist` and packages. The binary doesn't use it. |

### 6.3 System dependencies (Linux)

- **Build:** `pkg-config`, `libasound2-dev`/`alsa-lib`, `libpipewire-0.3-dev` and `clang` (with
  the `pipewire` feature), `cmake` (bundled libopus), a C compiler (bundled SQLite). The
  `pulseaudio` feature needs no library: cpal's PulseAudio host speaks the protocol itself.
- **Optional:** `libjack-dev`.
- **None** for D-Bus (zbus is pure Rust).

### 6.4 Profiles and artifacts

- `dev`: dependencies optimized at `opt-level = 2`, so decoding and resampling are real-time-capable
  in debug builds. Our own crates stay at `opt-level = 0`. `split-debuginfo = "unpacked"` keeps
  debug info in the object files rather than in each of the many test binaries.
- `release`: `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, `panic = "unwind"` (the panic
  hook must run to restore the terminal).
- Release artifacts: Linux x86_64 and aarch64 tarballs (glibc), checksums, completions for
  bash/zsh/fish, and a man page, built by `cargo xtask dist` in the release workflow (§6.5) and
  attached to a GitHub Release (`github.com/shumatech/sap`).
- Packaging: AUR packages (primary, since development is on Arch): `sap`, built from the
  release's source, and `sap-bin`, from its tarballs. Each `PKGBUILD` is kept in its own AUR
  repository, not in this one. Otherwise
  `cargo install --locked --git https://github.com/shumatech/sap sap`, or `--path crates/sap`
  from a checkout. Not crates.io: the name `sap` is taken there, and the `[patch]` forks of
  lofty and cpal (§5.2) can't be published. `docs/RELEASING.md` is the release checklist.

### 6.5 Continuous integration

CI is GitHub Actions, on Linux only (Ubuntu 24.04), since sap targets Linux. Every push to `main`
and every pull request runs (`.github/workflows/ci.yml`):

1. `cargo xtask ci`, the same gate as before a local commit: `cargo fmt --check`, clippy with
   `-D warnings`, `cargo nextest run --workspace --all-features` (an unreviewed snapshot fails),
   the MPRIS tests on a private D-Bus session, the doc tests, the header check, `typos` and
   `cargo deny check`. The tools are pinned to the versions used locally. The fuzz targets are
   skipped there (no nightly toolchain); the local gate runs them when nightly is installed.
2. An MSRV build: `cargo check` of `sap` with the workspace's `rust-version`.

A `v<version>` tag runs `.github/workflows/release.yml`: `cargo xtask dist` on x86_64 and aarch64
runners (the tag must match the workspace's version), then a GitHub Release with both tarballs and
their checksums (§6.4).

The work budgets (§7.7) are ordinary tests, so they run with every push. The coverage report
(`cargo xtask coverage`) is informational and run locally. Longer fuzzing (`cargo xtask fuzz`)
and the instruction-count benchmarks run on demand only, never in CI.

---

## 7. Testing methodology

The architecture is built for testability. Pure logic lives in `sap-core`. Services sit behind
ports, so they can be faked. The UI is a function of state, rendered to a `TestBackend` buffer.
The layers below run from fastest and most numerous to slowest and fewest.

### 7.1 Unit tests (per crate, `#[cfg(test)]`)

- **`sap-core`:**
  - Queue operations: append, prepend, insert-next, move-block, remove, sort with each key, undo.
  - Next/previous resolution under each repeat mode.
  - Filter lexing, parsing, error spans and suggestions.
  - M3U read/write: relative/absolute/`file://`, CRLF and CR line ends, BOM, non-UTF-8 `.m3u`.
  - Ellipsis and width math with CJK and emoji.
  - Duplicate resolution: identity normalization (quotes, case, whitespace, NFKC), the
    MusicBrainz-ID override, the duration guard, and every row of the quality-ranking and
    worked-example tables in §3.10.
  - Duration and relative-time formatting.
  - Short and long format strings.
- **`sap-library`:**
  - Filter AST → SQL against an in-memory DB seeded by a builder (`LibraryFixture::new().album(…)`).
  - Art resolution order, with a temporary directory of cover files.
  - Tag normalization: "3/12" track numbers, multi-value genres (each format's separators, the
    names with a slash, repeats), dates.
  - Nested-folder rules.
  - Deduplicator: winner promotion when a source is removed, upgrade in place when a better
    source is added, albums merging across sources.
- **`sap-audio`:** channel mapping, gain ramps (no discontinuities), the clock's segment-marker
  math.
- **`sap-ui`:** keymap resolution and override merging, theme loading and `extends`, responsive
  layout rules at boundary sizes.

### 7.2 Property-based tests (`proptest`)

- **Queue invariants.** For any sequence of `QueueOp`s:
  - The multiset of tracks is preserved by moves and sorts.
  - The current entry's identity is preserved unless it was removed.
  - `undo` restores the exact previous state.
  - Selections stay in bounds.
- **M3U round-trip:** `read(write(x)) == x` for arbitrary paths and titles.
- **Filter parser:** never panics on arbitrary input. Pretty-printing an AST and re-parsing it
  yields the same AST.
- **Duplicate resolution:** for any set of copies, exactly one is preferred, and the choice
  doesn't depend on the order in which sources were scanned.
- **Text:** `ellipsize_*` output never exceeds the requested width and always splits on grapheme
  boundaries.

### 7.3 Snapshot tests of the UI (`insta` + ratatui `TestBackend`)

Each view and overlay is rendered at several sizes (40×12, 80×24, 120×40, 200×60) with seeded fake
data, and the buffer (text plus a compact style map) is compared to a reviewed snapshot. The style
map has a letter per cell (`.` for none) and a legend (`a: fg Cyan, bold`), so a snapshot shows
both what's drawn and how. This
covers:

- Both player layouts.
- All list entry styles.
- Empty states, long names and ellipsis.
- Missing metadata.
- Error and toast states.
- The `mono` and `default` themes.
- The narrow-terminal Library.

Artwork is rendered with a deterministic placeholder protocol in tests, so snapshots don't depend
on the terminal. The mockups in this document become the first snapshots, which keeps the design
and the implementation honest with each other.

### 7.4 Scenario tests (headless app)

An `AppHarness` builds the real `App` with fake services:

- `FakePlayer`: records commands, emits events on demand.
- In-memory `LibraryDb` with fixture data.
- `NoopControls`, a manual `Clock`, and a temporary config directory.

Tests drive it with key scripts (in `[keys]` syntax: `2 ctrl-f g g`) and assert on state, commands
sent, the terminal `Effect`s asked for, and rendered output:

```text
harness.keys("4 a")            → FilePicker open, filter = DirsOnly
harness.keys("↓ ↓ ⏎")          → LibraryCommand::AddSource(Folder("~/Music/Jazz"))
harness.event(ScanFinished)
harness.keys("1 → ⏎")          → queue = album tracks; FakePlayer got Load + SetNext
harness.snapshot("library_after_play")
```

These cover every flow in §3: quick-find, filter errors, block moves and undo, save-to-playlist
replace/append, the confirmations (removing a source, replacing a playlist), mode switching, and
session save/restore.

### 7.5 Integration tests

- **Scanner:** copy fixture files into a temporary folder source, then:
  - Scan and assert the DB rows.
  - Touch, modify, delete and add files, rescan, and assert the diff.
  - Unmount simulation (rename the folder) → tracks kept and marked missing.
  - Symlink loops and unreadable files are skipped and counted.
  - Two folder sources holding FLAC and MP3 copies of the same album: the Library shows one album
    with FLAC tracks. Removing the FLAC source brings back the MP3s without a rescan.
- **Audio engine** with `CaptureOutput`, a fake device that pulls samples as fast as possible into
  a buffer:
  - Every fixture format decodes, and the sample count matches the expected duration.
  - Gapless: A+B yields exactly `len(A)+len(B)` frames with no inserted silence, including across a
    44.1 → 48 kHz change.
  - Seeking lands within one decoder packet of the target.
  - Volume ramps are continuous.
  - `Advanced` fires at the boundary frame.
- **Playlists:** load, save and rename against a temporary playlist directory. Adding and
  removing rows. Missing entries.
- **MPRIS** (Linux, nightly): run under `dbus-run-session`, call `PlayPause`/`Next`/`Seek` through a
  zbus client (or `playerctl`), and assert that `FakePlayer` received them and the metadata
  properties match.
- **CLI:** `assert_cmd`-style tests of paths and `-` (stdin) against a temporary home.

### 7.6 Test fixtures

`tests/fixtures/audio/` holds about 1-second, low-bitrate clips (a few KB each) in every supported
format, with known tags, embedded art in some, and edge cases:

- No tags.
- Unicode tags.
- "n/N" track numbers.
- WAV tagged both ways: RIFF INFO, and the ID3v2 chunk most taggers write instead.
- VBR and CBR MP3.
- Mono.
- 24-bit/96 kHz FLAC.
- A misnamed extension.
- The same track in several formats and bitrates, for duplicate-resolution tests.

They're generated by `cargo xtask fixtures` with ffmpeg and tagged with an independent tool (so
lofty is checked against something other than itself), and committed, so CI needs neither tool.

### 7.7 Performance

Performance work is about how snappy sap feels: the time from a key to the frame that answers
it, and how little each frame costs the terminal. Times depend on the machine, so no test asserts
a duration. Instead there are three layers:

- **Profiling** finds what to improve. It runs locally, by hand.
- **Work budgets** catch regressions in the gate. They count work, so they give the same result on
  any machine, and they run on the stable toolchain.
- **Instruction counts** catch slowdowns in the hot paths. They run on demand only (Linux, under
  valgrind), never in the gate or in CI.

#### Workloads

All three layers use the same scenarios, so a profile, a budget and a benchmark describe the same
thing. A workload is a key script (§7.4) run by `AppHarness` against its real `LibraryDb`, filled
by a seeded synthetic-library generator at 10k and 100k tracks (`LibraryFixture::synthetic`). As
in the run loop, each event is followed by a frame when the app is dirty, drawn through ratatui's
crossterm backend into a byte counter, so the escape sequences are made and counted as a terminal
would get them. Artwork comes from a synchronous cache over generated covers, and its encoding is
timed apart, since sap does it on a worker thread. The workloads live in the `sap` crate's
`perf` module, behind the non-default `perf` feature; the harness stays private to the crate.
The generated library looks like a real one:

- Albums of 8–20 tracks, some EPs and double albums, some compilations, and several artists on
  some tracks. A few artists have many albums; most have one or two.
- Long, CJK and emoji names.
- Duplicates across two sources.
- Artwork on three albums in four and one artist in three: 600×600 JPEGs, made once.

The workloads:

- **Startup:** from launch to the first Library frame.
- **Browse:** move through artists, albums and tracks, change panes, page down.
- **Filter:** type a filter word by word, then clear it.
- **Quick-find:** type five characters in the 100k-track pane, then `Esc`.
- **Playing:** progress ticks over a minute of the manual clock, and a toast expiring.
- **Queue:** a 5k-entry queue: block moves, a sort, undo.
- **Display:** resizes through the §7.3 sizes, and switching between full screen and inline.
- **Scan:** the audio fixtures copied into a folder source many times. Profiling and instruction
  counts only.

Budgets use the deterministic artwork protocol (§7.3). Profiling also runs a real encoder (the
kitty protocol, written to a buffer), since encoding is part of what the user waits for.

#### Profiling

- **`cargo xtask profile <workload> [options]`:** builds the workload runner (the `workload`
  example) in release with its symbols and with frame pointers (Rust and the bundled SQLite), in
  its own target directory, runs it under `perf` through `cargo flamegraph` with frame-pointer
  call graphs, and writes a flamegraph to `target/profile/`. perf's DWARF unwinding lost the
  stacks in SQLite's C code and recorded hundreds of times the data. The library's generation
  is left out of the flamegraph. The
  runner prints each step's frames with p50/p90/max for each phase (update, render, flush, and
  the artwork's encoding) and the bytes written. The options: `--tracks`, `--seed`,
  `--art off|blocks|kitty`, `--size COLSxROWS` and `--repeat`. Without a workload it lists them.
- **Frame timings in the app.** These measure real terminals, which the harness can't. Enabling
  the `sap_timing` target at `debug` (`SAP_LOG=info,sap_timing=debug`) records, for each frame:
  - the time spent in update (every event since the last frame), render, and the flush
    (ratatui's diff and writing the escape sequences);
  - the oldest of those events, and how long it waited from being sent on the bus to the end of
    the flush;
  - the bytes written to the terminal.

  At exit, the log gets a summary: the frame count, p50/p90/p99/max for each phase and for
  event-to-flush, bytes per frame, the time to the first frame after launch, and the ten slowest
  frames with their events. At `trace`, each frame is logged too. `ReadConn` logs each Library
  query's time (artists, albums, tracks, totals) under the same target: the queries run on the
  UI thread, so their time is part of a frame's update. Only `SAP_LOG` turns timings on: the
  default filter, `-v` included, turns `sap_timing` off.
- **Cost.** Whether timings are on is read once at startup. When they're off, the run loop's
  `FrameClock` is empty, each of its calls is one check, and sending an event checks the flag
  once. When they're on, the bus stamps each event with the time it was sent (`BusSender`),
  each phase boundary reads the clock, and the figures go into fixed-size histograms made once
  (eight buckets per power of two, so a percentile is within an eighth), so no frame
  allocates. Bytes are always counted by a counting writer around stdout (`CountedStdout`),
  which costs a relaxed atomic addition per write.
- **What comes out.** Findings become design or code changes, proposed the usual way. Profiles
  aren't committed.

#### Work budgets (gate)

Each frame of a workload counts the work since the frame before, its update included
(`perf::Counts`):

- Terminal bytes written (ratatui's crossterm backend over a counting writer, so escape sequences
  count), and the cells that differ from the last frame's buffer, with the rows they're on.
- SQL statements, from SQLite's statement tracing on every connection
  (`sap_library::counters`, with `sap-library`'s `counters` feature, which `perf` turns on;
  without it nothing is traced).
- Artwork decodes and encodes, counted by the artwork worker (`sap_ui::graphics::decodes` and
  `encodes`): an atomic addition beside work that takes far longer.
- Heap allocations, when the run has an allocation probe (`Options::allocations`). The
  `allocations` test binary gives one: `dhat`'s testing mode is its global allocator, so it's a
  binary of its own, with one test, since `dhat` allows one profiler a process. Our code still
  needs no `unsafe`.

Counts are the same on every run of a workload, so they're checked two ways:

- **Invariants**, asserted:
  - Moving the cursor within a loaded list, paging and changing styles run no statements, nor
    does anything in the Queue once it's shown.
  - A progress tick runs no statements, decodes and encodes no artwork, and changes cells on at
    most two rows (the progress row, and a toast's going); adding to the queue touches no
    artwork; in both `blocks` and kitty.
  - The statements don't grow with the library: each step runs as many at 5k tracks as at 10k.
  - The allocations don't either: the most a frame of moving within a loaded list, paging or a
    tick allocates at 8k tracks is at most a quarter more than at 4k. Work over the whole library
    would double it; what a frame shows (names' lengths) moves it a little.
- **Totals**, as `insta` snapshots: each UI workload's counts per step at 10k tracks, and
  browse's, playing's and queue's allocations at 8k. Any change fails the gate until it's
  reviewed, better or worse, the same as a UI snapshot. A regression gets seen, and an improvement
  gets recorded.

The budgets run at 10k tracks, not 100k: the gate's debug build would take minutes to generate
100k. The size checks compare two sizes big enough that the scripts don't wrap around a list.

#### Instruction counts (on demand)

`cargo xtask perf [--against <rev>] [--tracks <n>]` runs the benchmarks of a git revision
(default `HEAD`, checked out in a worktree under `target/perf/`), then the working tree's against
them, under Callgrind with `gungraun` (formerly `iai-callgrind`; its runner, `gungraun-runner`,
is installed at the library's version). It prints each benchmark's instructions, cache hits
and estimated cycles with the change, and fails when a benchmark's instructions grow by more
than 2%. Each side first saves its own generated library (100k tracks unless told) with the
workload runner, natively, since generating it under Valgrind would take minutes; the
benchmarks open a copy of it. Their set-up, making the app and getting to a view, isn't
counted. The benchmarks (`crates/sap/benches/instructions.rs`, over `perf::bench`):

- Startup to the first frame.
- A full frame of each view at 120×40: the Library, a 5,000-entry Queue, Playlists, Sources,
  Settings.
- One quick-find keystroke in the Tracks pane of every track.
- A filtered refresh (every Library query), for a word and for two fields.
- Reading and adding one file (FLAC, MP3), as a scan does for each: the scan reads files on
  threads of its own, which Callgrind's count of one call leaves out.

The counts are nearly identical from run to run and on any machine, so small changes show up.
The command never runs in the gate or in CI. It's run by hand, and before review of a step that
touches a measured path, with its report shown at the review. The counts can't see I/O, system
calls, lock waits or the terminal. Profiling and frame timings cover those.

#### Reference figures

These are measurements and aims, not assertions. They guide profiling.

- A key that needs no query is answered within one frame (about 16 ms).
- A filtered refresh is shown in under about 100 ms. Measured in step 17: a word search runs all
  four Library queries over 100k tracks in 72 ms. A substring filter has to scan the tracks, about
  13 ms per 100k rows. Going much lower would need an FTS5 trigram index, which can come later if
  profiling shows a need. After step 46c, applying a word filter over 100k tracks takes about
  106 ms, moving between artists under 1 ms, and the first frame about 42 ms.
- **A known limit:** the Tracks pane of every track (*All artists*, *All albums*) reads and
  builds every track's row when it opens: about 350 ms at 100k tracks, about 10 ms in a
  collection of ordinary size. Loading a pane's rows as they're shown would fix it; it waits for
  a need.
- The frame timings' percentiles are a bucket's top, up to an eighth above the true value; the
  maximum is exact.

### 7.8 Manual test matrix

Terminal graphics and input vary too much to automate. Each release is checked by hand in:

- **kitty, Ghostty:** kitty protocol.
- **WezTerm:** iTerm2 (it has no kitty Unicode placeholders).
- **foot, Konsole, xterm `-ti vt340`:** sixel.
- **iTerm2:** macOS.
- **Alacritty, GNOME Terminal:** `blocks` text art.
- **tmux and zellij inside kitty:** passthrough.
- **Linux virtual console:** no artwork.

For each, a short checklist: art in the player and lists, inline ↔ full-screen switching (no
leftover images), resize (inline: the player stays on its line), `Ctrl-Z`/`fg`, mouse, kitty
keyboard chords, and exit restoring the screen. Audio backends checked: PipeWire, PulseAudio, raw ALSA (`hw:`), and JACK.

---

## 8. Risks and resolved questions

### 8.1 Technical risks

| Risk | Impact | Mitigation |
|---|---|---|
| Images in **inline** mode: kitty and sixel placements can scroll or remain when the inline viewport moves or the terminal resizes | Ghost images, misplaced art | **Checked in step 3** (kitty, WezTerm, Alacritty, tmux): no ghost images. kitty Unicode placeholders move with the text. Cached kitty protocols are dropped on every screen switch and images deleted on mode change. sap places the inline viewport itself on resize. Fall back to `blocks` inline via `ui.inline_artwork = "blocks"` if a terminal misbehaves. Covered in the manual matrix. |
| **Sixel performance** with many 3-line art entries visible | Laggy scrolling | **Measured in step 3:** sixel and iTerm2 resend every visible image as it moves (about 130 KB per scroll step), but WezTerm kept frames under 1 ms. Cache encoded sixels per (image, cell box). Encode only visible rows on the worker. A slot keeps its last artwork until the next is ready. Let `v` drop to text style. |
| **Terminal probing** at startup hangs or leaks escape sequences on unusual terminals | Garbage on screen, slow start, lost keys | sap's own probe reads against a hard 200 ms deadline on the main thread (ratatui-image's leaves a reader thread behind), extended to 1 s once replies start arriving. Replies arriving after a timeout would still be read as keys (a very slow SSH link). Measured in step 3: 0–13 ms in kitty, WezTerm, Alacritty and tmux. Env hints (`TERM_PROGRAM`, `KITTY_WINDOW_ID`, `TMUX`) before querying. `ui.artwork` override. `Ctrl-L` re-detect. |
| **Sextants missing from a font** (Unicode 13 symbols used by `blocks`) | Gaps or odd glyphs in text art | Drawn correctly by kitty, WezTerm and Alacritty in step 3. `TextArt` also has a block-elements-only symbol set, which can be exposed as an option if a terminal needs it. |
| **AAC in MP4 is only gapless when the file records its encoder delay**: symphonia parses the edit list (`elst`) recording the delay, but doesn't apply it or say what's in it, and its AAC decoder ignores packet trims | A short dip of near-silence at track changes, for files that don't record their delay | sap reads the edit list itself (`decode::mp4`: only the timing boxes, seeking past the audio and cover art), or else the `iTunSMPB` tag symphonia does read, drops the delay as it decodes, and stops at the recorded length (steps 45b–c). A seek's preroll reaches into the delay, so the decoder is warm at frame 0. Files that don't record it, such as those remuxed by ffmpeg (all of `~/Music`'s), play it, as in every player. Upstream's open PR #574 applies single-edit lists in the reader; when a release has it, sap's reader goes. |
| Opus depends on the **libopus adapter crate** (small project) | Build or maintenance risk | It's a thin trait implementation. We can vendor or rewrite it on `opus`/`audiopus`. Drop it when Symphonia adds Opus. |
| **cpal native PipeWire/PulseAudio hosts** are newer than its ALSA host | Device edge cases | `playback.backend = "alsa"` is always available as a fallback (routes to PipeWire/Pulse through their ALSA plugins). Device-loss retry logic. Step 22c found the PipeWire host didn't ask for the stream's rate: fixed by the `shumatech/cpal` fork (§5.2) until a release has it. |
| **Changing the device's rate** between tracks of different rates | A short gap where the rate changes, and some DACs click or mute briefly as they switch | Albums are almost always one rate, so it happens between albums. On PipeWire, `default.clock.allowed-rates` limits which rates a device switches to. If that isn't enough, a `playback` option could resample everything to one rate instead. |
| **macOS and Windows media controls** aren't covered by mpris-server | No media keys there | Linux is the priority. Each gets an adapter behind `MediaControls` when it's supported; macOS's Now Playing usually expects an app run loop, so investigate a run-loop thread then. |
| Large libraries (>100k tracks) and aggregate count queries | Slow Library view | Indexes, measured by benchmarks. Fallback: maintain count columns, updated after scans. |
| **Duplicate matching** merges tracks that aren't really the same (bad tags), or misses real duplicates (inconsistent tags) | A track hidden or listed twice | Conservative matching: duration guard, never matching without artist/album/title, MusicBrainz IDs take precedence. `library.duplicates = "all"` as an escape hatch. Sources rows show hidden counts, so the effect is visible. |
| ***All albums* under *All artists*** puts every track (tens of thousands) in the Tracks pane | Slow pane switches or quick-find | `RichList` is virtualized and fetches rows in pages. Quick-find matches over a compact title + album string list, which nucleo handles in milliseconds at 100k items. Measured by benchmarks. |
| `Viewport::Inline` resize behavior in ratatui | Inline layout glitches on resize | Rebuild the inline terminal on resize, as we do for mode switches, with ratatui shown the size the viewport was placed for. Terminals re-wrap lines on a resize in their own ways: the player follows the cursor's line, which works in WezTerm and Alacritty and in kitty unless the screen is full. |

### 8.2 Resolved questions

There are no open questions. These were settled in review on 2026-11-05 and are reflected above:

| # | Question | Decision |
|---|---|---|
| 1 | What `⏎` does in the Library | **Replace and play**, as `⏎` on a playlist does (changed from append on 2026-11-14). `append` and `next` remain as `library.enter` options. |
| 2 | Queue sort "track" | Track means **Title**, plus a separate **Track number** sort (C5). |
| 3 | Playlist directory default | **`~/Music/Playlists`**, configurable with `playlists.dir`. |
| 4 | Transport keys | **`,` `.` `[` `]` `{` `}`** as proposed. No cmus-style row. |
| 5 | Deleting files (albums, playlists) | **Not offered.** sap deletes no files (C2); an earlier opt-in to remove leftover folders went with it. |
| 6 | Tag editing | **Basic fix-ups only** (added 2026-11-18, A26): a track, an album's shared tags, or an artist's name, from the Library (§3.6a, §4.11). Not a tagger. |
| 7 | Artist view | **Album artists** by default, with `t` for track artists (§3.6). |
| 8 | Duplicates within a single source | **Merged**, like duplicates across sources (§3.10). |
| 9 | Quality vs. source priority | **Quality first** for now. Revisit when network sources arrive. |
| 10 | Codec factors and the 10 % tie band | **Kept** as proposed. Easy to tune later. |
| 11 | ReplayGain, artwork and other heavy tagging | **Left to external tools** that sap runs on a track or an album (added 2026-11-19, A27, §3.6b): a track command and an album command, values passed as environment variables, the terminal handed over, the files and artwork read again after. |
