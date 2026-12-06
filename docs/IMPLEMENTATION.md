<!-- Copyright (c) 2026 Scott Shumate -->
<!-- SPDX-License-Identifier: MIT -->

# sap — Implementation Plan

| | |
|---|---|
| **Status** | Draft — for review |
| **Date** | 2026-11-06 (first draft 2026-11-05) |
| **Implements** | `DESIGN.md` revision 5 |
| **Scope** | Order of work, step contents, test coverage per step, working agreement, coding conventions |

---

## Contents

1. [Working agreement](#1-working-agreement)
2. [Coding conventions](#2-coding-conventions)
3. [Test data](#3-test-data)
4. [Milestones](#4-milestones)
5. [Steps](#5-steps)
6. [Progress](#6-progress)

---

## 1. Working agreement

### 1.1 The step cycle

Every step below ends in exactly one commit. A step goes through this cycle:

1. **Implement** the step, including its tests.
2. **Run the gate**: `cargo xtask ci`, which runs formatting, clippy, every test, the
   copyright-header check, the spell check and `cargo deny`. Everything must pass. A step is never
   offered for review with a failing or skipped test, unless it's an `#[ignore]`d test that needs
   the sample library (§3.2), which is also run.
3. **Manual check**, only where a step says so (mostly terminal graphics and audio). I'll give you
   the exact command to run in your own terminal and tell you what to look for.
4. **Stage** only the files that belong to the step, by name (never `git add -A`).
5. **Stop for review.** I show:
   - `git status` and `git diff --cached --stat`;
   - the proposed commit message;
   - test results, plus anything that differs from `DESIGN.md` or this plan.
6. **Wait.** I commit only after you explicitly give the go-ahead. If you ask for changes, I make
   them, re-run the gate, re-stage and show the review again.
7. **Commit and continue.** After committing, I move on to the next step.

Rules that always apply:

- **Never commit without your permission.** Never push unless you ask.
- **Commit messages** are succinct: an imperative subject of 50 characters or less (for example,
  `Add M3U playlist codec`), and a short body only when the "why" isn't obvious. **No
  `Co-authored-by` or any other trailer lines.**
- **The design isn't fixed.** If something doesn't implement smoothly, I stop and we consider a
  redesign before going further. This includes code fighting the planned structure, or a crate
  that falls short (missing features, bugs, poor performance, unmaintained, awkward API). Pushing
  through with workarounds is not the default.
  - When this happens, I describe the problem, the evidence (errors, measurements, code), and the
    options with a recommendation.
  - Small deviations that don't change the design's intent are raised at review instead. Neither
    kind is ever made silently.
  - If a change is accepted, `DESIGN.md` is updated in the same commit.
- **Plan changes:** if a step turns out bigger than expected, I split it, and this file is updated
  in that step's commit. The progress table (§6) is also updated in each step's commit.

### 1.2 System packages

**You install all system packages.** I never install anything myself. When a step needs
something new, I stop and give you the exact package list before going further.

Already installed: `rustup` (replacing the Arch `rust` package; `rust-toolchain.toml` pins 1.99.0
with rustfmt, clippy, rust-src and llvm-tools), ffmpeg (with the libmp3lame,
libopus, libvorbis, flac, alac and aac encoders), `flac`, `lame`, git, cmake, pkgconf, alsa-lib,
libpipewire, libpulse, dbus and playerctl.

Needed, all from Arch `extra`:

| Package | Needed from | Purpose |
|---|---|---|
| `cargo-nextest` | Step 1 | Test runner used by the gate |
| `cargo-deny` | Step 1 | License, advisory and source checks |
| `typos` | Step 1 | Spell check |
| `cargo-llvm-cov` | Step 1 (informational) | Coverage report (`cargo xtask coverage`). Uses the toolchain's `llvm-tools` component. |
| `cargo-insta` | Step 26 | Reviewing UI snapshot changes |

Later steps need:

| Package | Needed from | Purpose |
|---|---|---|
| nightly toolchain (`rustup toolchain install nightly`) | Step 46a | `cargo-fuzz` |
| `perf`, `cargo-flamegraph` | Step 46b1 | `cargo xtask profile` |
| `valgrind` | Step 46d2 | `cargo xtask perf` (Cachegrind), on demand only |

Step 46d2 also needs gungraun's runner, matching the library's version:
`cargo install gungraun-runner --version 0.20.1`.

---

## 2. Coding conventions

### 2.1 Style

- **Rust 2024 edition, stable toolchain**, with `rust-version` declared in the workspace.
- **Formatting:** `rustfmt` defaults, so there's no `rustfmt.toml` to argue about. Formatting is
  checked by the gate.
- **Lints** (`[workspace.lints]`, inherited by every crate):
  - `unsafe_code = "forbid"`.
  - `clippy::all` denied. `clippy::pedantic` warned (denied in the gate), with a short, documented
    allow list (for example `module_name_repetitions`).
  - `clippy::unwrap_used` and `clippy::expect_used` warned outside tests. Library code returns
    errors. `expect` is allowed only for real invariants, with the invariant as its message.
  - `missing_docs` warned on library crates. Every public item gets a doc comment.
  - `unreachable_pub` warned, so visibility stays as narrow as possible.
- **API design** follows the [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/):
  naming (`as_`/`to_`/`into_`, no `get_` prefixes), standard trait implementations (`Debug`
  everywhere, `Clone`/`PartialEq`/`Eq`/`Hash` where meaningful), newtypes for IDs, and
  `#[must_use]` on pure functions whose result matters.
- **Errors:** `thiserror` enums in library crates, one per module boundary, with a source chain.
  `anyhow` with `.context(…)` only in the binary crate. No `Box<dyn Error>` in public APIs.
- **Logging:** `tracing` only. No `println!` or `eprintln!` outside the CLI's intended output.
- **Modules** use `foo.rs` + `foo/` (no `mod.rs`). One concept per file. Files over about 500
  lines get split.
- **Dependencies:** declared once in `[workspace.dependencies]`, with default features off where
  that's practical. Each new crate must already be in `DESIGN.md` §5, or is raised at review.
- **Concurrency:** threads plus `crossbeam-channel`, as designed. No async runtime. Nothing in the
  audio callback allocates, locks or logs.

### 2.2 Copyright header

sap is licensed under the **MIT License**. The license text is in `LICENSE`, and every crate sets
`license = "MIT"`. Every file that allows comments starts with:

```rust
// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT
```

- The comment syntax varies by file type: `#` for TOML, YAML and shell; `<!-- -->` for Markdown
  (this file included).
- Excluded: `Cargo.lock`, generated snapshot files (`*.snap`), binary fixtures and images, and
  other generated output.
- `cargo xtask check-headers` enforces this, as part of the gate. It has its own unit tests.
- `cargo deny` allows only dependency licenses compatible with distributing sap under MIT (MIT,
  Apache-2.0, BSD, ISC, MPL-2.0, Zlib, Unicode, CC0).

### 2.3 Tests

- **Unit tests** live in `#[cfg(test)] mod tests` next to the code. **Integration tests** live in
  each crate's `tests/`.
- **Test names** describe behavior: `undo_restores_order_after_block_move`, not `test_undo_2`.
- **Table-driven tests** where the design has tables (format strings, quality ranking, filter
  syntax). The design's tables are the test cases.
- **Property tests** (`proptest`) for the invariants listed in `DESIGN.md` §7.2.
- **Snapshot tests** (`insta`) for every view and overlay. New and changed snapshots are part of
  the review.
- **No sleeps** in tests. Time comes from the `Clock` port, and threads are synchronized with
  channels.
- **Hermetic:** tests use `tempfile` directories and never touch the real config, data or music
  folders.

---

## 3. Test data

### 3.1 Committed synthetic fixtures

`cargo xtask fixtures` generates `tests/fixtures/` with ffmpeg:

- **Audio:** about 1-second sine and chirp clips of a few KB each, in every supported format and
  the edge cases from `DESIGN.md` §7.6. Tags are written by ffmpeg (and metaflac for multi-value and
  sort tags), so lofty is checked against independent writers.
- **Images:** cover art (small JPEG, PNG and WebP; non-square; very large; corrupt) and playlists.
- **`MANIFEST.toml`:** lists each fixture with its checksum, expected tags and audio properties.
  Tests read their expectations from it through the `sap-fixtures` test-support crate.

The output is committed, so neither CI nor tests need ffmpeg.

### 3.2 Sample library from `~/Music` (local only, never committed)

`~/Music` holds about 4.8 GB (and growing): AAC 256 kbps `.m4a` files at 48 kHz, with embedded art
and a 400×400 `cover.jpg` in each album folder. Most album folders hold one or two tracks. It's
treated as **strictly read-only**.

`cargo xtask sample-library` builds a realistic test library from it, driven by
`xtask/sample-library.toml`, in **`testdata/`** at the project root (override with
`SAP_TESTDATA`; the source can be overridden with `SAP_MUSIC`). It takes about a minute and
produces about 1.2 GB. `testdata/SAMPLE.toml` records each tree with its audio and image counts.

- **Copy:** 8 albums (about 290 MB) go to `music/` with plain file reads, and every album's
  `cover.jpg` (313 files) goes to `covers/`.
  - Nothing in `~/Music` is ever opened for writing, and ffmpeg never reads from it.
  - A guard refuses a destination inside the source or containing it, including through
    symlinks, `..` and dangling symlinks.
  - The destination is replaced only if it holds the tool's `.sap-testdata` marker.
- **Variants:** everything else is derived from the copies, inside `testdata/`. Each uses the
  first 3 tracks of its album.
  - `formats/`: FLAC, FLAC 24-bit/96 kHz (one track), ALAC, MP3 CBR 320 and V0, Opus and Vorbis.
  - `overlap/`: a second source with FLAC copies of tracks from two albums, for duplicate
    resolution against `music/`.
  - `tags/`: no album artist; a compilation with and without the compilation flag (no album
    artist either way); sort tags (FLAC, since ffmpeg can't write MP4 sort tags); a second
    artist value (FLAC); no tags at all.
  - `art/`: both embedded art and a cover file, embedded only, file only, neither, `CD1/`/`CD2/`
    with the cover in the parent, and an `artist.jpg`.
  - `scale/`: a 12-level deep folder tree, and 10,000 tiny tagged MP3 files (ID3 written
    directly, 10 tracks per album, 10 albums per artist).
- **How tests use it:** tests that use it are `#[ignore]` with a reason, and run with
  `cargo xtask test --sample`. The gate runs them too when `testdata/SAMPLE.toml` exists.
- **Bus tests:** tests that need a session bus (MPRIS) are `#[ignore]` too and named `bus_…`.
  They run on a private bus with `cargo xtask test --bus` (`dbus-run-session`, from Arch's
  `dbus`), and the gate runs them when `dbus-run-session` is installed. The sample run leaves
  them out, so they never touch the desktop's bus.
- **Never committed:** `testdata/` is listed in `.gitignore` from step 1, and real music is never
  committed (copyright). The header check, the spell check and `xtask fixtures` all skip it.

---

## 4. Milestones

| Milestone | After step | What you can do |
|---|---|---|
| **M0 — Art de-risked** | 5 | See real album art in your terminals in a throwaway demo. The production artwork pipeline exists. |
| **M1 — Headless library** | 19 | The library service adds, scans, deduplicates and removes sources end to end; its ignored test scans the sample library. |
| **M2 — Inline player** | 30 | `sap testdata/music/<album>` plays gaplessly inline, with art, transport keys and volume. |
| **M3 — Full-screen v1 core** | 40 | All four modes, the file picker, dialogs, help, and session restore. Everything marked *Core* in the design. |
| **M4 — v1 complete** | 45c | Mouse, MPRIS, and the optional features. |
| **M5 — Release-ready** | 47 | Fuzzing, performance work, packaging, completions and man page. |

---

## 5. Steps

Each step lists what it builds, how it's tested, and its proposed commit subject. Design section
references are to `DESIGN.md`.

### Phase 0 — Foundation

#### Step 1 — Repository and workspace bootstrap

- **Repository:**
  - `git init`, and a `.gitignore` that covers `target/` and `testdata/`.
  - `LICENSE` (MIT).
  - Copyright and license headers on `REQUIREMENTS.md`, `DESIGN.md` and this file, which are
    committed in this step.
- **Workspace (§6.1):**
  - The `sap`, `sap-core`, `sap-library`, `sap-audio`, `sap-ui` and `xtask` crates, as empty
    shells with crate docs.
  - Workspace lints and profiles (§6.4), `rust-toolchain.toml`, `deny.toml` and the typos
    config.
- **xtask:** `check-headers` and `ci` (fmt → clippy → nextest → headers → typos → deny).
- **Binary:** `sap --version` and `--help` through clap.
- **Tests:**
  - Header checker unit tests: accepts each comment style, rejects a missing or wrong header,
    skips excluded files.
  - An `assert_cmd` smoke test of `sap --version`.
- **Commit:** `Set up Cargo workspace and project tooling`

#### Step 2a — Synthetic test fixtures

- **`sap-fixtures` crate** (test support, `publish = false`): the `MANIFEST.toml` schema, fixture
  paths, and `Manifest::check`, which compares a directory with its manifest (missing, changed,
  unlisted and duplicate files, bad paths). Later crates use it as a dev-dependency to look up
  fixtures and their expected tags and properties.
- **`xtask fixtures`:** generates `tests/fixtures/` and `MANIFEST.toml` (§3.1) with ffmpeg, and
  metaflac for multi-value and sort tags. ffprobe checks every file against its spec before the
  manifest is written. The output is byte-for-byte reproducible.
- **Tests:**
  - Manifest parsing, defaults, round trip, unknown fields and codecs.
  - `check` against temporary directories, one case per problem.
  - The committed fixtures match the manifest, every codec has a fixture, embedded art and
    playlist entries refer to real fixtures.
  - Generator helpers: tag-to-metadata mapping, metaflac hand-off, spec consistency, install.
- **Commit:** `Add synthetic test fixtures`

#### Step 2b — Sample library tools

- **`xtask sample-library`:** builds `testdata/` from `~/Music`, read-only (§3.2), driven by
  `xtask/sample-library.toml`.
- **`xtask test --sample`:** runs the ignored sample-library tests.
- **Tests:**
  - Destination guard: refuses a destination inside the source or containing it, including
    through symlinks, `..` and dangling symlinks. Only a marked destination is replaced.
  - Config parsing and validation; the committed config is valid.
  - ID3 writer bytes; file walking and no-overwrite copying.
  - End to end (ignored, needs ffmpeg): builds every tree from a small music folder made of
    fixtures, checks each tree's counts, and checks the source's paths, sizes and mtimes are
    unchanged, twice.
  - The built library matches `SAMPLE.toml` (ignored).
- **Manual:** I ran `cargo xtask sample-library` and compared a before-and-after listing of
  `~/Music` paths, sizes and mtimes (new files are expected while you add music).
- **Commit:** `Add sample library generator`

### Phase 1 — Artwork risk first

Artwork is the highest-risk area. Step 3 is a deliberately disposable experiment that answers the
open technical questions before any production UI code depends on them. Steps 4–5 then build the
real pipeline right away, so lessons can still change the design cheaply.

#### Step 3 — Artwork proof of concept (throwaway)

- **The spike:** a standalone crate, `spikes/art-poc/`, built on `ratatui` and `ratatui-image` at
  the versions in §5, that shows:
  - a fake 4-line and 8-line player with art;
  - a scrolling list of 3-line album entries with art (about 30 albums from
    `testdata/`);
  - an inline viewport player, plus printing history lines above it (A15, since dropped);
  - a key to switch inline ↔ full screen, and a key to force each protocol (kitty, sixel,
    iTerm2, halfblocks, ASCII).
- **Questions to answer:**
  1. Do `ratatui-image` and `ratatui` 0.30 work together, and do they fit the planned
     `ImageRenderer` and `ArtworkCache` design?
  2. How reliable is protocol and cell-size detection within the 200 ms budget, including inside
     tmux and zellij?
  3. How much does encoding cost per protocol and size (8×4, 16×8, 6×3 cells), and how smooth is
     scrolling with 6–12 thumbnails visible? Is caching by (image, cell size) enough?
  4. Inline mode: do kitty Unicode placeholders keep images attached to text when lines are
     printed above the viewport? Are there ghost images after a mode switch or resize? Is the
     sixel fallback usable inline?
  5. Is halfblocks quality acceptable at 8×4 cells?
  6. How fast is embedded-art extraction with lofty for 256 kbps `.m4a` files with large covers?
- **Deliverables:**
  - `spikes/art-poc/FINDINGS.md`, with measurements and a recommendation per question.
  - `DESIGN.md` changes where the findings call for them (for example `graphics`, §4.4, or risks,
    §8.1).
  - Adjustments to steps 5, 18, 28 and 33 of this plan if needed.
- **Tests:**
  - A headless test that renders every spike layout into a `TestBackend` with the halfblocks
    protocol without panicking.
  - A `--bench` mode that prints per-protocol encode timings, used for the findings.
- **Manual:** you run the spike in your terminals (at least kitty or Ghostty, one sixel terminal,
  tmux, and one without graphics) and report what you see, following a short checklist I provide.
- **Commit:** `Add artwork proof of concept and findings`

#### Step 4a — Text formatting (`sap-core::text`)

- **Width:** display width per grapheme, as ratatui computes it.
- **Ellipsis:**
  - `ellipsize_end` for plain text, and `ellipsize_middle`.
  - `ellipsize_path`, which drops whole middle components first (C4:
    `/mnt/nas/music/…/Deutsche Grammophon`), then falls back to a middle ellipsis.
- **Numbers and times:**
  - Durations as clock times (`2:41`, `1:02:03`) and as totals (`46:46`, `1h 42m`).
  - Counts with grouping (`4,102`) and with a noun (`1 track`, `12 tracks`).
  - Sizes (`182 GB`, `4.2 GB`).
  - Relative times (`just now`, `yesterday`, `3 days ago`, `2 weeks ago`), against a given *now*.
- **`natural_cmp`:** digit runs compare by value and text case-insensitively, with a final
  tiebreak that keeps it a total order.
- **Tests:**
  - CJK, emoji, ZWJ and combining-mark ellipsis cases.
  - Proptest: output never exceeds the requested width and always splits on grapheme
    boundaries, text that fits comes back unchanged, and `natural_cmp` is a total order.
  - Every formatting boundary (59:59 → 1:00:00, 999 → 1,000, 999.6 MB → 1.0 GB, and so on).
- **Commit:** `Add text formatting`

#### Step 4b — Core model and format strings (`sap-core`)

- **`model`:** IDs, `Track`, `Locator`, `AudioProperties`, `ArtKey`, and the row types.
- **Format strings:** the short and long forms from the table in §3.4.
- **`ports`:** `ArtProvider` and `Clock` (the other ports arrive with their users).
- **Tests:** the §3.4 format table, one case per row.
- **Commit:** `Add core model types and format strings`

#### Step 5a — Terminal graphics probe and text art (`sap-ui::graphics`)

Built from the step 3 spike (`docs/spikes/art-poc/FINDINGS.md`): its `caps.rs` and `blocks.rs`.

- **`GraphicsCaps` probe** (sap's own, not ratatui-image's `from_query_stdio`):
  - Environment hints first:
    - tmux;
    - the WezTerm and Konsole protocol exclusions;
    - iTerm2-style terminals;
    - true color;
    - no query at all on the Linux console or a dumb terminal.
  - Then ratatui-image's query string and `cap_parser::Parser`, read on the calling thread with
    `rustix` `poll` against a hard 200 ms deadline, behind a small I/O trait so tests can feed
    canned replies.
  - Protocol order kitty → iTerm2 → sixel (§3.4). Image protocols need a cell size: measured,
    else the window-size ioctl, else none (blocks or ASCII only).
  - On Windows (later), environment hints only.
- **`ArtworkSetting`** (`ui.artwork`: auto, kitty, sixel, iTerm2, blocks, ascii, off) resolves
  against the caps: auto picks the image protocol, else `blocks` on a true-color terminal, else
  ASCII.
- **Square-size math:** columns for a given number of rows at any cell aspect ratio.
- **`TextArt`:** the `blocks` renderer, ported from the spike. Block elements plus sextants, with
  the block-elements-only set kept internally.
- **Tests:**
  - Probe I/O against canned replies, including replies split across reads, garbage, late
    replies, timeouts and end of input.
  - Interpreting replies and hints: every protocol, the WezTerm exclusion, tmux, no cell size.
  - Setting resolution for every setting and capability combination.
  - Square-size math for several cell sizes.
  - `TextArt`: exact matches for each symbol family, sextant code points, no duplicate or
    complementary masks, and rendering into a buffer.
- **Manual:** none (the probe's real I/O is checked in step 5b's example).
- **Commit:** `Add terminal graphics probe and text art`

#### Step 5b — Artwork cache and rendering (`sap-ui::graphics`)

Built from the spike's `cache.rs`.

- **`ImageRenderer`:** wraps the ratatui-image `Picker`, built from `GraphicsCaps`, for kitty,
  sixel and iTerm2. ratatui-image without default features, and `image` with only `jpeg`,
  `png` and `webp`.
- **`ArtworkCache`:** LRU keyed by (`ArtKey`, cell box, protocol). A worker thread loads through
  `ArtProvider`, pre-resizes to the exact pixel box (or `TextArt`'s sample grid) and encodes off
  the UI thread.
- **Placeholders and cleanup:**
  - A placeholder is shown until the image is ready. Missing or unreadable artwork uses the
    built-in image (§3.6), and the ASCII frame shows if encoding fails.
  - Covers that aren't square are cropped to their centered square, not stretched.
  - Cut-off text art draws the part that shows; a cut-off image shows the placeholder.
  - Cached kitty protocols are dropped on every switch between the main and alternate screens
    (each kitty screen has its own images), and kitty images are deleted on mode switch.
  - `TextArt` is deterministic, so UI snapshots use it instead of a test protocol.
- **Built-in assets:** the generic album, artist and stacked images, drawn in code at the size
  needed rather than shipped as image files.
- **Docs:** the `allow-passthrough` side effect in tmux, and that forcing a protocol the terminal
  lacks breaks the art.
- The spike is **deleted** in this step, and a small `examples/artwork.rs` is kept for the manual
  test matrix.
- **Tests:**
  - Cache hits, eviction and invalidation, including the kitty screen-switch rule.
  - The worker with a fake `ArtProvider`, including slow and failing loads, stale jobs after a
    clear, and reusing a decoded image at another size.
  - Every mode encodes, and covers are cropped square.
  - Placeholder → image transition in a `TestBackend`.
- **Manual:** `cargo run --example artwork` in the same terminals as step 3.
- **Commit:** `Add artwork cache and rendering`

### Phase 2 — Core logic (`sap-core`, pure and fast to test)

#### Step 6 — Play queue

- **Types:** `PlayQueue`, `QueueEntry` (stable `EntryId`), `QueueOp`, `Selection`, `RepeatMode`
  and `UndoStack`.
- **Operations:**
  - append, prepend, insert next, remove, clear, and moving a block up or down;
  - replace, used by playlists;
  - next and previous under each repeat mode, with "previous restarts after 3 s".
- **Tests:**
  - Unit tests for every operation and repeat mode.
  - Proptest invariants (§7.2): moves preserve the multiset of tracks, the current entry's
    identity is stable, undo restores the exact previous state, and selections stay in bounds.
- **Commit:** `Add play queue with selection and undo`

#### Step 7 — Queue sorting

- **`SortSpec`:** Artist, Album, Title, Track number, Year, Genre and Random (C5).
- **Behavior:**
  - Stable multi-key tiebreaks and descending order.
  - Sorting a selected block only, otherwise the whole queue.
  - Seeded shuffle.
- **Tests:**
  - Each sort key, including its tiebreak order.
  - Block-only sorting.
  - Descending order.
  - Undo of a sort.
  - Proptest: sorting preserves the multiset of tracks and the current entry.
- **Commit:** `Add queue sorting`

#### Step 8 — M3U playlist codec

- **Reads** `.m3u` and `.m3u8`:
  - `#EXTINF` lines;
  - comments;
  - CRLF line endings;
  - a byte-order mark;
  - non-UTF-8 `.m3u`;
  - relative, absolute and `file://` paths.
- **Writes** extended `.m3u8` with relative paths when possible (C8).
- **Tests:**
  - A unit test for each input form.
  - Proptest round-trip.
  - Golden files in `tests/fixtures/playlists/`.
- **Commit:** `Add M3U playlist codec`

#### Step 9 — Filter language

- **Parsing:** lexer, parser and AST for the §3.6 filter syntax.
- **Errors:** `ParseError` with a span and a "did you mean" suggestion.
- **Pretty-printer** for the AST.
- **Tests:**
  - Every row of the syntax table and the field aliases.
  - Error spans and suggestions, including the mockup example.
  - Proptest: never panics on arbitrary input, and print → parse returns the same AST.
- **Commit:** `Add library filter language parser`

#### Step 10 — Duplicate identity and quality ranking

- **`TrackIdentity`:** NFKC, case folding, whitespace collapsing and quote/dash folding.
- **Matching:** the MusicBrainz ID override and the 2-second duration guard.
- **`QualityScore`:** with `CODEC_FACTORS` and the 10 % tie band.
- **`pick_preferred`:** applies the full ranking from §3.10.
- **Tests:**
  - Every rule row and worked example in §3.10.
  - Normalization cases.
  - Proptest: exactly one copy is preferred, and the choice doesn't depend on input order.
- **Commit:** `Add duplicate identity and quality ranking`

### Phase 3 — Library (`sap-library`)

#### Step 11 — Configuration, paths and logging (`sap`)

- **`Config`:** serde with defaults for every §3.15 key. Unknown keys produce warnings. On first
  run, a fully commented default `config.toml` is written.
- **`Paths`:** the XDG locations of C1, with overrides. The playlist directory defaults to
  `~/Music/Playlists`.
- **Logging:** the `tracing` file appender, with `SAP_LOG` and `-v`.
- **Tests:**
  - Defaults round-trip.
  - The written default file parses back to the defaults.
  - An unknown key produces a warning, not an error.
  - Path resolution under a temporary `HOME` / `XDG_*`.
- **Commit:** `Add configuration, paths and logging`

#### Step 12a — Database schema

- **`LibraryDb`:**
  - The open, migrate and pragma sequence (WAL, foreign keys, busy timeout). A database from a
    newer sap is refused.
  - The schema from §4.7 as SQL migrations, including `track_artists`, the preferred flags and
    the indexes.
- **Column encodings** for codecs, bitrate modes, channel layouts, source statuses and times.
- **`LibraryFixture`:** a builder for tests that writes sources, artists, albums, tracks and track
  artists directly.
- **Tests:**
  - Migrations validate, apply from empty, and are idempotent.
  - Pragmas, foreign keys, cascades and `CHECK` constraints.
  - Every column encoding round-trips.
  - The fixture merges artists and albums by normalized name.
- **Commit:** `Add library database schema`

#### Step 12b — Read queries

- **`LibraryRead` port** in `sap-core`.
- **`ReadConn`:** implements `LibraryRead` for sources, artists (both the album-artist and
  track-artist views), albums, tracks, and the track sets behind *All artists* and *All albums*,
  with counts.
- **Tests:** each query against fixture data, including sorting with sort names and ignored
  articles.
- **Commit:** `Add library read queries`

#### Step 13 — Tag reader

- **`TagReader`** (lofty → `Track`) normalizes:
  - "n/N" track and disc numbers, and years from full dates;
  - multi-value fields, keeping each artist value separate;
  - sort tags and the compilation flag;
  - ReplayGain and MusicBrainz IDs.
- **CBR vs VBR** is detected for MP3.
- **Cover art** isn't read while scanning (`ParseOptions::read_cover_art(false)`). Step 18 reads
  it on demand. lofty can't report art it skipped, so `has_embedded_art` was dropped from `Track`
  and the schema: the art resolver looks for embedded art only when an album has no cover file.
- **As built:**
  - Several values of one tag are joined with `; ` (artists also stay separate in `artists`).
  - The year prefers the original release date, then the recording date, year and release date.
  - Opus `R128_*_GAIN` is converted to ReplayGain when there's no ReplayGain tag.
  - lofty keeps the Xing/Info/VBRI header private, so `tags::mpeg` reads the first frame itself.
    A CBR MP3's bitrate comes from that frame (lofty's average is a few kbps off).
  - A JPEG's first bytes look like an MPEG sync, so it fails as a parse error, not "unsupported";
    the scanner only reads audio extensions anyway.
  - New fixture `audio/id3-chunk.wav`: ffmpeg can't write an ID3v2 chunk into WAV, so
    `cargo xtask fixtures` writes the tag (ID3v2.3, as Mp3tag does) into a scratch MP3 and moves it
    into the WAV as an `id3 ` chunk. The other fixtures regenerate byte-identical.
- **Tests:**
  - Every committed fixture against `MANIFEST.toml`.
  - Sample-library tests (ignored) over the real `.m4a` copies.
- **Commit:** `Add tag reader`

#### Step 14a — Source ports and folder source

- **Ports in `sap-core` (§4.10):**
  - `SourceProvider`: `info` (kind, location, capabilities), `list` (every item with its
    `ChangeToken`, plus what was skipped and why), `read` (an item's `Track`).
  - `StreamOpener` and `MediaStream` (read, seek, `is_seekable`, `byte_len`), shaped like
    symphonia's `MediaSource` so the decoder's adapter is trivial.
  - `CancelToken`, shared by listing and scanning.
- **`FolderSource`** in `sap-library::sources`:
  - Walks the folder, following symlinked directories, with loop detection by canonical path.
  - Lists files with an audio extension (case-insensitive); the tag reader then probes the
    contents, so a misnamed file still reads as what it is. Hidden entries (`.name`, including
    macOS `._` files on shared drives) are skipped.
  - Change token = size + mtime.
  - Unreadable directories and files, dangling symlinks, loops and non-UTF-8 paths are skipped
    and reported, never fatal. An unreachable root is `Unavailable` (step 15 marks it missing).
  - Opens any local file as a `MediaStream`.
  - `SourceRegistry` waits for the library service (step 19), which is its first user.
- **Performance (measured over sshfs to a Raspberry Pi, 725 files in 481 directories):** a cold
  listing is one round trip per directory, so the walk uses 8 threads (0.45 s → about 0.11 s);
  directories are identified by device and inode instead of `canonicalize`, and only audio files,
  links and directories are `stat`ed. Symlinked directories are walked in sorted rounds after the
  real tree, so locators stay stable.
- **Tests:** listing a temporary tree of fixtures (nested, misnamed, hidden, non-audio, wide and
  deep), change tokens, every skip reason (Unix-only where they need symlinks or permissions),
  two links to one directory, cancellation, reading and opening items.
- **Commit:** `Add source ports and folder source`

#### Step 14a′ — lofty fork that skips cover art

- **Why (measured over sshfs):** with `read_cover_art(false)`, lofty 0.25.5 still transferred
  every cover except FLAC's: ID3v2 (MP3, WAV, AIFF) read picture frames to discard them, MP4 read
  the whole `ilst`, Ogg reads the whole comment packet. About 88 KB of each 158 KB per `.m4a` in
  `~/Music` was cover art.
- **Fork:** `github.com/shumatech/lofty-rs`, branch `skip-cover-art` (commit `c56d2ef9`, on the
  0.25.5 tag): ID3v2 frames and padding are skipped by seeking, IFF ID3 chunks are parsed in place, MP4
  `ilst` is parsed in place without art. Ogg is left for later (a page-spanning comment reader;
  Opus needs the packet length). lofty's tests pass plus new ones; sap reads identical tags from
  all 10,851 local audio files.
- **sap:** `[patch.crates-io]` pinned to the commit by HTTPS URL; `deny.toml` allows that git
  source.
- **Upstreaming later:** lofty's guidelines require the human contributor to write every doc
  comment, disclose AI use, and not submit mostly AI-generated work, so it needs Scott's own pass.
- **Commit:** `Use lofty fork that skips cover art`

#### Step 14b — Scanner and library writer

- **`Scanner`:**
  - Lists the source, reads tags in parallel (scoped threads, 4–8: a 100 Mbps link is saturated
    from 4), and upserts in batched transactions (about 500 rows).
  - Tag reads open files with `posix_fadvise(RANDOM)` (rustix), so the kernel doesn't read ahead
    past the parts lofty seeks over (about 60 KB per `.m4a`).
  - Reports progress at most 10× per second, and can be cancelled.
- **Library writer** (`WriteConn`): sources, tracks, albums, artists and credits. The test
  fixture's insert SQL moves onto it.
- **Album artist resolution** with the §3.6 fallbacks, per album title within a directory.
- **Tests (integration, against temporary folders of fixtures):**
  - The resulting rows.
  - A misnamed extension.
  - Unreadable files and symlink loops are counted and skipped.
  - Cancellation.
  - Compilation and *Various Artists* grouping.
- **As built:**
  - `album_artist::resolve` (pure, unit-tested): a track's own tag, else its album's most common
    album artist tag, else *Various Artists* (compilation flag, or differing artists), else the
    one artist; tracks without an artist tag don't count.
  - `WriteConn` (`LibraryDb::write`) upserts tracks by locator, replacing credits; `LibraryFixture`
    now writes through it, so the read tests exercise the real writer.
  - `Scanner`: batches of whole directories (path order puts a subdirectory's files between its
    parent's, so items are grouped by parent explicitly); 8 threads per batch with results over a
    channel, progress from the main thread; failures logged with `tracing` and reported with their
    error chain. Cancelling keeps written batches.
  - The MP3 CBR/VBR probe reads 4 KB at a time instead of a fixed 64 KB, since with read-ahead off
    every byte requested crosses the network.
  - `TagReader` reads through a 1 KB buffer: each lofty seek refills it, so 8 KB transferred twice
    as much. Measured scanning `~/Music` over sshfs (739 files): 2.8 s and 44 KB per file with
    8 KB, 1.3 s and 21 KB per file with 1 KB (the floor found by hand was about 17.5 KB). Local
    scans are unchanged (10,089 files in 0.38 s).
- **Commit:** `Add library scanner`

#### Step 15a — Incremental rescan and missing sources

- **`ScanPlan`:** diffs the listing against the source's rows by size and mtime: added, changed,
  unchanged and removed files. A full rescan reads every file. A row under anything the listing
  skipped (an unreadable directory, say) is never removed.
- **Only touched directories are written:** a directory with an added, changed or removed file is
  rebuilt from its rows plus the files re-read, its album artists re-resolved (§3.6), and every
  track in it rewritten; unchanged files are never re-read. A changed file that no longer reads
  keeps its old row (and old token, so it's retried).
- **Missing sources (§3.9):** an unreachable source is marked `missing` and keeps its tracks. So
  is one whose listing is suddenly empty while it has tracks: an unmounted share often leaves an
  empty directory behind.
- **Status:** `scanning` while scanning, then `ok`; cancelling restores the previous status.
- **Orphans:** albums and artists left without tracks are deleted.
- **Tests:** touching, modifying, deleting and adding files, then asserting each diff and the
  rows; an unmount (renamed folder) and an emptied mount point; an unreadable subdirectory;
  album artists re-resolving when a sibling changes; a full rescan; status changes.
- **Not done:** moves and renames are a removal plus an addition, so their tags are re-read.
  Carrying rows over by file name, size and mtime is a possible later optimization.
- **As built:** `tracks_source` became `(source_id, directory)` (in the unreleased 0001
  migration): without it, loading each touched directory's rows scanned the whole source, and a
  local first scan of 10,089 files took 0.79 s instead of 0.40 s.
- **Measured:** a no-change rescan of `~/Music` over sshfs is the listing alone: 0.14 s cold,
  6 ms warm, no file opened. Locally, 10,089 files rescan in 18 ms.
- **Commit:** `Add incremental rescan`

#### Step 15b — Nested folders and source removal

- **Nested folders:** a folder inside an existing folder source is refused ("already covered by
  ~/Music"), compared by canonical path; adding a parent of existing sources offers to merge
  them into it.
- **Merging:** the children's tracks move to the parent without a rescan (locators don't change),
  the children are removed, and the parent takes the best priority among them.
- **Removing a source** deletes its tracks and the orphans they leave.
- **Tests:** every nested-folder rule, merging, removal.
- **As built:** `sources::place_folder` returns a `Placement` (`New`, `Same`, `Inside`,
  `Contains`); the UI's prompts arrive with the Sources view. `WriteConn::merge_sources` and
  `remove_source` renumber priorities 1, 2, 3…; removal cascades to tracks and credits and then
  removes orphans. Re-ranking duplicates after a removal is step 16.
- **Commit:** `Add nested folder rules and source removal`

#### Step 16a — Album identity across sources

- **Album identity (§4.7):** a track joins the album with its MusicBrainz release group, else one
  with the same normalized (album artist, title) whose year agrees: equal, or unknown on either
  side, preferring an equal one. Different known years stay apart (Peter Gabriel's four
  self-titled albums); a yearless copy joins its album, which then takes the year. A release
  group also merges copies whose titles differ (`Abbey Road` vs `Abbey Road (Remastered)`).
- **Schema (unreleased 0001):** an index on `albums.mb_release_group_id`.
- **Tests:** two *Greatest Hits* by different artists stay apart; same-titled albums of different
  years stay apart; FLAC and MP3 copies of an album merge into one album; a yearless copy joins
  and fills in the year; release groups merge differently titled copies.
- **Commit:** `Merge albums across sources`

#### Step 16b — Deduplicator

- **Re-ranking:** every `WriteConn` change records the copies it touched (identity keys and
  MusicBrainz recordings), and `commit` re-ranks those groups first with `core::dedup` (group,
  then `pick_preferred`), so scans, source removal and merges all stay consistent. Exactly one copy
  per group is preferred.
- **`copy_group`** (new column, unreleased 0001): the preferred copy's id for every copy in a group
  of two or more. The alternates count uses it, so copies matched only by MusicBrainz recording ID
  count too (the step 12b note).
- **Tests:**
  - FLAC and MP3 sources: one album shown, with the FLAC tracks.
  - Removing the FLAC source promotes the MP3s without a rescan.
  - Adding a better source upgrades tracks in place.
  - Mixed-format album completion.
  - Sample-library dedup test (ignored): `music/` and `overlap/` as two sources.
- **As built:** `dedup::rerank` runs inside `WriteConn::commit`; rows are clustered by shared key
  or recording first, so `core::dedup::group` (which compares every pair) runs per cluster. A
  local first scan of 10,089 files went from 0.40 s to 0.45 s; rescans are unchanged.
- **Commit:** `Add duplicate resolution to the library`

#### Step 17 — Filter-to-SQL

- **`SqlQuery`:** turns the filter AST into a parameterized `WHERE` clause with joins.
- **Fields:** `source=`, and `artist=` / `albumartist=` against the right tables.
- **Counts** honor the filter.
- **Tests:**
  - Each operator and field against a fixture DB.
  - Values are always bound, checked with an injection-shaped value.
  - Counts under a filter.
- **As built:**
  - `Browse` carries the parsed `Query`; `ReadConn` applies it with the preferred-copy condition
    to every Library query, so counts and totals follow it. Explicit `TrackSet::Tracks` (queue,
    playlists) are never filtered.
  - Case- and accent-insensitive matching through `sap_fold` (`sap_core::text::fold`, shared with
    `SortKey`), registered on the read connection; rusqlite's `functions` feature.
  - Bare words match a precomputed folded `tracks.search` column (unreleased 0001): title,
    artists, album artist tagged and resolved, album, separated so a match can't span fields.
    Album, album-artist, credit and source lookups are uncorrelated `IN` subqueries.
  - Measured on 100k tracks: a word search ran all four Library queries in 613 ms with
    query-time folding and correlated subqueries, 72 ms now. DESIGN.md §7.7's target is revised
    to about 20 ms per filtered query (substring scans cost about 13 ms per 100k rows; 5 ms would
    need an FTS5 trigram index).
- **Commit:** `Add filter queries to the library`

#### Step 18a — Thumbnail cache and album art

- **`ThumbCache`:** on disk (`~/.cache/sap/art/`), keyed by the source image's path, mtime and size
  (SHA-256). Stores the image shrunk to at most 640 px on a side (what sap-ui decodes to) as JPEG,
  written atomically. After the first view, a cover is never read over the network or decoded at
  full size again.
- **`ArtResolver`** (implements `ArtProvider`) for albums and files outside the library:
  - Cover files named by `library.cover_names` (`cover`, `folder`, …, case-insensitive, `.jpg`,
    `.jpeg`, `.png`, `.webp`) in each of the album's directories, preferred copies first; then the
    parent directories, for `CD1/`/`CD2/` layouts; then embedded art from the album's first tracks
    (at most 3 tried, since each costs a file read); `prefer_embedded_art` swaps files and
    embedded. Nothing found → the generic image.
  - An image that doesn't decode falls through to the next candidate.
  - `TagReader::read_cover` reads a front cover (else the first picture) with lofty.
- **Costs (step 3):** reading embedded art with lofty takes under 1 ms even for a 6.6 MB cover.
  Decoding it is what costs: about 1–5 ms per megapixel, up to about 45 ms for a 3000×3000 cover.
  The scanner reads tags with `read_cover_art(false)`; art is read here, on demand.
- **Tests:** every rung in a temporary directory, case-insensitive names, `CD1/`/`CD2/`, embedded
  art, `prefer_embedded_art`, a corrupt image falling through, a file outside the library, and
  the cache (hits, regeneration on mtime change, atomic writes).
- **Commit:** `Add album art resolution and thumbnail cache`

#### Step 18b — Artist images, remembered art and cache eviction

- **Artist images:** `library.artist_images` (`artist.*`) in a directory of one of the artist's
  tracks (the first 8), then its parents up to the top of the source.
- **Remembered results:** the album art found (`albums.art_path`, `art_source`: file, embedded,
  none) and artist image (`artists.image_path`, empty for none), so the search runs once per
  album and artist. The resolver writes them through its own connection; they're a cache, so a
  failed write only means searching again. A remembered file that's gone is searched for again.
- **Invalidation:** a scan that rewrites a directory forgets the results for its albums and
  artists, before and after the rewrite; so do removing and merging sources. Changed art settings
  forget every result (a fingerprint in the cache directory).
- **LRU eviction:** `library.art_cache_size` (`ByteSize`, default `"200 MB"`, 0 keeps none) limits
  the thumbnail cache. Hits update a thumbnail's mtime (at most hourly); a write that takes the
  total over the limit evicts the least recently used down to 90%. Stale temporary files are
  deleted.
- **Tests:**
  - Artist images up the tree, not above the source, and for credited artists.
  - Results remembered, nothing found remembered, a vanished file searched again, new settings,
    removing a source, and a rescan forgetting only the directories it rewrote.
  - LRU order, eviction to 90%, existing files counted, a limit of 0, hourly touching, and
    temporary-file cleanup.
  - `ByteSize` parsing and writing, and the config key.
- **Commit:** `Add artist images, remembered art and thumbnail eviction`

#### Step 19a — Library service

- **`LibraryService` thread**, with `LibraryHandle`, the commands and the events (§4.4): add a
  folder (refusals and merging per §3.9), remove, rename, reorder, rescan one or all, cancel.
- **Scans** run one at a time on a scan thread with their own connection, so source commands
  don't wait for them. Write transactions begin `IMMEDIATE`.
- **`WriteConn`:** `rename_source`, `reorder_sources` (re-ranking the copies whose priority
  changed). **`sources::provider`** maps a kind and location to its provider.
- **Tests:**
  - Command and event sequences with a temporary DB: adding and scanning, relative paths, every
    refusal, merging, rename, reorder and remove, rescanning all in priority order.
  - With a fake source that lists until cancelled: commands while a scan runs, cancelling the
    running and queued scans, removing a source mid-scan, stopping the service.
  - An unreachable source, and a kind this sap doesn't know.
  - Sample-library scan through the service (ignored).
- **Commit:** `Add library service`

#### Step 19b — Interrupted-scan reset

- The headless `sap sources` commands planned here were built and dropped: subcommands would make
  a path argument such as `sources` ambiguous (§3.16).
- **`WriteConn::reset_interrupted_scans`:** starting the service marks sources left `scanning` by
  a sap that was killed or crashed as `ok`.
- **Tests:** a source left scanning is reset when the service starts.
- **Commit:** `Reset interrupted scans when the library service starts`

### Phase 4 — Audio (`sap-audio`)

#### Step 20 — Decoding

- **`TrackDecoder`:** symphonia 0.6 over a `MediaStream` from `StreamOpener`, with the libopus
  adapter registered (`opus` feature, on by default). Output is f32 interleaved `Block`s at the
  track's native rate.
  - Decodes the first block when opened, so an unplayable track fails before playback.
  - Skips damaged packets; 16 in a row is an error. A truncated file ends where its data does.
  - Seeks exactly: from 100 ms before the target (decoder warm-up), dropping frames up to it by
    packet timestamps. Ogg Opus timestamps include the pre-skip.
  - A seek after the reader reached the end makes a new reader on the same stream: symphonia's
    MP4 reader can't seek from there and its FLAC reader stops after one packet.
  - MP4 decoding stops at the length the sample table records, as ffmpeg does, which drops AAC's
    end padding (symphonia decodes whole packets). AAC's encoder delay at the start stayed until
    steps 45b–c (DESIGN.md §8.1).
- **Tests:**
  - Every fixture decodes to its format and length, matching the recorded length: lossless
    exactly, lossy within a packet, AAC in MP4 exactly plus its encoder delay.
  - Seeking lands exactly on the target, with the same samples as a straight decode (lossless
    identical, lossy within 0.01), including seeking back after the end.
  - A stream that can't seek plays but refuses to seek. The `StreamOpener` is used, content beats
    the extension, and a missing file is an `Open` error.
  - What isn't audio is refused; truncated and damaged files are an error or a dropout, never a
    panic. Frame and timestamp conversion.
  - Sample library: every file decodes, its length matches, and a seek to the middle is exact
    (ignored).
- **Commit:** `Add audio decoding`

#### Step 21 — DSP: resampling, channel mapping and gain

- **`Resampler`:** rubato's synchronous FFT resampler on 1,024-frame chunks, to the device rate.
  Its startup delay is dropped and `flush` completes a stream to exactly `round(n × to / from)`
  frames; consecutive tracks fed without flushing have no seam. Equal rates copy.
- **`ChannelMapper`:** a matrix for the standard WAV channel order: mono ↔ stereo, surround
  fold-down (centre and surrounds at −3 dB, LFE dropped, normalized against clipping), and extra
  device channels left silent.
- **`Gain`:** 20 ms linear ramps with no allocation, for the device callback; `volume_gain` is
  cubic (50 % ≈ −18 dB).
- **Tests:**
  - Resampled length is exact for 7 rate pairs and lengths from 0 to 100,003 frames; a 1 kHz
    tone keeps its frequency (zero crossings) and lines up within a frame; block sizes don't
    change the output; flush and reset start a new stream; channels stay apart; equal rates copy.
  - Channel mapping matrices, and nothing clips for 1–10 channels in and 1–8 out.
  - Gain ramps reach the target in 20 ms with no step larger than a ramp step, don't depend on
    block sizes, and turn from where they are; the volume curve.
- **Commit:** `Add resampling, channel mapping and gain`

#### Step 22a — Output backends

- **Ring:** `ring()` makes the engine's `Feeder` and the callback's `Renderer` around an rtrb
  buffer. The renderer doesn't lock or allocate: it applies the gain with ramps, fades out on
  pause (or goes silent at once) and stops reading, counts frames played, and drops audio pushed
  before a `clear`.
- **Backends:** `OutputBackend::open` picks a device and its format; `OutputDevice::start` builds
  the stream around a renderer. `CpalOutput` (`Backend`: auto, PipeWire, PulseAudio, ALSA, JACK;
  devices by id or name; f32 or converted samples), `NullOutput` (real-time pace) and
  `CaptureOutput` (as fast as frames arrive, with injected faults).
- **Features:** `pipewire` and `pulseaudio` on by default, `jack` off.
- **Tests:**
  - Ring: order and counting, whole frames only, gain ramps, the pause fade and resuming, pausing
    at once, clearing only earlier audio.
  - Null device pace; capture records exactly, records nothing while paused, refused opens and a
    lost stream.
  - Backend names, finding devices, an unbuilt backend; a real cpal stream on ALSA's `null`
    device (skipped where there's none).
  - A tone on the default device of each backend (ignored, for listening).
- **Manual:** `cargo test -p sap-audio a_tone_plays -- --ignored --nocapture`.
- **Commit:** `Add audio output backends`

#### Step 22b — Engine thread

- **`sap_core::status`:** `PlayerStatus` and `PlayState`.
- **Engine:** `AudioEngine` with `PlayerCommand` / `PlayerEvent` and a `PlayerHandle` that sends
  commands and reads the published status: load (paused or not, from a position, with a track
  gain), play, pause, toggle, stop, seek, volume, mute and device. Decode → map channels →
  resample → ring, 200 ms ahead. Pause and stop fade out; loads and seeks fade in. Device loss
  reopens with backoff and resumes from what was heard.
- **Output additions:** the renderer takes its first gain without a ramp; `Feeder::fade_in`;
  `Capture::hold` and `Capture::allow` to stall the test device.
- **Demo:** `examples/play.rs` (`--list`, `--backend`, `--device`; `p`, `s SECONDS`,
  `v PERCENT`, `m`, `i`, `d [DEVICE]`, `q` on stdin).
- **Tests:**
  - Playing to the end at the device format (exactly 48,000 frames for a second at 44.1 kHz;
    mono on both channels); a paused load plays nothing until play.
  - Pause plays only its fade and loses nothing; stop fades and unloads; seeking paused and while
    playing; loading partway.
  - Volume from the start, changed mid-track without a jump, and mute keeping the volume.
  - Unplayable tracks; a lost device reopened after refused opens, playing everything; choosing
    another device; no device at startup; dropping the engine.
- **Manual:** `cargo run -p sap-audio --example play -- <file>` on PipeWire, then with
  `--backend alsa`.
- **Commit:** `Add audio engine`

#### Step 22c — Playing at the track's rate

Found listening to 22b: a 48 kHz track played at 96 kHz on a USB DAC, because the engine opened
the device at its default rate (PipeWire's clock rate) and resampled everything to it.

- **cpal fork:** `shumatech/cpal`, branch `pipewire-node-rate` (0.18.2 plus upstream's `ec35008`,
  which sets `node.rate` so PipeWire switches the device's rate rather than resampling), pinned
  in `[patch.crates-io]` and allowed in `deny.toml`. Drop it when a cpal release has the fix.
- **Output:** `OutputBackend::open(device, rate)` opens at the rate asked for when the device
  offers it, else its default; `OutputDevice::rates` and `default_rate` report what it offers.
  `CpalOutput` reads the rates from the device's configurations at its default channel count and
  picks f32, else the default sample format, else the best offered at that rate.
  `NullOutput` plays any rate; `CaptureOutput::with_rates` and `Capture::rates` for tests.
- **Engine:** opens at the device's default rate at startup; a load reopens it at the track's
  rate when the device offers that and isn't already at it, or back at its default when it
  doesn't. A failed reopen is a lost device, retried at the track's rate. Reopening for any reason
  rebuilds the channel mapper and resampler for the new format (before, a device at another rate
  kept the old resampler).
- **Tests:**
  - Null and capture devices open at the rate asked for, or their default.
  - The sample format choice; the ALSA `null` device opened at 44.1 kHz.
  - The engine reopens at 44.1 kHz and plays the decoded samples untouched, then at 96 kHz,
    not again for a second 96 kHz track, and back to 48 kHz (resampled) for 22.05 kHz.
  - A device that plays one rate is never reopened; a refused reopen is retried and plays all
    of the track at its rate; a lost device comes back at the track's rate.
- **Manual:** play 44.1, 48 and 96 kHz files with the `play` example on each backend and watch a
  DAC that shows its rate. The tone test now asks for 44.1 kHz.
- **Commit:** `Play at the track's sample rate`

#### Step 23a — Playback clock

- **`clock`:** `PlaybackClock` maps frames taken from the ring to (entry, position) with segment
  markers: `restart` (load, seek, new device), `mark` (a gapless boundary), `heard`, and
  `advance`, which reports each boundary the device has passed, once. `frames_to_time` and
  `time_to_frames` move here; time to frames rounds, so the two undo each other.
- **Ring:** `Feeder::frames_pushed` and `frames_taken` (frames the callback has taken, played or
  dropped after a clear), so ring indexes line up across seeks.
- **Engine:** the status's entry and position come from the clock; no change in behaviour.
- **Tests:**
  - Segment-marker math: positions from where a track started, before its first frame is
    reached, at and after marks; each change reported once, several at once; restarting forgets
    the marks; conversions round-trip.
  - The ring's pushed and taken counts, with clears and pauses.
  - The engine's existing tests, unchanged.
- **Commit:** `Add playback clock`

#### Step 23b — Gapless playback

- **`SetNext(Option<NextTrack>)`:** the next track's entry, locator and gain. It's opened on a
  helper thread at once, so a slow source can't stall the engine, and can arrive any time before
  the current track has played out. The same entry again is ignored; Load and Stop drop it.
- **Gapless join:** when the current track's decoding ends and the next is open, its audio
  follows in the same ring. With the same source format the resampler carries on unflushed (no
  seam); otherwise it's flushed and rebuilt. `Resampler::owed` gives where the next track's first
  frame lands, and the clock is marked there. The track gain is now applied before resampling,
  so it changes exactly at the join.
- **Rate change:** when the device would be reopened for the next track's rate, the current track
  plays out and the device is reopened at the boundary, without a fade-in.
- **`Advanced{from, to, duration}`** fires when the clock passes the mark; `Finished` only for a
  track with nothing set to follow. A next track still opening when the current one has played
  out is waited for. The status shows the heard entry and its duration.
- **Before the boundary is heard:** a seek, a lost device or a different `SetNext` brings back the
  heard track (positioned where it's heard, without a fade for `SetNext`) and reopens the next one
  or drops it. A callback between reading the position and clearing the ring is heard twice; the
  tests hold the device meanwhile.
- **Errors:** a next track that won't open is an `Error` for its entry, and the current one plays
  on; a later `SetNext` can still follow it. A track that fails partway ends as usual
  (`Advanced` or `Finished`) after its `Error`.
- **Demo:** `examples/play.rs` takes several files and sets each next one as the previous starts.
- **Tests:**
  - `Resampler::owed` matches what a flush gives, and marks where the next stream's first frame
    lands.
  - A then B at one rate: exactly A's samples then B's, untouched; one `Advanced` with B's
    duration and no `Finished` for A.
  - `Advanced` fires at the boundary frame, not a frame before; the status follows it.
  - Resampled on a one-rate device: the same source rate gives exactly `round(2 s × 48 kHz)`,
    and a different source format is flushed and joined.
  - A rate change reopens the device between tracks; B plays untouched, with no fade-in.
  - Seeking near the end of A after B has started to follow; a lost device there; `SetNext`
    changed or cleared late; a next track that won't open, then another; `SetNext` after A
    has been decoded.
- **Manual:** `cargo run -p sap-audio --example play -- <album tracks in order>` on a gapless
  live album transcode.
- **Commit:** `Add gapless playback`

### Phase 5 — Application and UI (`sap-ui`, `sap`)

#### Step 24a — Terminal session (`sap-ui::terminal`)

- **`TerminalSession`** over a small `Console` trait (the real one is crossterm on stdout; tests
  use a fake with a main and an alternate screen that can refuse to report the cursor):
  - Full screen and inline viewport, and `switch(mode)`, including a new inline height.
  - Inline viewport handling from step 3:
    - The viewport is tracked from the drawn buffer's area.
    - The hidden cursor is parked on the viewport's top row after each frame, in column 1
      (step 30b: WezTerm moves a cursor in column 0 up a row when it re-wraps).
    - On a resize, sap clears from the start of the cursor's row down and reopens the viewport
      there, instead of ratatui's move-to-top-and-clear. From step 30b ratatui's backend reports
      the size the viewport was placed for, so a resize landing mid-draw can't trigger ratatui's
      handling.
    - No cursor-position reply means full screen, at start and on a switch.
  - `Terminal::clear` asks for the cursor position even in full screen: `force_redraw` uses
    `Terminal::resize` instead (found in step 5b).
  - A `ScreenHook` (implemented by `ArtworkCache`) told before leaving a screen and after
    entering one: switches between full screen and inline, suspend and resume (step 5b's kitty
    rule).
  - Suspend and resume (the caller stops the process; `signal-hook` comes with the app).
  - `ui.inline_exit`: clear the player, or keep it with the prompt below.
  - Modes (raw, bracketed paste, keyboard flags, alternate screen, mouse in full screen only)
    are turned off newest first on close, on drop, and after a failed setup.
  - A panic hook that restores the terminal before the previous hook prints.
  - Keyboard enhancement flags, pushed only when the terminal answered the kitty keyboard
    query, which the graphics probe now sends too (`GraphicsCaps::keyboard`).
- **Tests:**
  - `TerminalSession` against the fake: each mode's setup and teardown order, inline placement
    (and at the bottom of the screen), a switch out and back, a new inline height, a resize,
    forced redraws, suspend and resume in both modes, both inline exits, no cursor reply at start
    and on a switch, a failed setup, and dropping the session.
  - The probe spots the keyboard protocol's reply, and sends its query outside tmux passthrough.
- **Manual:** `cargo run -p sap-ui --example terminal` (add `--full` or `--keep`): switch, change
  the height, resize the window, `Ctrl-L`, suspend and `fg`, and panic, in the step 3 terminals.
- **Commit:** `Add terminal session`

#### Step 24b — Themes and icons (`sap-ui::theme`)

- **`Theme`:**
  - A style for each `StyleKey` (31 semantic elements, `list.gutter` added in 27a, named as in §3.14).
  - Found in the themes directory, then the built-ins in `crates/sap-ui/assets/themes`
    (`default`, `mono`, `catppuccin-mocha`, `gruvbox-dark`, `nord`, `solarized-light`), each
    styling every key.
  - `extends`: palette entries override by name, styles replace by key. A user theme extending
    its own name gets the built-in. Loops, missing themes and bad TOML are errors.
  - Colors: palette names, hex, 0–255 indexes, ANSI names and `default`. Attributes: `true` adds,
    `false` removes.
  - Unknown keys, style names and colors are warnings; a bad palette entry is dropped.
  - `NO_COLOR` forces `mono` (`Theme::choose`). `uses_color()` for the artwork placeholder.
- **`Icons`:** the Unicode, ASCII and Nerd Font sets (`IconSet`) for the play state, repeat,
  scanning and row marks.
- **Tests:** every built-in loads cleanly and styles every key, every color form, `extends`
  (palette and style overrides, a user theme over a built-in, a chain of user themes), warnings,
  errors (missing, loop, bad TOML, wrong type, a path for a name), `NO_COLOR`, and the icon sets.
- **Commit:** `Add theme loading`

#### Step 25a — Key chords, actions and default bindings (`sap-ui::keymap`)

- **`KeyChord`:** a key and its modifiers, from crossterm's `KeyEvent` (shift folded into the
  character, `BackTab` as `Shift-Tab`), parsed from config text (`ctrl-r`, `alt-up`, `K`, `g g`)
  and shown long (`Ctrl-R`), short (`^R`, `␣`) or in ASCII.
- **`Action`:** every command, named as in `[keys]` (`move_up`, `next`).
- **`KeyContext`:** Global, List, the modes and their panes, the text inputs (filter, quick-find,
  prompts, help search) and the dialogs, each with a parent. Lookup goes from the context up
  through its parents to Global (context → mode → global). In a text input, printable keys go to
  the field.
- **`Keymap`:** the default bindings of §3.3–§3.12, with a description for each, and lookup
  including two-key sequences (for vim's `gg`).
- **Tests:**
  - Chord conversion from key events, parsing, display and round trips.
  - Resolution order, text inputs, sequences.
  - No conflicting defaults within a context, no context shadowing what it inherits, no plain
    letters in Global but `q`, no `Ctrl-M`/`Ctrl-I`/`Ctrl-H`.
- **Commit:** `Add key chords and default bindings`

#### Step 25b — Keymap presets, overrides and help

- **`Keymap::build(preset, overrides)`:** the defaults, then the `vim` `Preset` (`j` `k`, `g g`
  `G`, `Ctrl-D` `Ctrl-U`, `h` `l`; the picker's "type a path" moves to `:`), then `[keys]`
  (`context.action` = keys, replacing that action's keys there; `[]` unbinds).
  - A key taken from another action in the same context leaves it.
  - Warnings for unknown names and keys, printable keys in a text field, and keys a narrower
    context binds to something else.
- **Help items** are generated from the keymap:
  - `help_bar`: per-context items with labels and priorities, keys from the bindings (`↑↓`,
    `⇧↑↓`, `Alt↑↓` run together), dropped when unbound.
  - `help_overlay`: every key that works in the context, grouped from the context up to Global,
    without keys a nearer context takes over or printable keys in a text field.
- **Tests:**
  - The vim preset, including `g g` in the picker, and that it stays free of conflicts.
  - Override merging: replacing, unbinding, new context bindings, taking keys, and warnings.
  - Help bars match DESIGN.md's (global, library, queue) and follow overrides; overlay groups.
- **Commit:** `Add keymap presets, overrides and help`

#### Step 26a — Progress bar, tab bar and help bar (`sap-ui::widgets`)

- **Widgets:**
  - `ProgressBar`: every progress style, the knob, the paused style.
  - `TabBar`: the modes with their keys, and a status area for scan progress or a toast.
  - `HelpBar`: keymap help items, dropping the lowest priority first and always keeping help
    (top 3 below 60 columns, §3.13).
- **Snapshot tests** with `insta`: the buffer's text plus a compact style map (§7.3).
- **Tests:**
  - Snapshots of every progress style, playing and paused, at several widths, in `default` and
    `mono`.
  - The tab bar with a status area, at several widths.
  - Help-bar item dropping at narrow widths.
- **Commit:** `Add progress bar, tab bar and help bar widgets`

#### Step 26b — Text field (`sap-ui::widgets`)

- **`TextField`** on `tui-input`: editing from key chords (characters, `Backspace`, `Del`, arrows,
  `Home`/`End`, word moves, the keymap's `clear_line` and `delete_word`) and pastes, drawn with
  horizontal scrolling, the cursor position, and a placeholder.
- **Tests:** text-field editing keys, wide and combining characters, scrolling, snapshots.
- **Commit:** `Add text field widget`

#### Step 27a — Rich list (`sap-ui::widgets`)

- **`RichList<T: ListRow>`** with a `ListState` (cursor, scroll offset, page size):
  - Variable-height rows; only the rows in view are drawn, and a row cut off at the bottom is
    drawn clipped.
  - Wrap-around `↑`/`↓`; `PgUp`/`PgDn` by the rows in view; `Home`/`End`.
  - A pinned pseudo-row (*All artists*, *All albums*) that stays at the top while the rest
    scrolls. (Dropped later: `Home` landing on it without scrolling the rest back looked like a
    stuck display, so it scrolls with the rest.)
  - Selection display: the `▌` gutter and `list.selected` in the focused pane, `▸` and
    `list.selected.blur` in the others, and marked rows (the queue's block selection).
- **Tests:**
  - Scrolling and wrap math with mixed row heights.
  - The pinned row stays visible.
  - Snapshots: focused and unfocused, pinned, marked rows, clipped rows, both themes.
  - Proptest: the cursor row is always fully in view after any moves and resizes.
- **Commit:** `Add rich list widget`

#### Step 27b — Quick-find (`sap-ui::widgets`)

- **`QuickFind`:** a query field and nucleo matching over the rows' search text, ordered by score
  (ties keep list order), narrowing the `RichList`; match highlighting with `list.match`; the
  `/query▏ 6 of 318` status for the pane border.
- **Tests:**
  - Quick-find narrowing, ordering and highlight spans, including wide and accented text.
  - The cursor goes to the best match while typing; opening and closing keep it on its entry;
    when the rows change, the caller's index (found by key) keeps it.
  - Snapshots.
- **Commit:** `Add quick-find`

#### Step 28 — Player panel

- **`PlayerPanel`:**
  - Compact and expanded layouts, with the artwork column.
  - Status indicators.
  - Missing-metadata rules.
  - The *nothing playing* state.
- **Tests:** snapshots matching the §3.4 mockups (compact, expanded, `blocks` art, ASCII art, no
  art, paused), plus missing-field and long-name cases.
- **Commit:** `Add player panel`

#### Step 29a — Components, intents and the screen (`sap-ui`)

- **`Component`:** `context`, `handle(Action)`, `key(KeyChord)` for typing, `render`, `help`, and
  `Handled` (consumed, an intent, or not handled). **`ViewCtx`:** the queue, player status,
  library, theme, icons, keymap, artwork and UI settings, read-only.
- **`Intent`:** what the app is asked to do, starting with quit, show a mode, toggle display and
  layout, redraw, suspend, and transport.
- **`Screen`:** composes the tab bar, manager area, player and help bar in full screen, and the
  player and help bar inline. Keys go to the focused view first, then become global intents.
  Until the views exist (steps 32–37), each mode shows an empty pane.
- **Tests:** every global key reaches the right intent, in both display modes; the focused view
  sees keys first; typing in a text context; sequences; snapshots of both display modes.
- **Commit:** `Add components, intents and screen`

#### Step 29b — App loop and test harness (`sap`)

- **App:** `App`, `AppState`, `AppEvent`, `EventBus` and `IntentExecutor`: `recv → update →
  maybe render`.
- **`AppHarness`:** fake player, in-memory library, and key scripts (§7.4). The manual clock joins
  it with its first user (toasts, step 39); the real run loop (terminal, input and ticker
  threads) comes with step 30.
- **Tests:**
  - Event-loop dispatch.
  - Global keys reach the right state changes and commands.
  - Harness self-tests.
- **Commit:** `Add application loop and test harness`

#### Step 30a — Playback controller (`sap::app::playback`)

- **`PlaybackController`:**
  - Load and `SetNext` as the queue, the current entry and the repeat mode change; the queue
    follows `Started`, `Advanced` and `Finished`.
  - Repeat modes. Repeat one, and repeat all on a one-entry queue, load the track again when it
    finishes (the engine can't follow a track with itself). `playback.gapless = false` loads
    each track when the one before finishes.
  - Skipping missing files: a track that won't load, or won't open as the next one, is marked
    missing (A19) and skipped.
  - Transport keys: play from the queue, next, previous (restarting after 3 s), stop.
- **Tests (scenarios):** play through a queue, next, previous-restart, repeat one and all, a
  one-entry queue, missing files skipped (marked, failed loads, failed next tracks), end of
  queue, gapless off, and a repeat change resetting the next track.
- **Commit:** `Add playback controller`

#### Step 30b — Run loop and inline player (`sap`)

- **Run loop:** the terminal session, input and ticker threads, the engine and the library,
  and the effects applied to the terminal.
- **`sap PATH…`:** queues files in natural order and starts inline (§3.5), with `--inline` and
  `--fullscreen`.
- **Input reader:** pauses around the cursor-position queries that place an inline viewport,
  and while suspended (found in kitty: `Ctrl-P` inline lost the reply and fell back to full
  screen after 2 s). A fallback to full screen tells the artwork cache, so kitty images are sent
  again on the alternate screen.
- **Inline resize** (found in kitty and WezTerm):
  - The cursor parks in column 1: WezTerm moved a column-0 cursor up a row on re-wrap.
  - ratatui's backend holds the placed size, so its own resize handling never runs.
  - kitty on a full screen still leaves the old player's top rows (its re-wrap leaves the
    cursor below its line). No terminal-specific rules, by choice.
- **Artwork flicker** (found in kitty, WezTerm and Alacritty): each track was a new artwork key,
  so the same cover was decoded and encoded again and the player showed the placeholder
  meanwhile. The worker now shares decoded and encoded art by content, and the player keeps its
  last artwork until the next is ready.
- **Also:** `--theme` and `--no-art` (§3.16); sap refuses to start without a terminal, before
  opening the library or the audio device. `Ctrl-L` redraws but doesn't probe again yet.
- **Tests:**
  - Collecting paths: natural order, folders, unsupported files, missing paths, links.
  - The command line, the starting display mode, the loop's tick timing, queuing paths, and
    nothing playable.
  - The input reader: keys and resizes, pausing only once it has stopped reading, a stopped
    reader. The session: a fallback tells the hook; draws say when they'll query; a resize
    clears the cursor's whole row; a resize mid-draw doesn't reach ratatui.
  - Artwork: the same picture for another track is shared, kitty images are sent once per
    screen, and a held slot keeps its artwork until the next is ready.
  - The startup integration tests stop at the missing terminal. (The inline snapshot is step
    29b's harness test.)
- **Manual:** run the inline player on a sample album in your terminals.
- **Commit:** `Add run loop and inline player`

#### Step 31a — Responsive layout (`sap-ui::screen`)

- **`Arrangement`:** how the screen fits a terminal size (§3.13, §3.5):
  - The expanded player drops to compact below 60 columns, or when the full screen is too short
    for it and the manager.
  - A full screen too short for the manager shows only the player and the help bar, as inline.
    Keys then go straight to global actions.
  - The help bar goes below 30 columns. The player already leaves out art below 40.
  - `inline_height()` is the inline viewport's height for the arrangement.
- **Shell:** the tab bar, manager area, player and help bar, drawn from the arrangement. The mode
  keys, `Ctrl-F`, `Ctrl-P`, `Ctrl-L` and `Ctrl-Z` came with steps 29 and 30.
- **Tests:**
  - The arrangement on each side of each rule.
  - Keys on a screen too short for the manager.
  - Snapshots at the §7.3 sizes (both layouts, full screen and inline), and at each boundary
    with block artwork.
- **Commit:** `Add responsive screen layout`

#### Step 31b — The app follows the terminal size (`sap`)

- **Resize events carry the size**, and the app keeps it. The starting display mode uses it too.
- **Inline:** when the arrangement's height changes on a resize (expanded ↔ compact, the help
  bar), the app asks for the new viewport height. The session places a new inline height where
  the cursor is, the same way it follows a resize.
- **Tests:**
  - Scenarios: narrowing and widening inline in each layout, full screen ignoring the width,
    switching inline ↔ full screen at a narrow width.
  - The session: a new inline height after a resize opens where the cursor went.
- **Commit:** `Fit the inline player to the terminal width`

#### Step 31c — Pane frames and `ui.borders` (`sap-ui::widgets`, `sap`)

- **`ui.borders`:** `full` (default) or `minimal`, read into `UiState` (§3.2 *Pane borders*).
- **`PaneFrame`:** lays out one or more panes side by side and draws their frames, returning each
  pane's inner area:
  - Full: a box per pane, the title in the top border and the status in the bottom one; heavy
    for the focused pane.
  - Minimal: a header row per pane (title left, status right; the focused title bold in
    `border.focused`, the others dim), and one `│` between neighbouring panes.
- `EmptyView` draws through it. Steps 32–34 build their panes on it, so each view handles both
  modes from the start. Dialogs, menus and the help overlay (steps 35, 39) keep their borders.
- **Tests:**
  - Snapshots: one, two and three panes in both modes, each pane focused in turn, a long title
    and status, and narrow panes.
  - The inner areas: what each mode gives a pane.
  - The config value and its error message.
- **Commit:** `Add pane frames with full or minimal borders`

#### Step 32a — Queue list (`sap-ui::views`, `sap`)

- **`QueueView`:** the queue in one pane drawn with `PaneFrame`, a `RichList` of the entries.
  - Title: `Queue · 12 tracks · 58:21 · 46:10 left`. Status: `7/12`, or `3 selected · 7/12`.
  - Each row starts with a state column (`▶` playing, `!` missing, `›` the cursor inside a block
    selection), then the number. Missing rows are dimmed and the playing row is `list.playing`.
  - One-line style: a table with a header row. Album goes first as the pane narrows, then Year.
    Below 60 columns rows are Title + Time, with the artist on a second line under the title.
  - Two-line style (`v`): the title, then `Artist — Album · Year · Genre · format · time`.
  - An empty queue says so, with the keys that fill it.
- **Cursor and selection:** they live in `PlayQueue`, so the view asks for them with
  `Intent::QueueSelect`: `↑` `↓` (wrapping), `PgUp` `PgDn` `Home` `End`, `Ctrl-↑` `Ctrl-↓`,
  `Ctrl-A`, `Esc`, and `c` (reveal the playing entry).
- `Screen` puts the view in the Queue mode's place.
- **Tests:**
  - Snapshots: both styles in both border modes, each column rule at its boundary, a block
    selection, playing and missing rows, an empty queue.
  - Scenarios for the movement and selection keys.
- **Commit:** `Add queue list`

#### Step 32b — Queue edits (`sap-ui::views`, `sap`)

- **Keys:** `Alt-↑` `Alt-↓` `Alt-Home` `Alt-End` (and `K` `J` `T` `B`), `i`, `d`/`Del`, `C`, `u`,
  and `⏎` to play the entry under the cursor.
- **Intents:** `QueueEdit` (move, remove, clear, undo) and `PlayEntry(EntryId)`. The executor
  applies them and tells the engine the new next track (`refresh_next`) after every edit, also
  when the playing entry was removed (the track after where it was).
- **The playing entry after it's removed** keeps playing and stays in the player: the app keeps
  it, and `ViewCtx.playing` hands it to the screen.
- **Tests:** scenarios for every key: the moves at the ends, play-next with and without a current
  entry, removing the playing entry, clear and undo, and the engine's next track after each.
- **Commit:** `Add queue edits`

#### Step 32c — Sort menu and quick-find in the queue (`sap-ui::views`, `sap`)

- **Sort menu (`s`):** a bordered menu over the queue (`SortMenu` keys), titled with what it
  sorts (`Sort 3 selected`, `Sort queue`). A key sorts and closes it; `Shift` + key sorts
  descending; `Esc` closes it. Drawn with a new `OverlayFrame` widget, which later dialogs reuse.
- **`QueueEdit::Sort(QueueSort)`:** the executor builds the `SortSpec` with
  `library.ignore_articles` and, for a shuffle, a seed from `Seeds` (fixed in tests). The options
  come in as `ExecutorOptions`.
- **Quick-find (`/`):** narrows the queue by title (file name when untitled); the cursor follows
  the match, and closing keeps it on the same entry. While narrowed, block selection and edits are
  off (the matches aren't in play order); rows changing underneath are matched again. The query
  shows at the left of the bottom border (after the title with minimal borders) in a new
  `pane.query` style, opposite the count.
- **Keys:** the block selection moves to `Ctrl-↑` `Ctrl-↓`; no default uses `Shift` with a
  movement key, which terminals keep for themselves.
- `w` (save) arrives with the save dialog in step 37.
- **Tests:**
  - Snapshots of the menu in both border modes.
  - Scenarios: every sort key ascending and descending, the shuffle with a fixed seed, sorting a
    selection, quick-find then `Esc`.
- **Commit:** `Add queue sort menu and quick-find`

#### Step 33a — Library panes (`sap-ui::views`, `sap`)

- **`LibraryView`:** Artists, Albums and Tracks drawn with `PaneFrame` (widths 3 : 3 : 4), each
  a `RichList` of rows read through `LibraryRead` and kept in the view:
  - Moving the highlight reads the panes to its right again (lazily, so held keys don't query
    for every row passed). A new artist puts the Albums cursor on its first album, a new album
    puts the Tracks cursor on its first track.
  - `ViewCtx.library_version`, bumped by the app on `LibraryEvent::Changed`, reads everything
    again, keeping each pane's cursor on the same artist, album or track when it's still there.
  - A read error shows once, across the Library, instead of the panes.
- **Pseudo-entries:** *All artists* and *All albums* first in their panes, with their totals in the 3-line style.
  Under *All albums* the track rows show the album.
- **Entry styles (`v`):** 1-line and 3-line artists and albums, 1-line and 2-line tracks, per
  pane. 3-line entries fall back to 1 line in a pane narrower than 20 columns (§3.13).
- **Artwork in entries:** through the frame's `ArtPainter` (`RichList::art`,
  `RowContext::draw_art`). Images draw only whole, so an entry cut off at the bottom of the pane
  shows the placeholder there (`ArtPainter::draw_cut_off`; `TextArt` draws its part). The
  selection's style leaves the artwork's columns alone (`ListRow::art_width`).
- **The row above the panes:** `Filter ▏` (the field itself is step 34) and the totals.
- **Keys:** `↑` `↓` `PgUp` `PgDn` `Home` `End`, `←` `→` between panes, `v`, and `t` for album
  artists ↔ track artists (the Artists title says which).
- **Empty library** (no tracks at all): the §3.6 message, and `⏎` opens Sources.
- **`sap`:** `library.artists` and `library.duplicates` set up the view.
- **Tests:**
  - Snapshots of the §3.6 mockups (both styles, *All albums*) in both border modes, artwork
    entries with a painter, a cut-off image entry, the empty library, a read error.
  - Scenarios: moving in each pane updates the ones to its right, focus, `v` per pane, `t`, the
    narrow-pane fallback, following a library change (in the view, and in the app against a
    `LibraryFixture`), the config's options.
  - `RichList` leaves artwork columns unstyled; the painter's cut-off mode.
- **Commit:** `Add library panes`

#### Step 33a′ — Album years (`sap-library`)

Found browsing a library built from `~/Music`: *Who Made Who* showed five times, because each
track carries its song's own year and albums were matched by the track's year.

- **`album::resolve`** (was `album_artist::resolve`) gives each track a `TrackAlbum`: the album
  artist as before, and the album's year, the latest of its tracks' years (DESIGN.md §4.7).
- **`WriteConn::put_track`** takes the `TrackAlbum` and matches albums by the album's year; each
  track keeps its own year.
- **Tests:**
  - Unit: an album is dated by its latest track, an undated track too; albums in one directory
    are dated separately.
  - Scans: a compilation with per-song years is one album, each track keeping its year; copies
    in two folders merge while same-titled albums of different years stay apart; a later track
    added on a rescan redates the album and leaves no empty album behind.
- **Commit:** `Date an album by its latest track`

#### Step 33b — Playing from the Library (`sap-ui`, `sap-core`, `sap-library`, `sap`)

- **Intents:** `Play(TrackSet)` and `Enqueue(TrackSet, Where)` (end, start, after the current
  track), carrying the view's `Browse`. The executor reads the tracks through `LibraryRead`.
- **`library.enter`:** `append` (default), `replace` (a track brings the rest of its pane), or
  `next`.
- **Keys:** `⏎` plays, `a` `A` `i` add. Undo in the Queue undoes an add.
- **Reveal (`c`):** `LibraryRead::locate(TrackId)` gives the playing track's album and artist;
  the view selects the artist, album and track (in the track-artist view, the track's artist).
- **Tests:**
  - Scenarios for every key and `library.enter` value, through the app against a
    `LibraryFixture`.
  - `locate` against the fixture, including a track with no album artist tag.
- **As built:**
  - `Intent::Enqueue { tracks, at }` and `Intent::Play { tracks, at, from }`, where `tracks` is a
    `LibraryTracks` (the set and the view's `Browse`) and `Where` is end, start, next or replace.
    The executor's `execute` takes the `LibraryRead`.
  - With `library.enter = "replace"`, `⏎` on a track replaces the queue with the whole pane and
    plays from that track, so previous reaches the tracks before it.
  - `c` focuses the Tracks pane. In the track-artist view it picks the first credited artist
    that's listed; anything not listed leaves its pane on the *All* entry.
  - Nothing is played or added from an unreadable library; a read error in the executor is
    logged until toasts (step 39).
- **Commit:** `Play from the library`

#### Step 33c — Narrow Library (`sap-ui::views`)

- **Below 60 columns:** one pane at a time at full width, with a breadcrumb in its title
  (`Pink Floyd › Wish You Were Here`). `→` drills in and `←` goes back up.
- **Tests:** snapshots at 59 and 60 columns, drilling in and back out, reveal while narrow.
- **As built:** only drawing changes, since `←` `→` already move the focus. The Albums pane's
  breadcrumb is its artist (or *All artists*), the Tracks pane's its artist and album (or *All
  albums*). The narrow width is the manager area's, `PANES_MIN_WIDTH` (60).
- **Commit:** `Add narrow library layout`

#### Step 34a — Filter bar (`sap-ui`, `sap`)

- **Time in the UI:** `ViewCtx::now` comes from the app's `Clock` (a `ManualClock` in the
  harness). `Component::wake_at` gives the next moment a view has something to do, and the run
  loop waits no longer than that.
- **The bar:** `Tab` / `Shift-Tab` focus it (`KeyContext::Filter`), and typing edits a
  `TextField` with the terminal cursor in it. 150 ms after the last edit the text is parsed:
  - Valid: the panes are read again under the new filter, each cursor staying on its entry.
  - Invalid: the last valid results stay; the error takes the totals' place on the right, in
    `text.error`, and the part at fault is underlined.
- **Keys:** `⏎` or `Tab` returns to the panes (an edit still pending applies at once); `Esc`
  clears the filter and returns; `Ctrl-U` and `Ctrl-W` from the text field.
- **Tests:**
  - Debounce timing with the manual clock: nothing at 149 ms, applied at 150 ms, each edit
    starting the wait again; `⏎` applying at once.
  - Error display snapshot, the last valid results kept.
  - `Esc` clears; the totals summary under a filter; play and enqueue carry the filter.
  - The run loop's wait honours `wake_at`; typing a filter through the app harness.
- **As built:**
  - `Component::wake(ctx)` as well as `wake_at`: the app calls it on each `Tick`, so a filter
    due while the Library isn't drawn (inline) still applies, and the loop doesn't spin on a
    wait of zero.
  - The error underlines its span (`TextFieldWidget::marked`) instead of a caret line below, so
    the layout doesn't move; when the row is too narrow for the message, only the underline
    shows.
  - `FakeLibrary` applies bare words of a filter, for the view's tests.
  - Focus shows: while the bar has focus every pane is drawn unfocused and the prompt takes the
    new `filter.prompt.focused` style; `filter.prompt` is now dim, like an unfocused border, in
    every built-in theme.
- **Commit:** `Add the library filter bar`

#### Step 34b — Filter history (`sap-library`, `sap-ui`, `sap`)

- **The app talks to the library service:** a `LibraryControl` port in the app (implemented
  by `LibraryHandle`), the service started by `run_tui` on the app's event bus, and a fake in the
  harness that records commands. Step 36 builds on it.
- **Recorded** when a valid, non-empty filter is left (`⏎`, `Tab`) and it isn't in the history
  yet (one from the history keeps its place): `Intent::RememberFilter` → `LibraryCommand::RememberFilter`, which writes
  `filter_history` (a query used again moves to the front; the newest 100 are kept). It isn't a
  library change, so no `Changed` event.
- **Read** through `LibraryRead::filter_history()`, newest first, once; the view keeps its own
  copy up to date as it remembers filters, so recall never waits on the service.
- **`↑` / `↓`** in the bar step through it, applying each at once. The place in the history is the
  bar's text. From text not in the history, `↓` does nothing and `↑` goes to the newest, keeping
  the text aside; `↓` from the newest brings it back, or with none kept clears the filter.
- **Tests:** the writer (order, re-use, the limit) and the reader; the service writing without a
  `Changed`; recall order and the typed text coming back; the intent through the app to the
  library control.
- **As built:** the view reads the history once and keeps its own copy; `Intent::RememberFilter`
  only saves it. After review, the place in the history comes from the bar's text rather than
  a recall state, so a new filter (now the newest), or a recalled one left and come back to,
  continues from where it is; text being typed is kept aside by `↑` and brought back by `↓`,
  so a stray arrow loses nothing. The text is remembered trimmed. `run_tui` now starts the library service, and
  stops it after the terminal is put back.
- **Commit:** `Remember library filters`

#### Step 34c — Quick-find in the Library (`sap-ui`)

- **Quick-find** (`/`) wired into each pane, as in the Queue (step 32c): the focused pane only,
  the query in its border, `⏎` keeps, `Esc` clears with the cursor left on its entry. The panes
  to the right follow the narrowed cursor.
- **Tests:**
  - Each pane, including the *All* entries (never matched, and kept out of the narrowed
    list).
  - Quick-find over *All albums*: tracks match by title.
  - Narrowing then playing what's highlighted.
- **As built:** each pane keeps its own `QuickFind` over its entries (the *All* one with no
  text, so it never matches); the count (`6 of 15`) leaves the *All* entry out. A pane whose
  entries are replaced by a move to its left drops its quick-find; a pane read again (filter,
  library change, `t`) matches its new rows keeping its query. Revealing closes every pane's
  quick-find. Library rows draw the matched graphemes of their name or title. After review,
  the pane keys (`←` `→`, as bound to `focus_left`/`focus_right` in the Library) keep the
  narrowing and change pane while typing the query, instead of moving its text cursor.
- **Commit:** `Add quick-find to the library`

#### Step 35a — File picker (`sap-ui`, `sap`)

- **`FilePickerView`** (§3.11) for a `PickerRequest { purpose, start }`: *add source*
  (directories only, `./` to pick the current one, starting in the music folder or `$HOME`) or
  *open playlist* (directories and `*.m3u`/`*.m3u8`). Entries are sorted naturally, directories
  first; hidden ones only after `H`. An unreadable directory says so, keeping `../`.
- **Keys:** `↑` `↓` (wrap), `→` into a directory, `←` / `Backspace` up (the cursor lands on the
  directory left), `⏎` selects (a directory enters it when opening a playlist), `~` home, `H`
  hidden files, `Esc` cancels.
- **The screen** keeps the open picker over the mode that opened it (`Intent::OpenPicker` from a
  view), shows a breadcrumb in the tab bar (`4 Sources › Add source`), and gives back
  `Intent::Picked { purpose, path }`; cancelling just closes it. The executor adds the folder as a
  source (`LibraryCommand::AddSource`); opening a playlist arrives with step 37.
- **`Places`** (home and music folder) from the bootstrap paths.
- **Tests:**
  - Scenarios with temporary directories: listing per purpose, hidden files, entering and
    leaving, the cursor after `←`, an unreadable directory, selecting and cancelling.
  - Returning to the calling mode, the breadcrumb; the executor's `AddSource`.
  - Snapshots of both §3.11 mockups.
- **As built:** the screen reads the picker's `PickerOutcome` after each key instead of a
  `PickerDone` intent, so cancelling needs no intent and picking carries its purpose. The picker
  lists with `std::fs` directly. Nothing opens it yet: Sources (step 36) and Playlists (step 37)
  will, through `Intent::OpenPicker`; the tests open it through the screen.
- **Commit:** `Add file picker`

#### Step 35b — Picker paths and quick-find (`sap-ui`, `sap`)

- **`g`:** type a path (`~` expands), with `Tab` completing the directory names under it;
  `⏎` goes there (a file's directory, with the cursor on it), `Esc` cancels. A path that doesn't
  exist says so in the prompt.
- **Quick-find** (`/`) over the entries, `../` and `./` never matching.
- **The last-used directory** for *open playlist*, kept for the session (saved with step 40).
- **Tests:** completion (none, one, several: the common prefix), going to a path and to a file,
  a bad path; quick-find; the last-used directory.
- **As built:** `Tab` is a new `complete` action in a new `path_prompt` context (under `prompt`,
  so a rename prompt doesn't show it). The prompt is a row at the top of the pane with the
  terminal cursor. The directory *open playlist* was left in (picked or cancelled) is the
  screen's, ready for step 40 to save. `/ find` joined the picker's help bar, as in the mockup.
- **Commit:** `Add picker paths and quick-find`

#### Step 36a — Sources view (`sap-ui`, `sap`)

- **Rows** (§3.9): two-line entries in priority order: the name (the location dimmed after a
  custom name), then the kind and counts, *scanned 2 days ago*, or the live state: a progress bar
  while scanning, *not found* for a missing source, the error for a failed scan. `+ Add source…`
  ends the list; on first run it says what to do, with `+ Add ~/Music` when there's a music
  folder and it isn't a source.
- **Scans in the app:** `AppState` follows `ScanStarted` / `ScanProgress` / `ScanFinished` into
  `ViewCtx::scans` (source, name, files read of how many), which the rows and the tab bar's status
  show (`⟳ ~/Music ━━━━━━······ 42%`). With no scan, Sources puts its totals there (`6,787 tracks
  from 4 sources`).
- **Keys:** `a` and `⏎` on `+ Add source…` open the picker (directories only); `⏎` on
  `+ Add ~/Music` adds it at once; `⏎` on a source opens the Library filtered to it
  (`source="…"`), through a new `Component::command`; `r` / `F` rescan (incremental / full),
  `R` all, `x` cancels.
- **`ViewCtx::wall`** for *scanned 2 days ago*.
- **Tests:** snapshots of both §3.9 mockups (a scan in progress, a missing source, hidden copies,
  first run); the scan state following events; each key's intent and the executor's commands
  against the fake service; `⏎` filtering the Library.
- **As built:**
  - `Intent::Browse(filter)` is taken by the screen like `OpenPicker`: it gives the Library view
    the filter (`Component::command`) and returns `Show(Library)`.
  - A source's details drop the artist and album counts, then the size, to fit (as the mockup's
    *Phone copies* does). A source marked scanning with no scan under way says it's waiting.
  - `TabStatus::Text` for the view's status; `tilde` is shared by the picker and Sources.
  - Scan failures and `Failed` events are logged until toasts (step 39).
  - From review, in the picker too: `←` `→` while typing a quick-find query keep the narrowing
    and go up or in, as in the Library (step 34c); `Backspace`, also bound to going up, still
    deletes in the query.
- **Commit:** `Add sources view`

#### Step 36b — Editing sources (`sap-ui`, `sap`)

- **Remove** (`d`): the §3.12 confirm dialog (a reusable `ConfirmDialog`), then
  `LibraryCommand::RemoveSource`.
- **Rename** (`n`): a prompt dialog (a reusable `PromptDialog`) holding the name; an empty name
  goes back to the location.
- **Priority** (`Alt-↑` `Alt-↓`, `K` `J`): `ReorderSources`, the cursor following the source.
- **Adding a folder that holds sources** (`AddRefused::WouldMerge`) asks whether to merge them
  into it; the other refusals (already added, inside a source, not a folder) show in the Sources
  pane until the next key.
- **Tests:** each dialog's snapshot and keys; the commands sent; the merge question; refusals.
- **As built:** the dialogs are `widgets::ConfirmDialog` and `PromptDialog`, kept by the view that
  opens them (as the Queue's sort menu is) until the overlay stack of step 39. The app passes a
  refusal to the Sources view as `ViewCommand::AddRefused { path, reason, merge }` through
  `Screen::command`. A priority move reorders the list at once and sends `ReorderSources`; the
  read after `Changed` keeps the cursor on the source.
- **Commit:** `Edit sources`
- **Follow-up fix:** the artwork cache remembered albums and artists by id for the whole session,
  so an album given a removed source's id showed that album's art (found re-adding a source).
  `ArtworkCache::refresh_library` (the app's `Effect::RefreshArt`, after a scan and a source's
  removal or merge) has them loaded again as drawn, keeping the old art until the new is ready.
  The Sources cursor now goes to a source just added (`ViewCommand::SourceAdded`).
  **Commit:** `Refresh artwork after library changes`
- **Follow-up fix:** paging a list flashed a `░` placeholder in each artwork slot before its
  image, even the built-in one. Every slot now keeps what it showed in the last frame (by
  position, replacing `draw_holding`), a new slot stays blank, and artwork known to be the
  built-in image draws at once from one shared encoding. **Commit:** `Keep artwork while the next loads`
- **Follow-up fix:** the cache counted requests, not pictures, so covers shared by many albums
  took a place each, and a picture the worker encoded again (its 16 were full) came back as a new
  encoding that kitty was sent again. It now maps requests to what they show and keeps one
  encoding per picture and size, keeping the one it has; the built-in image's special case is
  gone. **Commit:** `Count cached artwork by picture`

#### Step 37a — Playlist store (`sap-core`, `sap-library`)

- **Port:** `PlaylistRead` in `sap-core::ports` (`list()` → `PlaylistInfo`s; `entries(path)` →
  `PlaylistEntry`s for the preview; `tracks(path)` → the `Track`s to queue), so views read
  playlists the way they read the library. Implemented by `sap-library::playlists::PlaylistStore`,
  faked in `sap-ui`'s tests.
- **Listing:** the playlist directory's `.m3u` / `.m3u8` files in natural order by name, then the
  external playlists (`external_playlists`), each with its track count, how many are missing, the
  total length of the known ones and the file's modified time. A playlist is read again only when
  its file's size or modified time changed.
- **Resolving entries** (§3.10): an entry in the library is its track; with `playlists.upgrade`,
  an alternate, or a missing file the library knows, becomes the preferred copy. Anything else is
  read with `TagReader` when loading (the preview uses the `#EXTINF` title), and a file that's
  gone stays in, marked missing when it's played (A19).
- **Writing:** save the queue's tracks as a new playlist (refusing a name that exists), replace
  or append to one, rename (within its directory, refusing a name that exists) and delete. Files
  are written as UTF-8 extended M3U through a temporary file and a rename, with paths relative
  or absolute (`playlists.paths`). The directory is created on the first save.
- **External playlists:** `LibraryCommand::RegisterPlaylist(path)` / `ForgetPlaylist(path)`
  through the library service, read back by the store.
- **Tests:** integration tests against a temporary playlist directory and a fixture library:
  listing and its counts, upgrading alternates (and not, with `upgrade = false`), files outside
  the library, missing files, `#EXTINF` titles, save / replace / append / rename / delete and
  their refusals, relative and absolute paths, registering and forgetting external playlists.
- **As built:** the store keeps its own `ReadConn` (`track_at(locator)` gives the track and the
  one to play, `external_playlists()`), and fetches the tracks it plays with `TrackSet::Tracks`.
  Appending to a legacy `.m3u` keeps its name but writes it as UTF-8. The `PlaylistRead` fake for
  `sap-ui` arrives with the view (37b). `delete` is removed again in 37c.
- **Commit:** `Add playlist store`

#### Step 37b — Playlists view (`sap-ui`, `sap`)

- **List** (§3.8): two-line rows (name; tracks, length, *modified 3 days ago*, and for an
  external playlist `↗`, its folder and *(2 missing)*), with the read-only preview pane of the
  highlighted playlist (`… 30 more` when it doesn't fit), `v` to hide it, `→` / `←` to focus it
  and back, quick-find in both.
- **Loading:** `⏎` replaces the queue and plays (undoable), `a` / `A` / `i` add to the end /
  start / after the current track; `⏎` in the preview plays from that track.
- **Tests:** snapshots of the §3.8 mockup (narrow, without the preview); each key's intent and
  what the executor queues, against the fake store; a scenario from the list to playing.
- **As built:**
  - `ViewCtx::playlists` (`&dyn PlaylistRead`; `Services::playlists` in the app, a
    `PlaylistStore` on its own `ReadConn` from `run_tui`, a real store over a temporary
    directory in the harness) is read again when `library_version` changes.
  - `PlaylistRead::tracks` now gives one slot per entry (`None` for a stream), so the preview's
    `⏎` names an entry index: `Intent::PlayPlaylist { path, at, from }` plays from that entry,
    or the next one queued. `Intent::EnqueuePlaylist { path, at }` for `a` `A` `i`.
  - The preview is read only when it's drawn or focused, so moving with it hidden reads
    nothing. Leaving it (`←`) ends its quick-find and puts its cursor back at the top, where the
    unfocused preview shows the playlist from. `→` shows a hidden preview again.
  - An external playlist's second line starts with its folder (cut to fit), then the counts;
    the mockup's trailing *extern…* isn't there, since `↗` already says it. `Icons::external`
    (`↗`, ASCII `^`).
  - A playlist changed on disk by another program shows when the library next changes (37e's
    and 37f's writes will read it again too).
  - The empty list's message names `w` (Queue) and `o`, which arrive with 37f and 37e.
  - `put_found` (drawing a row's text with quick-find's matches) moved from the Library's rows
    to `widgets::quick_find` for both views.
- **Commit:** `Add playlists view`

#### Step 37c — Dropping file deletion (`sap-core`, `sap-library`, `sap-ui`, `sap`)

sap deletes no files (REQUIREMENTS.md C2, decided after 37b): not audio files, not playlists. What was
built or bound for deleting goes.

- **Library:** `d` / `Del` unbound, and its help item gone.
- **Playlists:** `PlaylistStore::delete` removed, with its test; the help bar's `d` says *remove*
  (37e: a playlist leaves the list).
- **Config:** `library.delete` removed from `Config` and the commented template. An old config
  that sets it gets the usual unknown-key warning.
- **Sources:** `Capabilities::can_delete` removed.
- **Tests:** the keymap and config tests follow; `d` in the Library does nothing.
- **As built:** the Library's help bar loses `d delete`; the Playlists bar says `d remove`. The
  store's rename test keeps its rename half. A keymap test checks that `d` and `Del` are unbound
  in all three Library panes.
- **Commit:** `Drop file deletion`

#### Step 37d — Playlist database (`sap-core`, `sap-library`, `sap-ui`, `sap`)

Decided after 37c: every playlist is a row in the library, pointing at its file wherever it is,
instead of the playlist directory being read from disk (DESIGN.md §3.8). Removing one from the
list never touches a file, and the table leaves room for v2's filter playlists.

- **Schema:** migration 2 adds `playlists (id, kind, path UNIQUE, name, added_at)` and moves the
  rows of `external_playlists` into it as `file` playlists, then drops it.
- **Model and port:** `PlaylistId`; `PlaylistInfo` gets `id`, `file` and `elsewhere` (outside the
  playlist directory, `↗`) for `path` and `external`; `PlaylistRead::entries` and `tracks` take
  the id.
- **Store:** lists the rows in natural order by name (a kind it doesn't know is listed with why);
  the directory isn't read. Saving doesn't list a playlist: that's `AddPlaylist`.
- **Service:** `LibraryCommand::AddPlaylist(path)` (once per file) and `RemovePlaylist(id)`
  replace `RegisterPlaylist` and `ForgetPlaylist`.
- **View and intents:** keyed by `PlaylistId`.
- **Tests:** the migration with an old row; listing (a file in the directory that isn't listed
  isn't shown, one outside is marked, a gone one says so, adding twice lists once, removing
  keeps the file); an unknown kind; the service's commands; the view's tests by id.
- **As built:** files already in the playlist directory aren't added: nothing has been released,
  so the folder is read only through `o` (37e). The mockup's opened playlist is now
  *summer-mix*, so natural order keeps it last.
- **Commit:** `Keep playlists in the library`

#### Step 37e — Opening, renaming and removing playlists (`sap-library`, `sap-ui`, `sap`)

- **Open** (`o`): the picker's *open playlist* mode lists the file (`AddPlaylists`), wherever it
  is, and the cursor goes to it. Its `./` (*add every playlist in it*) picks the folder shown
  instead: every playlist file in it and its subfolders is added, skipping those already listed,
  and the foot of the list says how many.
- **Rename** (`n`): a prompt dialog holding the name; the file is renamed in its folder, and its
  row follows it.
- **Remove** (`d` / `Del`): asks, then takes the playlist off the list (`RemovePlaylist`); its
  file is never touched.
- **Tests:** each dialog's keys and snapshots; the files and rows after each action, and that
  removing leaves the file; a folder's playlists found and the listed ones skipped.
- **As built:**
  - `LibraryCommand::AddPlaylists(path)` takes a file or a folder; the service walks a folder
    (`playlists::playlist_files`: `.m3u`/`.m3u8` in any case, hidden entries skipped, links to
    folders not followed, natural order by path) on its own thread, adds the files in one
    transaction (`add_playlist_file` now says whether a row is new), sends `Changed` if any
    were new, then `PlaylistsAdded { from, playlists, new }`. The app gives that to the view
    (`ViewCommand::PlaylistsAdded`): the cursor goes to the first, and the foot of the list says
    *Added 2 playlists from ~/Music (1 already listed)*, *~/x.m3u is already listed* or *No
    playlists in ~/Music*; one new playlist needs no notice.
  - The picker's `./` is now in both modes, with a hint for each. Opening playlists, the cursor
    starts past it, so a reflexive `⏎` doesn't add a whole folder.
  - Rename: `sap::app::Playlists::rename(id, name)` (the store's file lookup, then its rename),
    then `LibraryCommand::MovePlaylist { playlist, path }` (`move_playlist_file`). The row keeps
    its id, so the cursor stays on it. `ViewCtx::playlists_version` goes up after a rename, for
    writes to come (37f) that don't change the library.
  - The view checks a new name first (`sap_core::playlist::valid_name`, moved from the store,
    and the names listed from the same folder, a case-only change allowed); the store checks
    again, and what it refuses is logged until toasts (step 39). A not-found playlist can't be
    renamed.
  - The screen now draws the view before the tab bar, so the tab bar's count (*3 playlists*)
    is of what the view just read.
- **Commit:** `Open, rename and remove playlists`

#### Step 37f — Save dialog (`sap-ui`, `sap`)

- **Save** (`w` in the Queue, §3.7): the *Save queue as playlist* dialog, a name field over
  `+ New playlist "…"` and the existing playlists; picking one asks *replace* or *append*, with
  the counts, so a playlist is never overwritten without asking. Saving writes the files actually queued.
- **Tests:** snapshots of both §3.7 dialogs; new, replace, append and an existing name; the file
  written.
- **As built:**
  - `views::queue::SaveDialog`, kept by the Queue view like the sort menu (`save_dialog()` for
    its title). The playlists are read once when it opens, those with a file that could be read.
    Typing narrows them (folded, *holds the text*); the cursor starts on `+ New playlist`.
  - A new name that can't be a file name, or none, keeps the dialog open saying why. A name
    already in the playlist directory asks *replace* or *append* instead of saving over it: a
    listed playlist's, with its counts, or a file that isn't listed
    (`PlaylistRead::file_named`, the store's `<name>.m3u8` or `<name>.m3u`), which is listed once
    it's saved. A playlist elsewhere may share the name.
  - `Intent::SaveQueue(SaveTo::New(name) | SaveTo::Update { into: SaveInto::Playlist(id) |
    SaveInto::File(path), append })`. The executor writes the queued entries' tracks through
    `Playlists` (`save_new`, `update(id, …)`, `update_file(path, …)`); a new playlist or an
    unlisted file is then listed with `AddPlaylists`, and the Playlists view's cursor goes to it
    from the event. Replacing or appending bumps `playlists_version`, so the counts are read
    again. The store still refuses to save a new playlist over a file that appeared since; that
    is logged until toasts (step 39).
  - `w` on an empty queue does nothing.
- **Commit:** `Add save dialog`

#### Step 38 — Deleting files (dropped)

Dropped on 2026-11-11: sap deletes no files (REQUIREMENTS.md C2). Step 37c removed what had been built
toward it. The numbers after it are kept, since the code refers to them (*toasts arrive with
step 39*).

#### Step 39 — Help overlay, command palette and toasts

Split into three steps: toasts, the error detail view, and the help overlay.

| Step | What it adds |
|---|---|
| 39a | Toasts in the tab bar status, and every *logged until toasts* site reporting through them |
| 39b | The error detail view: the session's errors in full |
| 39c | The help overlay: searchable, built from the keymap, and runs the highlighted command |

#### Step 39a — Toasts

- **`sap_ui::toast`:** `Toasts` holds the toast showing, info or error. A new one replaces it.
  Its four seconds (`TOAST_FOR`) start when the app first stamps it after the update that made
  it, so a slow update doesn't eat them.
- **App:** `AppState::toasts`; `ViewCtx::toast` is the one showing now; `App::wake_in` includes
  its expiry, so the run loop redraws when it goes.
- **Screen:** the tab bar shows a toast over a scan and the view's status. Without the tab bar
  (inline, or too short for the manager), the toast takes the help bar's row.
- **Reported through toasts** (errors are logged as well):
  - A track that couldn't be played.
  - A scan that stopped, and the library service's `Failed`.
  - Tracks or a playlist that couldn't be read, and a queue that couldn't be saved.
  - A playlist that couldn't be renamed.
  - Config and theme warnings at startup: the first one, and how many more are in the log.
- **Info toasts:**
  - Adding to the queue: *Added 12 tracks to the queue*.
  - Saving it: *Saved Running*.
- **Tests:**
  - Expiry with the manual clock, and the stamp.
  - A toast over the scan, and in the help row inline (snapshots).
  - App scenarios for an info toast and an error toast.
- **As built:**
  - `Toasts::tick` runs at the end of every `App::update`. It starts a new toast's time and drops
    an expired one, so `wake_in` doesn't stay at zero.
  - A cancelled scan is an info toast (*Stopped scanning Music*); any other stopped scan is an
    error toast that names the source.
  - Info toasts for adding to the queue say where (*to play next*, *to the start of the queue*).
    Saving says the playlist: *Saved 3 tracks as Summer*, *Saved 1 track to Road Trip*, or
    *Added 1 track to Road Trip* when appending.
  - At 80 columns a long toast drops the tab names, as the tab bar's existing rule for a tight
    status area says.
- **Commit:** `Add toasts`

#### Step 39b — Error detail view

- **What it shows:** the session's error toasts in full, newest first, in an overlay.
- **Opening it:** a global `!` (`show_errors`), decided on 2026-11-11 instead of `⏎` on an error
  toast, since `⏎` belongs to the focused view. From inline it switches to full screen.
- **Tests:** snapshots; opening and closing; long messages wrap.
- **As built:**
  - `Toasts` keeps the newest 100 errors (`ERRORS_KEPT`), each dated by `tick` at the end of its
    update. `ViewCtx::toasts` replaces `ViewCtx::toast`, so the view can read them.
  - `views::ErrorsView` is the screen's own overlay, over whatever mode is shown. Its context,
    `errors`, has `list` as its parent: it scrolls by lines with the list keys (vim's `j`/`k`
    too) and `Esc` closes it. Keys it doesn't use fall through to the global ones.
  - `sap_core::text::wrap` wraps by display width, breaking at spaces, or inside a word wider than
    a line.
  - Each error shows *5 minutes ago* (`fmt_relative_time`) rather than a clock time: sap has no
    local-time dependency.
- **Commit:** `Add the error detail view`

#### Step 39c — Help overlay

- **The overlay:** `?` opens it over the screen. It lists every binding for the current context,
  then the global ones. Typing filters them, and `⏎` runs the highlighted command, so it doubles
  as a command palette.
- **Running a command:** the screen closes the overlay and handles the action as if its key were
  pressed.
- **Tests:**
  - Search filtering.
  - Running a command from the overlay.
  - Snapshots.
- **As built:**
  - `views::HelpOverlay` lists `Keymap::help_overlay` for the context under it (the error view,
    the picker or the mode's view), with keys in the long style (`Ctrl-A`).
  - The screen keeps it on top of everything. `Screen::key` was split so a key and a command run
    from the overlay take the same path: `act` offers the action to what has focus, then to the
    global keys, and `finish` closes what closed and passes on the intent.
  - The search matches each word, case- and accent-folded, against a row's keys and what it
    does.
  - The list scrolls to keep the cursor's row in view, with its group's title when it's the
    first row; `↓ more` shows when there's more below.
- **Commit:** `Add help overlay`
- **Follow-up:** the modes' help bars were re-ranked. They leave out `↑↓ move` and `←→ pane`,
  and gain what was missing: `C clear` in the Queue, `Tab filter` and `t artists` in the Library,
  `R rescan all` and `F full rescan` in Sources, `A prepend` and `i play next` in Playlists.
  Commit: `Re-rank the help bars`.

#### Step 40 — Session and preferences persistence

- **C6 split:** preferences are always saved. The session (queue, position, mode, filter,
  selections) is saved only for launches without paths.
- **Saving:** atomic writes. **Restoring:** `playback.resume`.

Split into three steps:

| Step | What it adds |
|---|---|
| 40a | The store: the files, their formats, loading with fallbacks, atomic saving |
| 40b | The app's own state saved and restored: volume, repeat, layout, display and manager mode, the queue and the position (`playback.resume`), the picker's playlist folder. Saved on quit and on `SIGTERM`/`SIGHUP` |
| 40c | The views' state: pane styles, the Artists pane's album/track artists, the filter, and each pane's selection |

#### Step 40a — Session store

- **`sap::session`:** `SessionStore` over the state directory, with three files:
  - `preferences.toml`: always saved.
  - `session.toml`: saved only for launches without paths.
  - `queue.m3u8`: the session's queue.
- **Loading:** a missing file gives the defaults quietly. One that can't be read or parsed gives
  the defaults and a warning, for a toast. Unknown keys are ignored, so older and newer files load.
- **Saving:** atomic, through a temporary file renamed over the old one; the directory is created
  if need be. The files start with a comment saying sap writes them.
- **Config overlap:** a preference that's also a config key (`player.layout` now,
  `library.artists` in 40c) is saved with the config's value at the time. At startup the saved
  value wins, unless the config's has changed since: then the config's edit wins.
- **Tests:** round-trips; missing, corrupt and partial files; the config overlap rule; atomic
  writes leave no temporary file.
- **Commit:** `Add the session store`

#### Step 40b — Saving and restoring the app's state

- **Startup:** preferences always; the session and its queue only without paths. `ui.start =
  "last"` takes the saved display mode. The queue is read like a playlist (library tracks, else
  tags, missing files kept). `playback.resume` loads the current entry at the position paused,
  playing, or not at all.
- **Saving:** on quit and on `SIGTERM`/`SIGHUP` (`signal-hook`). Nothing is written while sap
  runs (decided 2026-11-11, dropping DESIGN.md's save every 30 s): a crash goes back to the last
  exit.
- **Tests:** harness round-trips; a path launch leaves the session alone; a corrupt file is a
  toast.
- **As built:**
  - `App::preferences`, `App::session` and `App::restore` (in `app/remember.rs`) turn the
    app's state into the files' and back. `App::save` writes them, logging what fails.
  - The queue goes through `PlaylistStore::write_tracks` (absolute paths) and `read_tracks`, which
    reads any M3U the way a listed playlist is read. An entry that can't be played (a stream) is
    left out, and the current entry is found among those left.
  - `PlaybackController::play_at` loads at the saved position. The volume goes back with
    `SetVolume`.
  - `run.rs` loads before the app is made, for `ui.start = "last"`, and saves on quit, before
    the terminal is put back (after `SIGHUP` it may be gone). A `signals` thread sends
    `AppEvent::Terminate` on `SIGTERM`/`SIGHUP`.
  - The position is saved to the millisecond.
- **Commit:** `Save and restore the session`

#### Step 40c — The views' state

- **Preferences:** each pane's style (`v`), the Artists pane's album or track artists (`t`), and
  whether the Playlists preview is shown.
- **Session:** the filter, and each pane's selection, found again by key.
- **Components:** `remember` and `recall`, so the screen can collect and hand back each view's
  state without knowing it.
- **Tests:** each view's round-trip; a selection that's gone falls back to the first row.
- **As built:**
  - `sap_ui::memory::ViewMemory` holds each view's part. `Screen::remember` and
    `Screen::recall` go through every view.
  - The Library seeds each pane's first read with `Reload::Keep(id)`, which already falls back
    to the first row. A pane not read since it was recalled remembers what it was recalled to.
    The *All* entries are `Pick::All`, saved as `"all"`.
  - Playlists and Sources use a `recalled` id for their first read only, found or not, so an id
    reused by a new row later doesn't pull the cursor.
  - The Queue's cursor is the queue's own (`queue_cursor`, found among the entries read, like
    the current one). Its row style is a preference.
  - `library.artists` follows the same config rule as `player.layout`.
  - The files' formats live in `sap::session`. `app/remember/views.rs` maps them to and from
    `ViewMemory`.
- **Commit:** `Remember the views' state`

#### Step 41 — Mouse support

- **Interactions:** click to focus or select, wheel scrolling, and click or drag on the progress
  bar to seek.
- **Mode:** off in inline mode.
- **Tests:** scenarios with synthetic mouse events, including the seek-position math.

Split in two:

| Step | What it adds |
|---|---|
| 41a | The mouse reaching the screen (`ui.mouse`, full screen only), the position bar and the tabs |
| 41b | The lists: a click focuses a pane and selects a row, a double click is `⏎`, the wheel moves the cursor |

#### Step 41a — The mouse, the position bar and the tabs

- **`sap_ui::mouse`:** `Mouse { kind, at }`, from crossterm's events: the left button's press,
  drag and release, and the wheel. Other buttons, bare moves and the sideways wheel are dropped.
- **Input:** the reader sends `AppEvent::Mouse`. `ui.mouse` turns capture on; the terminal
  session already keeps it to full screen.
- **`Screen::mouse`:** the screen keeps where the last frame drew the tabs (`TabBar::tab_areas`,
  sharing the layout it draws with) and the position bar (`PlayerPanel::bar_area`, likewise).
  - A press on a tab shows its mode, except under the help overlay, which lists the keys of
    what's under it.
  - A press on the bar seeks there, and a drag that started on it keeps seeking, once a cell,
    held to the bar's ends when the pointer leaves it.
  - **Seek math:** a cell is the stretch of the track that puts the knob on it, and a click
    seeks to its middle, so the knob lands on the cell clicked even when the engine lands a
    little short. The first cell is the start. Seeking to a cell's start put the knob a cell
    early (a truncated `Duration`).
- **`Transport::SeekTo(Duration)`:** kept inside the track; nothing when nothing is loaded.
- **Tests:** the event mapping, the reader, the tab areas (full, keys only, cut off, the
  breadcrumb), the seek math in both layouts (the knob lands on the cell clicked), drags, the
  help overlay, no bar or no manager, inline; an app scenario.
- **Commit:** `Seek and switch tabs with the mouse`

#### Step 41b — The mouse in the lists

- **`ListState`** keeps where its last draw put the list and its rows (`contains`, `row_at`,
  the gutter included); a view hides the lists it doesn't draw, so stale places can't be
  clicked. `wheel` moves the cursor a row, stopping at the ends rather than wrapping.
  `ListState::mouse` does all of it for a plain list (Sources, the picker), answering
  `ListClick::{Missed, Taken, Activate}`.
- **`Component::mouse`** (ignored by default). The screen passes presses and the wheel over the
  manager area to what has focus there: the error view (the wheel scrolls it), the picker, or
  the mode's view. The help overlay only scrolls with the wheel. Drags and releases stay the
  position bar's.
- **Double click:** a second press on the same cell within 400 ms comes as
  `MouseKind::DoubleClick` instead of a press; views treat it as a click and then `⏎`.
- **Views:**
  - **Library:** the pane under the pointer takes focus. A click selects the row and the panes
    to its right follow, as for a key. A click on the filter bar focuses it, and one on a pane
    leaves it as `Tab` does. A quick-find query being typed is kept, as the pane keys keep it.
  - **Queue:** a click is `QueueSelect::To` the entry (narrowed, the match), a double click
    `PlayEntry`; the wheel moves the cursor.
  - **Playlists:** the list or the preview under the pointer takes focus. The unfocused preview
    lists its entries a line each from the top, so a click there focuses it on that entry.
  - **Sources, the picker:** `ListState::mouse`.
  - A dialog, the sort menu or the path prompt takes no clicks.
- **The player:** a click anywhere on it but the position bar is `Space`, playing or pausing.
  A double click's second press is let go, so it toggles once.
- **Tests:** the player's click in both layouts and without the manager; `ListState`'s hits, the wheel and `mouse`; each view (click, double click,
  wheel at the ends, dialogs, what isn't drawn); the screen's double click timing and routing;
  an app scenario in the Queue.
- **Commit:** `Use the mouse in the lists`

#### Step 42 — MPRIS and media keys

- **Tests:**
  - Unit tests for the metadata mapping.
  - A nightly-style integration test under `dbus-run-session` (ignored by default).
- **Manual:** `playerctl` and the desktop media keys.
- **Changed:** the adapter is `mpris-server`, not `souvlaki` (DESIGN.md §6, *System
  integration*): souvlaki's zbus backend panics its thread without a session bus, polls every
  10 ms, and leaves out album artist, track number and `Seeked`. Linux only for now.

Split in two:

| Step | What it adds |
|---|---|
| 42a | The port: `MediaEvent` to intents, `MediaState` published when it changes, the position, and `Seeked` |
| 42b | `MprisControls` on mpris-server: the D-Bus service on its own thread and the bus name |
| 42c | `artUrl`: the cover as a file for controllers to show |

#### Step 42a — The media controls port

- **`sap::media`:**
  - `MediaEvent` (Play, Pause, PlayPause, Stop, Next, Previous, SeekBy, SetPosition, SetVolume,
    SetRepeat, Raise, Quit) and `MediaEvent::intent`: each is the intent its key would be. Play
    while playing and Pause unless playing do nothing; a seek past the end is Next; SetPosition
    is only for the entry still playing, inside it; Raise is full screen, from inline.
  - `MediaState`: the status, the track (`MediaTrack`: entry, title, artists, album, album
    artist, track and disc number, genre, length, file), the volume (0 muted), the repeat mode,
    `can_play` and `can_seek`. Stopped, the queue's current entry is shown.
  - `MediaControls` (`publish`, `position`, `seeked`) and `NoopControls`.
  - `SeekWatch`: a position more than 1 s from where playing on would have put it is a seek, so
    seeks from keys, the mouse and controllers are all `Seeked`. A new entry isn't.
- **New transports:** `SetVolume(u8)` and `SetRepeat(RepeatMode)`. `EntryId::get` names entries.
- **The app:** `AppEvent::Media`; `set_media_controls` (`NoopControls` by default). After every
  update it publishes the state if it changed, then the position, then `seeked` on a jump.
- **Tests:** the event mapping (including the seek limits and Raise), the state (muted, stopped,
  an empty queue, an untagged file), the seek watch, and app scenarios with a recording fake.
- **Commit:** `Add the media controls port`

#### Step 42b — MPRIS over D-Bus

- **`media::mpris::MprisControls`** (Linux, the `mpris` feature, on by default):
  - The `sap-mpris` thread connects, then waits on a channel for what to signal: the
    properties that changed since what it last showed (`PropertiesChanged`), and `Seeked`. It
    never polls; zbus's runtime serves controllers' calls in between.
  - Properties are read from state shared with the UI thread: the last `MediaState` under a
    mutex, the position as an atomic (microseconds), stored after every update.
  - Each call becomes `AppEvent::Media`. `SetPosition` is matched against the track shown, by
    its id (`/org/sap/track/<entry>`). `OpenUri` answers *not supported*; rate and shuffle are
    fixed (1.0, off). The metadata has the track id, title, artists, album, album artist, track
    and disc number, genre, length and `xesam:url` (a percent-encoded `file://` URL).
  - **The bus name:** zbus asks for names allowing them to be taken over and taking them over,
    so a second sap would take the first one's. sap asks the bus whether
    `org.mpris.MediaPlayer2.sap` has an owner first, and uses `sap.instance<pid>` if it has.
  - No session bus: a warning in the log, and sap runs without media controls.
- **The engine** sends `PlayerEvent::VolumeChanged { volume, muted }` once its status has a new
  volume or mute. Without it, the app saw the change only at its next wake (up to a second): the
  volume shown lagged, in sap and in controllers.
- **Tests:** the property diff, the metadata, the file URL, the volume and loop status mappings;
  the engine's volume event; and a bus test (`cargo xtask test --bus`): the properties and
  metadata a controller reads, its calls and property sets as events, a published change, and a
  second sap's instance name.
- **Manual:** `playerctl` (status, metadata, play, pause, stop, position, `10-`, volume, loop);
  sap without a session bus.
- **Commit:** `Add MPRIS media controls`

#### Step 42c — Cover art for controllers

- **`ArtProvider::file`** (none by default): the artwork as an image file. `ArtResolver` gives
  the cached thumbnail (a JPEG of at most 640 px a side), found the way `load` finds it, so a
  cover file and embedded art are both a file, and nothing is extracted twice. None when there's
  no cover, or the cache keeps nothing.
- **MPRIS:** the `sap-mpris` thread looks the cover up when the track changes, off the UI thread,
  and publishes it as `mpris:artUrl`. It's kept with the entry it's for, so a controller reading
  the metadata before the next track's cover is found gets no cover rather than the last one.
  `run.rs` shares one resolver between the screen's artwork and MPRIS.
- **`ui.media_controls`** (default `true`), like `ui.mouse`: `false` doesn't start MPRIS, so sap
  stays off the session bus. The compile-time `mpris` feature still decides whether it's there at
  all.
- **Tests:** the setting's default and reading it; the resolver's file for embedded art, a cover
  file, a track's path, no cover and a cache that keeps nothing; the cover URL; a cover only with its track; the bus test reads
  `mpris:artUrl`.
- **Manual:** `playerctl metadata mpris:artUrl` names a JPEG in the cache.
- **Commit:** `Show the cover in media controls`

### Phase 6 — Optional features

#### Step 43 — ReplayGain

DESIGN.md §3.15 (*ReplayGain*), A13. The gains are already read from tags (Opus `R128_*_GAIN` as a
fallback) and stored, `playback.replaygain` is in the config, and the engine already multiplies
each track's samples by the `gain` in `PlayerCommand::Load` and `NextTrack`. What's missing: the
peaks, the app sending real gains (it sends `1.0` from load, the gapless next track and the
restore at startup), and changing the mode while playing.

| Step | What it adds |
|---|---|
| 43a | Peaks: read from tags and stored, existing libraries' tags read again |
| 43b | The gains applied: the math and the app sending them |
| 43c | Live changes, the Settings row, and the indicators |

#### Step 43a — ReplayGain peaks (`sap-core`, `sap-library`)

- **Model:** `ReplayGain` gains `track_peak` and `album_peak` (`Option<f32>`, linear, 1.0 full
  scale).
- **Tags:** `REPLAYGAIN_TRACK_PEAK` and `REPLAYGAIN_ALBUM_PEAK` (lofty's `ReplayGainTrackPeak`,
  `ReplayGainAlbumPeak`), parsed as plain numbers (`0.988525`, a stray unit or spaces allowed); a
  value that isn't a positive number is dropped. Opus's R128 tags have no peak.
- **Database:** migration 0004 adds `rg_track_peak` and `rg_album_peak` to `tracks`, and clears
  every track's change token, so the next scan reads every file's tags again once and existing
  libraries get their peaks (the mtime set to -1, a nanosecond before 1970, which no file has).
  Written and read with the gains.
- **Tests:** gains and peaks written into copies of fixtures in each tag format (ID3v2 `TXXX`
  in MP3, Vorbis comments in FLAC and Ogg, MP4 freeform atoms) and read back; an R128-tagged Opus
  file with gains and no peaks; bad values dropped; the database round trip; the migration
  (columns there, empty, and the stored mtime cleared, so no change token matches).
- **Commit:** `Read and store ReplayGain peaks`

#### Step 43b — The gains applied (`sap-core`, `sap`)

- **Math** (`sap_core::model`, pure; `ReplayGain` moves to its own module):
  `GainMode::{Off, Track, Album}`, `ReplayGain::applied(mode) -> Option<AppliedGain>` (the dB
  after the cap, the `GainSource` it came from, whether that was a fallback, whether it was
  capped: what 43c shows) and `ReplayGain::factor(mode) -> f32`. `track` takes the track's gain, else the album's; `album` the album's, else the
  track's; the peak used is the one that goes with the gain. dB to linear (`10^(dB/20)`), capped
  at `1 / peak`; with no peak, a boost is capped at 1.0 (a cut applies in full). Off, or no gain
  tags: 1.0.
- **The app:** `playback.replaygain` (the config's enum maps to `GainMode`, carried in
  `PlaybackOptions` to the `PlaybackController`) decides the gain sent with `Load` and
  `NextTrack`, from the queue entry's track: playing, the gapless next track, and the restore at
  startup (which loads through the same `play_at`).
- **Tests:** the math as a table (each mode, each fallback, peak caps, boosts without a peak, off,
  untagged); the app's commands carrying the gain in each mode, for a load, a gapless next and a
  restore.
- **Commit:** `Apply ReplayGain`

#### Step 43c — Changing ReplayGain while playing, and showing it (`sap-audio`, `sap-ui`, `sap`)

- **Engine:** `PlayerCommand::SetGain { entry, gain }`. The track being decoded, if it's `entry`,
  ramps to it over 20 ms (its gain is now a `dsp::Gain`, as the volume's is), heard within the
  ~0.2 s already decoded; the next track, if it's `entry`, takes it from its start (opening or
  open); the heard track, should it come back, keeps it. Any other entry: nothing.
- **The app:** a change of mode (`PlaybackController::set_gain_mode`, through the executor) sends
  `SetGain` for the current entry and for the gapless next one, so nothing is sent again.
- **Settings:** the *ReplayGain* row in Playback (`off`, `track`, `album`, applies now); its sample
  says what the playing track gets (`Live::playing`, its tags): *this track: −6.5 dB (album)*,
  *this track: −2.1 dB (track, no album gain)*, *… (album, held by its peak)*, *this track: no
  ReplayGain tags*, nothing when off or nothing's playing. The gain shown is after the cap.
- **Player:** `UiState::replay_gain` carries the mode; when the gain applied rounds to something
  other than 0.0 dB, the expanded layout's Format line ends with it (`· −6.5 dB`, one decimal, a
  real minus sign: `sap_core::text::fmt_gain`); the compact layout doesn't show it.
- **Tests:** `SetGain` through the engine (the samples decoded before keep their level, the last
  half second is at the new one, no jump; another entry's gain changes nothing; the next track's
  from its first sample); the app sending `SetGain` for the current and next entries as the mode
  steps through track, album and off, with the sample and the Format line on screen; the sample
  in each case; the Format line with and without a gain, off, at 0.0 dB, and compact; `fmt_gain`.
- **Commit:** `Change ReplayGain while playing, and show what it does`

#### Step 44 — CLI and inline extras

- `-` reads paths from stdin.
- The `vim` keymap preset (gg/G sequences): already there, from step 12's keymap
  (`Preset::Vim`, with its tests), and it covers the views added since (the Playlists preview's
  `h`, the picker's `h` `l` and `:`).
- **Tests:**
  - `assert_cmd` with stdin.

Built as 44a; 44b, inline history lines, was dropped.

#### Step 44a — Paths from stdin

- **`play_paths::with_stdin`:** each `-` is replaced, in place, by the paths on stdin, one a line
  (blank lines skipped, a CRLF's CR dropped, any bytes on Unix). A second `-` finds nothing left.
- **`run_tui`:** with `-`, the paths are read and their tags looked at first, so what's wrong with
  them is said whether there's a terminal or not; then stdout must be a terminal, and
  `/dev/tty` is put in stdin's place (`rustix::stdio::dup2_stdin`), so keys, the probe, raw mode
  and `Ctrl-Z` all work as before. `-` with stdin a terminal says nothing is piped in; nothing on
  stdin is *nothing to play*. A launch with `-` is a launch with paths: inline, and the session
  isn't saved.
- **Tests:** reading stdin's paths (in place, blank lines, CRLF, a second `-`, non-UTF-8 bytes);
  `sap -` end to end: a fixture piped in gets as far as the terminal, missing files are reported,
  and empty stdin.
- **Manual:** `find … | sap -` plays, takes keys, and quits.
- **Commit:** `Read paths from stdin`

#### Step 44b — Inline history lines (dropped)

Dropped on 2026-11-16 (REQUIREMENTS.md A15).

#### Step 45 — Source watching (dropped)

Dropped on 2026-11-16 (REQUIREMENTS.md A18): a rescan reads only what changed and takes moments, so
watching isn't worth it. Step 45a removes the settings and the `can_watch` capability that were
there for it.

#### Step 45a — Dropping inline history and source watching

- **Config:** `ui.inline_history` and `[sources]` (`watch`) leave `Config` and the template; a
  file that still has them gets the unknown-key warning.
- **`can_watch`** leaves `Capabilities`, with the folder source's `statfs` check.
- **Tests:** the config and folder source tests lose what checked them.
- **Commit:** `Drop the inline history and source watching settings`

#### Steps 45b–c — AAC encoder delay

Agreed in step 20 to defer. symphonia 0.6.1 parses the edit list but keeps it private and
doesn't apply it, so sap reads what an MP4 records itself and trims the decoder's output.

- **Who it helps:** files encoded by iTunes (`iTunSMPB`) and by ffmpeg from a source (an edit
  list from the delay, 1,024 frames for ffmpeg's encoder, 2,112 for Apple's). Not the files in
  `~/Music`: all 957 MP4s have an edit list starting at 0 and no `iTunSMPB` (remuxed, so their
  delay isn't recorded anywhere and every player plays it). The fixtures were made by ffmpeg's
  encoder, so they record it: `elst` media time 1,024, segment 44,100, sample table 45,124.
- **What's recorded, and which wins:**
  - The edit list (`moov/trak/edts/elst`) of the audio track symphonia plays (its `tkhd` id),
    when it holds one edit at the normal rate (after any empty edits, `-1`): its media time is
    the delay (in the `mdhd` timescale) and its segment duration the length (in the `mvhd`
    timescale; 0 is to the end). Other edit lists aren't a delay: trimming to their first edit
    would cut audio. Upstream's open PR (#574) takes the same line.
  - Else `iTunSMPB`, which symphonia reads into its metadata as a raw tag
    (`com.apple.iTunes:iTunSMPB`): ` 00000000 <delay> <padding> <frames> …` in hex.
  - A delay of 0 is nothing recorded: the file decodes as now.
  - The length is never more than the sample table's frames less the delay.
- **Not a fork:** symphonia's #574 applies the edit list in its reader, but it's unreviewed,
  changes MP4 seeking, and leaves out `iTunSMPB`; and symphonia 0.6.1's AAC decoder ignores
  packet trims, so sap would trim anyway. sap's own reader goes when a release applies edit
  lists.
Split in two:

| Step | What it adds |
|---|---|
| 45b | Reading the delay and length an MP4 records |
| 45c | Trimming them in `TrackDecoder` |

#### Step 45b — Reading the delay and length an MP4 records

- **`decode::mp4`** (public, so it's used before 45c without dead code):
  - `edits(stream) -> Vec<Edit>`: each track's one plain edit (`track_id`, media time and
    timescale, duration and movie timescale). A box walker over a 4 KiB buffered reader, which
    counts where it is: it reads only box headers on the way to `moov` and the few boxes it
    needs (`mvhd`, `tkhd`, `mdhd`, `elst`), skips the rest (`mdat`, `udta` with the cover art)
    with relative seeks, and stops after `moov`. 32- and 64-bit sizes and size 0 (to the end);
    version 0 and 1 boxes. Anything malformed or cut short in what it reads is no edits: the
    file still plays, untrimmed. A size that doesn't fit is caught by never moving back.
  - `Edit::recorded(sample_rate) -> Option<Recorded { delay, frames }>`, rounded to the
    nearest frame; `None` for a delay of 0.
  - `itunsmpb(value) -> Option<Recorded>` and the tag's name, `ITUNSMPB`.
- **`_typos.toml`:** `trak`.
- **Tests (synthetic boxes):** the edit list (v0, v1, after an empty edit); timescales other than
  the sample rate; an edit from 0; a length of 0 and no `mvhd`; edit lists that aren't one plain
  edit; several tracks, and the `mvhd` after them; `mdat` and cover art skipped, not read
  (counted); stopping at `moov`; 64-bit and size-0 boxes; files that aren't MP4; files cut short
  in what's read, and in what's skipped; malformed boxes beside a good track; the fixtures
  (AAC: 1,024 and 44,100; ALAC: nothing); `iTunSMPB` values.
- **Commit:** `Read the encoder delay MP4 files record`

#### Step 45c — Trimming AAC's encoder delay

- **`TrackDecoder`:**
  - Before probing, a seekable stream is read for its edits (`mp4::edits`, which gives up on
    anything that isn't MP4 after one buffer), then rewound.
  - After probing, an MP4's AAC track gets what's recorded: its edit's, or else the reader's
    `iTunSMPB` tag (symphonia keeps it as a raw tag). Only AAC: Opus's pre-skip is trimmed by
    the libopus adapter, and ALAC has no delay. Kept for `reopen` and chained-stream resets.
  - The delay is the timeline's skew, as Opus's pre-skip is; `first_trim` (the adapter's own
    trim) is Opus's alone. Frames from before 0 are dropped as they're decoded, and a packet
    that's all delay is skipped.
  - The length is the sample table's less the delay, and no more than what's recorded: where
    decoding stops and what `frames()` says.
  - `Timeline::timestamp(frame, before)`: a seek's preroll reaches back into the delay (not past
    the stream's start), so a seek to 0 starts the decoder on the first packet. Stopping at frame
    0 started a cold AAC decoder on the second, which was audibly off.
- **Tests:** the AAC fixtures decode to exactly their length (the `untrimmed` exception went);
  what's dropped is exactly the delay (against a copy whose edit list starts at 0, which decodes
  untrimmed); `iTunSMPB` added to that copy (trimmed, and stopped at a shorter recorded length);
  the edit list over `iTunSMPB`; the existing seek tests, now trimmed; prerolls into the
  pre-skip. The copies are patched in memory: `moov` is last in the fixture, so adding a tag
  only changes box sizes.
- **Docs:** DESIGN.md §8.1's AAC row and the `decode` row.
- **Commit:** `Trim AAC encoder delay from MP4 files`

#### Step 48 — Filter playlists

Added on 2026-11-12 (A24; DESIGN.md §3.8 *Filter playlists*): a `.flt` text file of Library
filters, one a line, listed like any playlist. Loading one queues what each line matches, in
turn, each track once; `w` in the Library saves the filter bar's filter to one. The number
follows the order it was planned in, not where it sits.

| Step | What it adds |
|---|---|
| 48a | The `.flt` file, the `filter` kind, and opening and listing filter playlists |
| 48b | Running a filter playlist's lines against the library |
| 48c | Filter playlists in the Playlists view: rows, preview, loading |
| 48d | Saving the Library's filter with `w` |
| 48e | Editing a filter playlist's line in the Library (`e`) |
| 48f | Deleting a playlist's lines from its preview (`d`), for both kinds, written once when you leave the playlist |
| 48g | Undoing line changes (`u`) |

#### Step 48a — Filter playlist files (`sap-core`, `sap-library`, `sap-ui`)

- **Codec** (`sap_core::playlist`): `read_filters` gives each filter line's text and line number,
  skipping blank lines and `#` comments, reading CRLF and dropping a BOM; `write_filters` writes
  a new file (the comment line, then the filters, LF line ends); appending keeps the file's text
  as it was and adds a line. Parsing a line stays with `sap_core::filter`.
- **Kind:** `PlaylistKind { M3u, Filter }` on `PlaylistInfo`. Migration 3 renames the `file`
  kind to `m3u`. `AddPlaylists` takes the kind from the extension (`.flt`, in any case, is
  `filter`); `playlist_files` finds `.flt` files too, and the picker's *open playlist* filter
  adds `*.flt`.
- **Store:** lists a filter playlist with its name, its number of filters and its modified time
  (the track counts arrive in 48b); a file that can't be read is listed with why, as an M3U is.
  Renaming keeps `.flt`, and a name is taken only by a playlist of the same kind. Tracks are
  never written to a `.flt` (`PlaylistError::NotM3u`), and the queue's save dialog stops
  offering filter playlists, so nothing between this step and 48d can write M3U into one.
- **Tests:** the codec (round trip, comments, blank lines, CRLF, a BOM, an append keeping the
  comments, a file that isn't UTF-8); the migration with an old `file` row; adding a `.flt` file,
  and a folder with both kinds; the kind from an upper-case extension; renaming.
- **Commit:** `Add filter playlist files`

#### Step 48b — Running filter playlists (`sap-core`, `sap-library`)

- **Store:** parses each line with `sap_core::filter` and runs it through its `ReadConn`
  (`TrackSet::AllAlbums(ArtistScope::All)` under a `Browse` with that filter, every copy with
  `library.duplicates = "all"`), keeping each track the first time a line finds it.
- **Port:** `PlaylistRead::entries(id)` stays the M3U's preview, and `filters(id)` gives a filter
  playlist's `FilterEntry`s (text, line number, the tracks it adds, or its `ParseError`).
  `tracks(id)` gives a `PlaylistTracks` for either kind: the tracks, where each preview entry's
  start (an M3U's entry *i* at *i*, a line that adds none where the next starts), and a filter
  playlist's lines skipped with their errors. The executor plays from an entry through `starts`.
  The library version is SQLite's `data_version` on the store's own connection.
- **Listing:** a filter playlist's track count and length, kept for the file's size and modified
  time and the library version, so a scan or an edit outside sap is counted again and nothing
  else is.
- **Tests,** against a fixture library: a line's order (album year → album → disc → track); a
  track two lines match, queued once, and a line that adds nothing; preferred copies, and every
  copy with `"all"`; a line that doesn't parse, skipped and reported, the rest kept; the counts
  after the library changes and after the file does; a playlist that matches nothing.
- **Commit:** `Run filter playlists against the library`

#### Step 48c — Filter playlists in the Playlists view (`sap-ui`, `sap`)

- **Rows:** a filter playlist's second line is *4 filters · 1,242 tracks · 76h 10m · modified
  yesterday*.
- **Preview:** the filters, numbered, each with the tracks it adds (`+1,204`, `+0`); a line that
  doesn't parse is marked `!` and dimmed, and its error shows at the foot of the pane while the
  cursor is on it. The pane's status is *4 filters · 1,242 tracks*.
- **Loading:** `⏎` `a` `A` `i` and the preview's `⏎` go through the playlist intents as an M3U
  does; the executor queues the tracks (undoable) and plays from the line's first track. Skipped
  lines are a toast each (*Seventies Rock: line 4 skipped: unknown field 'yeer'*), and a playlist
  that matches nothing says so.
- **Tests:** snapshots of the §3.8 mockup with the filter playlist highlighted, and its preview
  focused on the bad line; each key's intent against the fake store; the executor's queue for
  `⏎`, for `a`, and from a line; the toasts.
- **Commit:** `Show and load filter playlists`

#### Step 48d — Saving the Library's filter (`sap-ui`, `sap`)

- **`w`** in the Library's panes opens *Save filter as playlist* (§3.8): the queue's save dialog
  (`SaveDialog`) made to serve both, with the filter shown above the name, `+ New filter
  playlist "…"`, and only filter playlists offered. Picking one asks *replace its 4 filters* or
  *append this filter as the 5th*. With no filter, or one that doesn't parse, `w` opens nothing
  and a toast says why.
- **Keys:** `Action::SaveFilter` (`w` in the Library's panes; on the help bar as `w save`,
  kept before `v view` and `c reveal` when the bar is short of room). The dialog moves to `views::save_dialog` with a
  `Saving` (the queue's track count, or the filter), and `PlaylistRead::file_named` takes the
  kind it looks for. A toast from a view is `Intent::Notify`.
- **Intent:** `Intent::SaveFilter { filter, to }`, `to` as for the queue's `SaveTo`. The
  executor writes through the store (`save_filters_new`, `replace_filters`, `append_filter`),
  lists a new or unlisted file with `AddPlaylists`, and bumps `playlists_version` on an update.
  Appending a filter already there (the same text, spaces at the ends aside) changes nothing and
  says so. A `.flt` already in the playlist directory gets the question instead of being written
  over; an M3U of the same name doesn't stand in the way.
- **Tests:** snapshots of both §3.8 dialogs; a new playlist, replace, append, an append already
  there, an unlisted `.flt` by the name, an M3U by the name; no filter, and one that doesn't
  parse; the files written.
- **Commit:** `Save filters as playlists`

#### Step 48e — Editing a filter playlist's line (`sap-library`, `sap-ui`, `sap`)

- **`e`** in a filter playlist's preview (`Action::EditLine`, Playlists preview context):
  `Intent::EditFilterLine { playlist, line, text }` opens the Library with the line in the
  filter bar, applied, the bar focused with the cursor at the end, and the view in its
  editing state (`LineEdit`).
- **The editing state shows** (DESIGN.md §3.8 *Editing a line*): the prompt `Editing` in the
  accent, *line 1 of 4 · Seventies Rock* in place of the totals, and the help bar's `w save
  line  Esc stop editing` first. It lasts across mode switches and ends on saving over the line,
  on `Esc`, or on `e` on another line.
- **`w`** opens the save dialog with *↺ Save over line 1 of "Seventies Rock"* as its first row,
  picked. Saving over it (`SaveTo::Line { playlist, line, was }`) rewrites the line through the
  store's `replace_filter_line`, which refuses when the line isn't `was` any more (a toast, and
  the editing goes on); then the Playlists view shows the preview with the cursor on the line.
- **`Esc`** in the panes, with no quick-find to close, stops editing; when the bar's filter
  isn't the line's text, *Stop editing line 1 of "Seventies Rock"?* asks first (`d` discard,
  `Esc` keep editing). `e` on another line while editing asks the same.
- **How it's built:** `LineEdit` (playlist, name, the filter's number and count, its file line
  and text) travels in `Intent::EditFilterLine`, `ViewCommand::EditLine` and `SaveTo::Line`.
  The executor hands the views what follows a save through `AppState::view_commands`
  (`ViewCommand::LineSaved` to the Library, `ViewCommand::ShowLine` to Playlists). The
  question is its own key context, `StopEditing` (`d` `Action::Discard`, `Esc`); the Library's
  `help()` puts `w save line  Esc stop editing` first; the preview's help bar has `e edit` for
  a filter playlist only. The codec's `replace_filter_line` keeps every other byte.
- **Tests:** the store's line replace (comments and the other lines kept, the refusal when the
  line changed); snapshots of the filter bar while editing, the dialog's first row and the stop
  question; `Esc` with and without a change; saving over the line goes back to the preview on
  it; a mode switch keeps the editing; `e` on another line asks.
- **Commit:** `Edit a filter playlist's line in the Library`

#### Step 48f — Deleting a playlist's lines (`sap-core`, `sap-library`, `sap-ui`, `sap`)

- **Codec** (`sap_core::playlist`): `remove_entry(bytes, index, was)` cuts an M3U entry's path
  line and the `#EXTINF` line before it; `remove_filter_line(bytes, line, was)` cuts a filter's
  line. Each works on the bytes, returns `None` when the entry there isn't `was`, and leaves
  every other byte as it was (header, comments, line ends, a non-UTF-8 `.m3u`'s encoding).
- **Held changes** (store): `HeldLines` per playlist, the changed bytes and the digest of the
  file they started from. `delete_entry(playlist, index, was)` changes them and writes nothing;
  `list`, `entries` and `tracks` read them in place of the file. `write_held(id)` writes them
  through a temporary file and a rename, only while the file's digest is the one they started
  from; otherwise they're dropped and the error says the file changed. A write error keeps them
  held. A playlist left empty keeps its file. 48d's and the queue's `w` start from the held
  bytes, and 48e's `replace_filter_line` writes them with the line.
- **`d` / `Del`** in the preview (`Action::Delete` in the `PlaylistPreview` context): no
  question; `Intent::DeleteEntry { playlist, index, was }`. The executor deletes through the
  store, bumps `playlists_version`, and toasts *Deleted 4 Tom Sawyer — Rush from Road Trip
  Classics*. The view keeps the cursor on the index (or the new last line) and marks the
  preview's title `●` while the playlist has held changes.
- **Writing:** the Playlists view sends `Intent::WriteHeld(id)` when its cursor leaves a
  playlist with held changes or the view goes away (a mode switch, `e`, the player); the
  executor writes before a rename or a removal, on `Ctrl-Z`, and on quitting and
  `SIGTERM`/`SIGHUP` (`write_all_held`, a failure logged). A changed file or a write error is a
  toast (DESIGN.md §3.8 *When the file is written*).
- **Editing:** deleting a line above the one being edited renumbers `LineEdit`; deleting the line
  itself ends the editing, leaving the filter in the bar (`ViewCommand::LineDeleted`; the toast
  is the usual one, since only the Library knows what it's editing).
- **As built:** the delete's `was` is a `PreviewLine` (the M3U entry or the filter as the
  preview showed it). The Playlists view sends `WriteHeld` when its cursor leaves a playlist
  with changes held; the app writes them all after any update that leaves the view not
  showing (another mode, inline, quitting, `Ctrl-Z`), so no view has to notice that it went.
  The store writes them first before a rename, an append or saving over a line, and drops them
  on a replace.
- **Tests:** the codec (an `#EXTINF` entry, a bare path, the first and last entries, CRLF, a BOM,
  comments kept, a non-UTF-8 `.m3u` kept byte for byte, a filter line between comments, the
  refusal when the entry moved); the store (several deletes and one write, reads seeing the held
  bytes, the file left empty, a file changed on disk, a read-only file kept held, an append
  after deletes); the view (`●`, `WriteHeld` on moving off and on a mode switch, none when
  nothing is held, the cursor after deleting the last line); the executor (writes before rename,
  removal, `Ctrl-Z` and quit; the toasts; the queue left alone); the editing renumbered, and
  ended.
- **Commit:** `Delete a playlist's lines from its preview`

#### Step 48g — Undoing line changes (`sap-library`, `sap-ui`, `sap`)

- **History** (store): `HeldLines` keeps up to 50 earlier versions of the bytes, each with what
  changed (for the toast). `delete_entry` and 48e's `replace_filter_line` push one;
  `undo_line_change(id)` pops one into the held bytes, to be written as a delete is. The history
  lasts across writes and renames, and ends when the file changes on disk, on a `w` replace or
  append, on removal, and on quit.
- **`u`** in the preview (`Action::Undo` in the `PlaylistPreview` context):
  `Intent::UndoLineChange(playlist)`; the cursor goes to the restored line and a toast says what
  came back (*Restored 4 Tom Sawyer — Rush · u undo* while there's more). The delete toast gains
  `· u undo`.
- **Help bar** (preview): `⏎ play from here  d delete  e edit  u undo  ← playlists  ? help`,
  `e` only for a filter playlist and `u` only with something to undo.
- **Editing:** undoing a delete that ended an editing doesn't bring the editing back.
- **As built:** the held bytes and the history are kept together, per file, in the store's
  `lines` module (`LineChanges`), which reads and writes nothing. An undo that brings the bytes
  back to the file as it is holds nothing (no `●`, nothing to write). The history is checked
  against the file's digest when it's next used: a delete starts a new one, and `u` toasts
  *Rock changed on disk, so there's nothing to undo*. `PlaylistInfo.undoable` drives the help
  bar; the cursor goes to the restored line with 48e's `ViewCommand::ShowLine`. Removal calls
  `end_line_history` after writing what's held.
- **Tests:** a delete undone, byte for byte; several undos in order; a saved-over line undone;
  an undo after the write, written again on moving off; the 50-version limit; the history kept
  across a rename and dropped on a disk change, a `w` replace or append, and removal; the help
  bar with and without `u`.
- **Commit:** `Undo a playlist's line changes`

#### Step 49 — Playlists and sorting on the command line

DESIGN.md §3.16: `sap ITEM…` takes playlists as well as files and folders, mixed in any order:
a playlist file by its path (an M3U, or a `.flt`, which needs the library), or a listed
playlist by its name; and `--sort` sorts the queue once it's loaded.

| Step | What it adds |
|---|---|
| 49a | Playlist files on the command line, listed or not |
| 49b | Playlists by name: a path that isn't one, and `-p` |
| 49c | `--sort` |

#### Step 49a — Playlist files on the command line (`sap-library`, `sap`)

- **Items** (`play_paths`): `collect` gives what to queue in order, `Play::Files(Vec<PathBuf>)` for
  a folder's audio files or a named file, and `Play::Playlist(PathBuf)` for a file with a
  playlist extension (`PlaylistKind::of`). A folder's walk still takes audio files only, so the
  playlist files in it are left out. Lines from stdin go through the same `collect`.
- **Store:** `PlaylistStore::file_tracks(path)` gives a playlist file's `PlaylistTracks` by its
  path, listed or not, for both kinds (by its extension); `tracks(id)` reads the listed file the
  same way, with its listed kind.
  Nothing is listed or written.
- **Start-up** (`run`): the library is opened, and the `PlaylistStore` made, before the command
  line's items are read (they're read before the terminal is touched, as now). Each item's tracks
  go into the queue in its place: audio files read with `TagReader` as now (an unreadable one
  left out), playlists through the store (a missing entry kept, to be marked when played).
  On stderr: each filter line skipped (*Seventies Rock: line 4 skipped: …*), a filter playlist
  that matches nothing, the streams left out of an M3U, and a playlist file that can't be read.
  `nothing to play` when nothing's left.
- **Tests:** `collect` (a playlist file by extension in any case, kept in its place between
  files and folders; a folder's `.m3u` left out; stdin lines that are playlist files); the
  store's `file_tracks` for an unlisted M3U (relative entries, a missing file kept, a stream
  left out) and an unlisted `.flt` (a line skipped, the matches), and the same for a listed one
  by id; start-up with a mix (the queue's order, the stderr lines, nothing listed afterwards,
  preferences only restored).
- **Commit:** `Play playlist files from the command line`

#### Step 49b — Playlists by name (`sap`)

- **Names:** an ITEM that isn't a file or folder is a playlist's name; `-p` / `--playlist NAME`
  (repeatable) is always one. The `Cli` keeps ITEMs and `-p` names in the order given, from
  clap's argument indices, as `CliItem::{Path, Name}`. Stdin's lines stay paths.
- **Items** (`play_paths`): `with_stdin` turns the `CliItem`s into `Item::{Given, Piped, Name}`,
  a line from stdin being `Piped`. `collect` gives `Play::Named { name, item }` for a `-p` name
  and for a `Given` path that isn't there; a `Piped` one is *no such file or folder*.
- **Matching** (`play_names::find`, a pure function over `PlaylistStore::listed_files`, the
  `playlists` rows' files, so no playlist is read to find one): the name exactly, else ignoring
  case and accents (`fold`); a name ending in a playlist extension matches only that kind,
  without it. The list is read the first time a name needs it. Errors:
  *Rok: no such file, folder or playlist* (a positional ITEM), *Rok: no playlist is called
  that* (`-p`), and *Rock: 2 playlists are called that (…, …); give the file, or the name with
  its extension*, the files with `~` for home. A match plays as 49a's `Play::Playlist`.
- **Tests:** matching (exact before case-insensitive, two kinds and two folders refused, the
  extension picking a kind, nothing listed); the order of ITEMs and `-p` names mixed; a folder
  that shadows a name, and `-p` getting past it; a stdin line that isn't a path being an error,
  not a name; the error lines.
- **Commit:** `Play playlists by name from the command line`

#### Step 49c — Sorting the queue from the command line (`sap`)

- **`-s` / `--sort KEY`:** a clap value parser over the sort menu's keys (`artist`, `album`,
  `title`, `track`, `year`, `genre`, each with an optional `:desc`; `shuffle`), any case. An
  unknown key or `shuffle:desc` is clap's error, listing the keys. `--sort` without anything to
  play is refused before anything starts.
- **The queue:** `App::play(tracks, sort)` appends the tracks as one queue edit, then sorts the
  whole queue as another (`IntentExecutor::sort_queue`, the menu's `sort_spec`: `QueueOp::Sort`
  with `library.ignore_articles`, or a shuffle seeded from `Seeds`), then plays the first entry,
  so `u` in the Queue view gives the command line's order back. `--sort` errors are clap's
  (exit status 2, with the usage).
- **Tests:** parsing (each key, `:desc`, case, an unknown key, `shuffle:desc`); a sorted start-up
  playing the first sorted track; `u` restoring the order given; a shuffle with a fixed seed;
  `--sort` on its own refused.
- **Commit:** `Sort the queue from the command line`

#### Step 50 — The Settings mode

DESIGN.md §3.9a: a fifth tab that edits the most-changed config keys, applying each change at once
and writing `config.toml`, comments kept, when you leave it.

| Step | What it adds |
|---|---|
| 50a | `"last"` for `player.layout` and `library.artists`, and a fresh config file |
| 50b | The Settings tab, showing the settings |
| 50c | Changing settings, held, reset and undone; the screen's own settings applied |
| 50d | The behavior settings applied live |
| 50e | Writing `config.toml` when leaving Settings |
| 50f | The look applied live: theme, icons, key bindings, and the command line's notes |
| 50g | The terminal's and desktop's settings applied live: artwork, mouse, media keys |
| 50h | The chooser |
| 50i | Durations |
| 50j | The output device |

#### Step 50a — Starting as last time, or as the config says (`sap`)

DESIGN.md §3.17: before Settings can show `player.layout` and `library.artists` honestly, the rule
that the saved value wins unless the config changed since goes.

- **Config:** `player.layout` and `library.artists` take `"last"`, the new default (`last |
  compact | expanded`, `last | album | track`); the template and its test follow.
- **Start-up:** `"last"` takes the saved preference (compact, album artists when there's none);
  another value is used every run, whatever was saved. `Ctrl-P` and `t` still change the running
  sap and are still saved, so going back to `"last"` finds the latest. `Preferences::config`
  (`ConfigSeen`) and `layout_for`/`artists_for`'s overlap rule go; an old `preferences.toml` with
  its `[config]` table still loads (the table is ignored).
- **Tests:** each value of each key with and without a saved preference; `Ctrl-P`/`t` sticking
  under `"last"` and not under a fixed value; an old preferences file loading.
- **Scott's config:** once committed, `~/.config/sap/config.toml` is overwritten with the new
  template (`config::template::DEFAULT_FILE`), as asked: nothing in it is kept.
- **Commit:** `Start the player layout and Artists pane as last left, unless the config fixes them`

#### Step 50b — The Settings tab (`sap-ui`, `sap`)

- **Mode:** `ManagerMode::Settings` after Sources, `Action::ShowSettings` on `5` (from inline it
  goes full screen, as `1`–`4` do), the tab bar's fifth tab, `KeyContext::Settings` (`settings.*`
  in `[keys]`) with the list keys and `/`. The session remembers it as the other modes.
- **The table** (`sap`, `settings_editor::SETTINGS`): each row's key, group, label, kind (on/off,
  choice with its values, duration), when it applies, the file's comment for the key (from the
  template), and how to read it from a `Config`. Rows for features not built yet (ReplayGain)
  are left out until their steps.
- **The view** (`sap-ui`, `views::settings`): `SettingsView` over `ViewCtx::settings`
  (`SettingRow`s the app builds from the running config): group headings the cursor skips, the
  label, the value, the sample column, `↻` for *next start*; the footer under a rule (the
  description, then key · default · when it applies); the bottom border's place and file; below 60
  columns no samples and a one-row footer. Theme keys `settings.group`, `settings.value`,
  `settings.sample` in every built-in.
- **Tests:** snapshots at 80×24 and 120×40 in both border styles and at 50 columns; the cursor
  skipping headings and wrapping; quick-find over labels, keys and values; `5` from inline going
  full screen; every row's key in the config template (and a comment for each).
- **Commit:** `Add the Settings tab`

#### Step 50c — Changing settings (`sap-ui`, `sap`)

- **Keys** (`settings.*`): `→` `←` step a choice (wrapping), `⏎` flips an on/off, `r` the
  default, `u` undo, as `Intent::Setting(SettingEdit::…)`. The cursor's value between `‹ ›`;
  `●` on a held change, and the tab bar's *N unsaved*. A row whose live change comes in a later
  step (the theme, icons, artwork, key bindings, mouse, media keys, the device, the seek steps,
  and 50d's) doesn't change yet.
- **`SettingsEditor`** (`sap`): each row's values (`Spec` gains its choices and how to set
  one), the config as loaded and as running, a history of 50 for `u`. A change back to the
  loaded value is no longer held.
- **Applied now:** progress bars, borders, the layout (a fixed one switches as `Ctrl-P` does;
  `last` leaves the screen alone; the sample says *compact now*), the time after the bar, the
  inline help bar. Held for later: start in, resume at start, prefer embedded art.
- **Tests:** each key on each kind; wrapping; `r`; `u` back through several changes, each
  applied; a change and its undo leaving nothing held; the screen changing at once (progress
  style and borders before and after); `last` and a fixed layout, with `Ctrl-P` after each; rows
  not editable yet ignoring the keys.
- **Commit:** `Change settings in the Settings tab`

#### Step 50d — The behavior settings applied live (`sap-ui`, `sap`)

- **The Library:** `⏎ in the Library`, duplicate tracks and the Artists pane given to the
  Library view (`ViewCommand::LibraryOptions`); a fixed Artists view switches as `t` does, `last`
  leaves it, and the sample says what's shown now.
- **Playlists:** saved paths and the best copy given to the playlist store.
- **Playback:** gapless given to the playback controller, from the next track.
- **On quitting:** `ui.inline_exit` given to the terminal session (`Effect::InlineExit`).
- **Tests:** each, through the app: `⏎` in the Library after changing it, a duplicate shown or
  not, the Artists view and `t` after it, a saved playlist's paths, an upgraded entry, the next
  track loaded with or without a gap, the effect.
- **Commit:** `Apply the behavior settings as they change`

#### Step 50e — Writing `config.toml` (`sap`)

- **`config::save_changes(path, changes)`** with `toml_edit` (DESIGN.md §5.2): reads the file
  again, replaces only the changed keys' values in place, adds a missing key at the end of its
  table (and the table), writes through a temporary file renamed over it; a file that's gone is
  written from the template first; a file that doesn't parse isn't written. Values as the file
  spells them (`"1m 30s"`, `true`).
- **When:** leaving `ManagerMode::Settings` (another mode, `⏎` on a source, `Ctrl-F`), quitting,
  `SIGTERM`/`SIGHUP`, `Ctrl-Z`: the app writes as Settings stops showing (`App::write_settings`,
  once, so a failure isn't retried on every update); the `-c` file when given. Toasts:
  *Saved 2 settings to ~/.config/sap/config.toml*, or the error and *they're kept until you leave
  Settings again*. The history stays, so `u` works after a write.
- **Tests:** comments, blank lines, key order and a hand-made inline table kept byte for byte
  around a changed key; a missing key and a missing `[player]` added; a hand edit to another key
  since start kept; a gone file written from the template; a file that doesn't parse left alone
  with the changes still held; the file loading back to the values changed; each trigger writing
  once and nothing written with nothing held.
- **Commit:** `Write settings to the config file when leaving Settings`

#### Step 50f — The look applied live (`sap-ui`, `sap`)

- **Theme:** its choices are the built-ins, then the themes directory's files; each is loaded by
  name as at startup (`Theme::choose`). One that fails to load is undone, and a toast says why.
  `NO_COLOR` keeps `mono` on screen; the row says so (*mono while NO_COLOR is set*).
- **Icons** (and the help's key labels with them) and the **key bindings** preset (rebuilt with
  `[keys]`; the help bar and overlay follow).
- **Command-line overrides:** `Settings` carries the file's values for the editor and what the
  command line overrides (`--theme`, `--no-art`, `-f`/`-i`), each said on its row for the run
  (*--theme dusk this run*, `SettingRow::note`, drawn where a sample would be); changing the
  theme here takes over from `--theme`.
- **Samples:** what the vim preset adds.
- **Tests:** a theme step through the app (the screen's styles change, a user theme from the
  directory listed and loaded, a broken one undone with a toast), icons and the preset changing
  the help bar, `NO_COLOR`, the override notes and `--theme` giving way.
- **Commit:** `Apply the theme, icons and key bindings as they change`

#### Step 50g — Artwork, mouse and media keys applied live (`sap`)

- **Artwork** (`Effect::Artwork`): `run` configures the `ArtworkCache` as at startup, from the
  startup probe, and redraws; the sample says what `auto` chose here. `--no-art`'s note goes.
- **Mouse** (`Effect::Mouse`): the session turns capture on or off (full screen only, as ever).
- **Media keys** (`Effect::MediaControls`): MPRIS started or stopped.
- **Tests:** each effect through the app; the cache's change and the session's mouse state in
  their own tests.
- **Commit:** `Apply artwork, mouse and media keys as they change`

#### Step 50h — The chooser (`sap-ui`, `sap`)

- **Chooser** (`⏎` on a choice that isn't on/off; `KeyContext::SettingsChooser`, `⏎ keep  Esc
  cancel`): an overlay of the values (`SettingRow::choices`), the current one under the cursor;
  each move applies it (`SettingEdit::Try`, no undo of its own), `⏎` keeps the one under the
  cursor as one change for `u` (`SettingEdit::Keep`, the value from before), `Esc` puts the value
  from before back. Themes say where a user theme comes from (the themes directory, with `~`).
- **A change that can't be made** (a theme that won't load) goes back to the value before it,
  whether it was a step or a try.
- **Tests:** the chooser's moves, keep and cancel, through the app (the theme on screen behind
  it); `u` after a keep; a broken theme in the chooser; the overlay's snapshot.
- **Commit:** `Choose a setting's value from a list`

#### Step 50i — Durations (`sap-ui`, `sap`)

- **Seek steps:** `→` `←` along 5s, 10s, 15s, 30s, 1m, 2m, 5m (from a value between two, to the
  next one); `⏎` opens a prompt holding the value, taking anything the config file takes (`1m
  30s`), the error under the field. Applied to the executor's seeks at once.
- **Tests:** the ladder from between two steps and at the ends; the prompt (a value taken, one
  refused with its error, `Esc`); a seek after the change.
- **Commit:** `Change the seek steps in Settings`

#### Step 50j — The output device (`sap-audio`, `sap`)

- **Values:** `default`, then the backend's devices (`OutputBackend::devices`), read when the
  chooser opens or `→`/`←` first moves; a device in the file that isn't there is listed *Name
  (not found)*.
- **Applied:** `PlayerCommand::SetDevice`, playback carrying on; one that won't open (the
  engine's event) goes back to the device before, and a toast says why.
- **Tests:** the device list through a fake backend, a missing device, a change and a failed
  open.
- **Commit:** `Choose the output device in Settings`

#### Step 51 — Bar and player backgrounds (`sap-ui`)

DESIGN.md §3.14: in full screen, a color theme puts the tab bar and the help bar on its `surface`
color and the player on a new, quieter `panel` color, so the screen isn't one flat background.
Tried in a throwaway mock with both Catppuccin themes on all three terminals before writing this.

- **Theme:** a `panel` palette entry, and two styles: `bar` (the tab bar's and the help bar's
  rows) and `player.panel` (the player's rows). A theme that leaves them plain (`default` and
  `mono` set them to `{}`, as every built-in styles every key) or doesn't set them looks as it
  does today; a user theme that `extends` a built-in inherits them.
- **Screen:** in full screen, after the `text` fill, the tab bar's and help bar's rows take `bar`
  and the player's rows `player.panel`, before anything is drawn on them. That holds when the
  terminal is too short for the manager area too. Inline stays as it is: the theme's background
  under the player and the help bar.
- **Nothing drawn there brings back `text`'s background:**
  - The player's field values (Track, Year, Genre, Format) are drawn with `text`'s foreground
    only, rather than the whole `text` style.
  - `render_toast` resets its row to that row's style (`bar` in full screen, `text` inline)
    instead of always `text`.
  - The rest of the player (the progress bar, the status column, artwork and its placeholder)
    and the bars' widgets use styles without a background already; the tests hold them to it.
- **Toasts** in the color themes: `toast = { fg = "accent" }`, `toast.error = { fg = "error" }`,
  no background, so they read on the bar and inline alike. `default` and `mono` keep `reverse`.
- **The ten color themes** each get `panel`, `bar = { bg = "surface" }` and `player.panel = { bg =
  "panel" }`. `panel` is the palette's own darker shade where it has one, else derived by hand
  from `bg` (darkened), and the header comment says which:

  | Theme | `panel` | From |
  |---|---|---|
  | catppuccin-mocha | `#181825` | mantle |
  | catppuccin-latte | `#e6e9ef` | mantle |
  | dracula | `#21222c` | the darker background of Dracula's spec |
  | everforest-dark | `#232a2e` | bg_dim |
  | github-light | `#f6f8fa` | canvas subtle |
  | gruvbox-dark | `#1d2021` | bg0_h |
  | tokyo-night | `#16161e` | bg_dark |
  | nord | `#242933` | derived: nord0 darkened |
  | solarized-dark | `#00212b` | derived: base03 darkened |
  | solarized-light | `#f4eddb` | derived: base3 darkened |

- **Tests:**
  - In full screen, every cell of the tab bar's and help bar's rows has `bar`'s background, and
    every cell of the player's rows `player.panel`'s. This is checked with a track playing in the
    expanded layout with every field, with the idle player, with a toast in the tab bar, and too
    short for the manager area.
  - Inline, the same rows keep `text`'s background.
  - Each built-in color theme sets `panel`, `bar` and `player.panel`; `default` and `mono` leave
    them plain.
  - The player's snapshots are unchanged.
- **Commit:** `Give the bars and the player their own backgrounds`

#### Steps 52a–b — Discs

Most files record a disc number but no disc total (iTunes' `disk` atom writes 0), so the disc
total can't say whether an album has more than one disc. The library can: an album has more than
one when one of its tracks is on disc 2 or later, or any of its tags says there's more than one.
A missing disc number (or 0) counts as disc 1 everywhere.

#### Step 52a — The player's disc (`sap-core`, `sap-library`, `sap-ui`)

- **`Track::multi_disc`:** whether the album has more than one disc, as the library knows it. The
  library's reads fill it in (an `EXISTS` over the album's tracks, on the `tracks_album` index);
  it's `false` for a file outside the library. `Track::disc()` is the disc with a missing number
  counted as disc 1.
- **Player:** the disc shows when `multi_disc` is set, the disc is past 1, or the tags' total is
  above 1, so disc 1 of a multi-disc album now shows too. The expanded layout's track line has one
  space before the disc and no disc total: `6 of 13 (Disc 2)`.
- **Tests:**
  - An album's tracks are multi-disc when one is on disc 2, when the tags say so, and when only
    disc 2 is in the library; not when every track is disc 1 or unnumbered.
  - Every track field still survives the database, `multi_disc` worked out from the disc.
  - The player shows or leaves out the disc for each of those cases, in both layouts.
- **Commit:** `Show the disc whenever the album has more than one`

#### Step 52b — Disc headings in the Tracks pane (`sap-core`, `sap-library`, `sap-ui`)

- **One album:** when it has more than one disc, a one-line *Disc n* heading goes above the first
  track of each disc, in both track styles. The cursor never lands on it (`ListRow::heading`). An
  album whose tracks are all on disc 1 has none; one with only disc 2 here shows *Disc 2*.
- **All albums:** no headings; a track of a multi-disc album shows `Disc n` in its details.
- **Quick-find:** while it narrows the pane, no headings (the matches are in score order).
- **Order:** a track with no disc number sorts as disc 1, after its numbered tracks, in the
  Library and in the queue's sorts, instead of before disc 1.
- **`TrackRow`** carries `multi_disc` from its track. A theme style `list.heading` (each built-in
  theme gives it its `settings.group` look).
- **Tests:**
  - *The Wall* on two discs gets *Disc 1* and *Disc 2* headings in both styles, and the cursor
    goes from disc 1's last track to disc 2's first; a single-disc album with an unnumbered track
    gets none.
  - Under *All albums*, no headings, and `Disc n` in a multi-disc album's track details in both
    styles.
  - Quick-find's matches have no headings.
  - A track with no disc number sorts on disc 1, after its numbered tracks, in the Library and in
    the queue's sorts.
- **Commit:** `Head each disc of an album in the Tracks pane`

#### Steps 53a–h — Editing tags

Basic tag editing from the Library (DESIGN.md §3.6a, §4.11, A26): a track, an album's shared tags,
or an artist's name, written to the files and the library updated. The writer comes first and is
tested on every format sap plays before any dialog exists: losing a file's other frames, or
writing ID3v2.4 over 2.3, is the risk.

#### Step 53a — Queued tracks follow the library (`sap-core`, `sap`)

- **Why first:** the queue holds the tracks it was given, so after a rescan (and soon an edit) the
  Queue and the player show the old tags until the tracks are queued again.
- **On `LibraryEvent::Changed`:** the app reads the queue's library tracks again
  (`TrackSet::Tracks` by id, every copy) and swaps each entry's track for the new one, keeping
  its place, the cursor, the selection and the undo history. The playing track's tags update in
  the player the same way. A track no longer in the library keeps what it had; files outside the
  library aren't touched.
- **`PlayQueue::refresh(tracks)`** replaces entries by `TrackId`, in the undo history too (so an
  undo brings back the new tags), which isn't an undoable change and doesn't move anything.
  `PlayQueue::track_ids()` lists what to read.
- **Tests:**
  - After a change, a queued track's new title shows in the Queue and the player; the cursor,
    the selection and the undo history are as they were, and `u` undoes the edit before it.
  - A removed track, and a file outside the library, keep their tags.
- **Commit:** `Refresh queued tracks when the library changes`

#### Step 53b — Writing a file's tags (`sap-core`, `sap-library`)

- **`TagEdit`** (`sap-core::model`): a `TagField` (`Title`, `Artist`, `Artists`, `AlbumArtist`,
  `Album`, `Genre`, `TrackNumber`, `TrackTotal`, `DiscNumber`, `DiscTotal`) and a
  `TagChange` (`Set(Vec<String>)` or `Remove`).
- **`TagWriter::write(path, &[TagEdit])`** (`sap-library::tags`): reads the file's concrete type
  (strictly, without lofty's implicit conversions) and edits only the edited fields' items in its
  own tag type (`tags::write::native`: Vorbis comments, ID3v2 frames, MP4 atoms), found through
  lofty's key mapping. Split/merge through lofty's generic tag was tried first and dropped: a
  rewrite with no changes turned `TRCK=01/12` into `1/12`, split `TRACKNUMBER=1/3` and lost
  Vorbis `ENCODER` comments. The multiple values and the numbers as §4.11 says; an Artist edit also
  rewrites an `ARTISTS` tag holding the old Artist's values. `TagField::Year` comes with 53c.
  Pictures are read, since they're part of the tag written back. ID3v2.2 and a file lofty can
  only read by skipping what's broken are refused; so is a number field that isn't one.
- **ID3v2.3 stays 2.3:** the version the file had picks `use_id3v23`. If lofty doesn't expose the
  version it read, the patched lofty gets an accessor (another small patch in
  `shumatech/lofty-rs`).
- **Safety:** write to `.<name>.sap-tmp` beside the file, `fsync`, copy the permissions, rename
  over the original; on any failure remove the copy and return `TagWriteError` (with the path)
  leaving the original as it was.
- **Tests** (copies of the `sap-fixtures` files in a temporary directory: MP3, FLAC, Ogg Vorbis,
  Opus, M4A with AAC and ALAC, WAV, AIFF; an ID3v2.3 MP3 and the extra frames are made with lofty
  in the test, as `read_with` does):
  - Setting and removing each field, then `TagReader::read`, gives the edited `Track` and leaves
    every other field as it was.
  - Several artist and genre values come back as several values.
  - A comment, lyrics, a private frame and an embedded picture survive an edit.
  - An ID3v2.3 file is still 2.3 afterwards.
  - Removing the track number keeps the total, and the other way round, in each layout
    (`TRCK` `n/N`, `trkn`, `TRACKNUMBER` + `TRACKTOTAL`).
  - A file in a read-only directory fails with the path, is unchanged, and leaves no temporary
    copy.
  - An edit that changes nothing leaves every item of every tag in every fixture as it was
    (checked by hand first over 75 fixture and sample-library files: the audio decoded the same,
    and every frame, atom, comment and FLAC block matched).
  - A Vorbis `TRACKNUMBER=1/3` keeps its form until the number or total is edited; MP4's numbered
    genre goes with a new or removed genre; ID3v2.2, a broken frame and a non-number are refused.
- **Commit:** `Write tag edits to audio files`

#### Step 53c — Years and the other tags (`sap-library`)

- **Year:** written to the date tag the reader takes it from (the first of original release,
  recording, year and release that has one), in each tag, the others staying as they are
  (changed from every date with Scott on 2026-11-19, step 53c′); a full date keeps its month and
  day when its year doesn't change; a file with none gets the recording date in its format's key
  (`TDRC`, `TYER` in 2.3, `DATE`, `©day`). Removing the year removes all four.
- **The other tags** (ID3v1, APE, RIFF INFO, AIFF text chunks, a FLAC file's ID3v2): each gets
  the edits of the fields it already holds (decided with Scott on 2026-11-18, rather than
  removing them), joined with `; ` where it keeps one value per name; a cleared field goes from
  all. A pair edited in the main tag takes the half it lacks from them, once. `NativeTag` is
  implemented for each (`native/id3.rs` for ID3v1, `native/other.rs`). APE's `Track` names the
  number and the total, so a name also matches its key's own name, not only lofty's reverse map.
- **Tests:**
  - A year is set and removed in every format; a file with no date gets one; 10000 is refused.
  - `2001-08-27` stays for 2001 and becomes `1999` for 1999.
  - Of an original release date and a recording date, only the original release date gets the
    year, which reads back; removing the year removes both.
  - An ID3v2.3 year stays `TYER` (no `TDRC`), and a changed one loses its `TDAT`.
  - ID3v1 beside ID3v2 gets the title, year, genre and track number it held, not the album it
    didn't; a removed title and genre read back as none.
  - A RIFF-only WAV gets INFO's title and its total in `IFRM`, keeping the number from `IPRT`;
    AIFF's `NAME` follows the title; APE's `Track` becomes `1/5`.
  - Every field is removed in every format now, RIFF INFO and AIFF included.
- **Commit:** `Write years, and edits to the tags beside the main one`

#### Step 53d — The library writes tags (`sap-core`, `sap-library`)

- **`LibraryCommand::WriteTags(Vec<TrackEdits>)`:** each a `TrackId` and its `TagEdit`s, or an
  artist rename (`Rename { artist: ArtistId, name }`) that the service turns into per-track edits:
  each Album artist, Artist and Artists value whose key is the artist's is replaced, the others
  kept in order (§3.6a). The service adds each track's other copies with the same edits.
- **A job, like a scan:** the service's queue holds scans and tag writes (`Job`), run one at a
  time on the job thread, so a write never runs beside a scan; `Cancel` leaves tag writes.
  `sap-library::edit` plans the files (copies through `copy_group`, a rename through the
  artist's albums and credits), then per directory writes the files outside a transaction,
  reads them back through the source's provider, and rewrites the directory in one transaction
  (`scanner::put_directory`, shared with scans). A failure stops only its file.
- **Events:** `TagsProgress { done, total }` at most 10× a second, `TagsWritten { written,
  failed }` with each failure's file and error, then `Changed`. A scan waits behind a write and
  the other way round, as two scans do.
- **`Capabilities::can_write_tags`** (`ports::source`), true for folders; a source that can't
  has its files reported as failed. (The UI's per-track check comes with 53f, which first needs
  it.)
- **Tests:**
  - A title edit reaches the file and the row; the album and artist panes read the same as
    before.
  - An album title edit on every track moves them to a new album, and the old one is removed.
  - Editing the preferred copy of a duplicate changes both copies' files.
  - Renaming an artist replaces exact values only: *Beyonce* in album artist, artist and
    `ARTISTS`, also the `beyonce` spelling the row gathers, and not *Beyonce feat. Jay-Z*.
  - Renaming to an existing artist's name merges the two.
  - A read-only file among three is reported, the other two are written, and its row is
    unchanged.
  - The next incremental scan rereads none of the edited files.
- **Commit:** `Write tag edits through the library service`

#### Step 53e — The tag form (`sap-ui`)

- **`TagForm`** (`widgets::tag_form`): labelled one-line fields (the `TextField` editor), each
  with its original value, or `multiple values` for a field the tracks disagree on (dim, and the
  field empty when typing starts). `●` marks a changed field in the `settings.value` style, and
  an emptied one shows a dim `removed`. `↑↓`, `Tab`, `Shift-Tab` move (wrapping); `Ctrl-O` puts
  the field back as it was.
- **Validation:** number fields take whole numbers from 1, Year 1 to 9999; on `⏎` a field that
  doesn't parse is refused with a line naming it, the cursor moved to it.
- **The edits** come out as `TagEdit`s, only for changed fields: emptied → `Remove`, `; `-split
  values for Artist, Artists, Album artist and Genre.
- **`Esc`** with changes opens a confirm (*Discard 3 changes?*); with none it just closes.
- **Keys:** a `tag_form` context (under text fields) binding `⏎`, `Esc`, `↑`/`Shift-Tab`,
  `↓`/`Tab` and `Ctrl-O` (`revert_field`); its help bar. The discard question uses `confirm`.
- **The footer** counts the changes and what a save writes, from a `Reach` the dialog is given:
  *writes 2 files (1 copy)* for one track, *writes 26 tracks (52 files)* for several; *No
  changes* when there are none, and `⏎` then just closes.
- **Tests** (unit and snapshot): markers for changed, emptied and `multiple values` fields;
  `Ctrl-O`; moving wraps; a bad number is refused with the cursor on it; only changed fields make
  edits, with values split; `Esc` asks only when something changed.
- **Commit:** `Add the tag editing form`

#### Step 53f — Editing a track (`sap-ui`, `sap`)

- **`e` in the Tracks pane** opens *Edit track* (§3.6a) for the highlighted track, its first line
  the file's path (middle-ellipsized), the Artists row only when its credits differ from its
  Artist. A track whose source can't write tags gets a toast saying so instead.
  `LibraryRead::edit_reach(tracks)` answers both (rather than a `can_write_tags` alone): the
  files with their copies, for the footer, and whether every track's source kind writes tags
  (from `sources::provider`'s capabilities).
- **`⏎`** closes the dialog and sends `WriteTags`. The tab bar's status shows
  `✎ Writing tags 1/2` (`ViewCtx::tag_write`, a new `writing` icon) while `TagsProgress` comes
  in; `TagsWritten` makes a toast (*Wrote 2 files*, *Wrote 1 of 2 files; 1 failed (press !)*,
  or *Couldn't write 1 file (press !)*) and each failure goes to the error view
  (`Toasts::log`, the summary shown with `Toasts::alert`, which doesn't log it).
- **The highlight** stays on the edited track after the Library reads again, through to its new
  album and artist when the edit moved it: the app tells the Library `ViewCommand::TagsWritten`,
  and the library's next change reveals the track as `c` does. Nothing written, nothing moves.
- **Help:** `e` in the Library's keys and help bar; the form's keys in the help overlay.
- **Tests** (scenario, the app against a real library with the service faked; and the view with
  the fake library):
  - `e`, change the title, `⏎`: the edits sent are the title's only; the status and toast follow
    the events; the highlight stays on the track.
  - A track with a copy counts 2 files; one whose source can't write tags isn't edited.
  - `edit_reach` counts copies once and refuses a source kind sap doesn't know.
  - Nothing written: the highlight doesn't follow a later change.
  - Changing the album moves the highlight to the track under its new album.
  - A failure shows in the toast and the error view.
  - The Artists row shows only for a track whose credits differ.
- **Commit:** `Edit a track's tags from the Library`

#### Step 53g — Editing an album (`sap-ui`, `sap`)

- **`e` in the Albums pane** opens *Edit album* (§3.6a) with Album, Album artist, Year, Genre,
  Track total and Disc total, each the tracks' common value or `multiple values`. The tracks are
  all of the album's, not only those the filter shows (a `TrackSet::Album` read without the
  filter). The first line is the album, its artist and its track count. Nothing on *All albums*.
  `e` is bound in the Albums pane too (*Edit the album's shared tags*). An album with a track
  whose source can't write tags gets a toast (*a source of its tracks can't write them*). Both
  dialogs read their tracks without the filter, through the same check as 53f.
- **Saving** sends the changed fields for every track; the highlight follows the album to its new
  title or artist, the Albums pane keeping the focus (the follow remembers its pane).
- **Tests** (scenario against a real library, and the view with the fake one):
  - An album whose tracks share a genre shows it; one with two genres shows `multiple values`;
    a multi-disc album's track total is `multiple values`.
  - Setting a `multiple values` field sends it for every track; emptying it sends `Remove`;
    leaving it sends nothing (the form's own tests cover leaving it).
  - Under a filter that shows half the album, every track is edited.
  - A changed album artist moves the highlight to the album under its new artist.
  - `e` on *All albums* does nothing; an album with a read-only track isn't edited.
- **Commit:** `Edit an album's shared tags`

#### Step 53h — Renaming an artist (`sap-core`, `sap-library`, `sap-ui`, `sap`)

- **`e` in the Artists pane** opens *Rename artist*, a prompt holding the name, in both artist
  views. Nothing on *All artists*.
- **The hint** under the field: how many tracks have the name in a tag
  (`LibraryRead::artist_usage(id)`), and when the name typed is another artist's key, that the two
  merge, with its album count. An artist no tag names (a made-up *Various Artists*, the empty
  artist) opens the dialog with the field read-only and a line suggesting editing its albums.
  The hint counts tracks and files as the footers do (*Changes 87 tracks (95 files).*), and the
  merge check is `LibraryRead::artist_named(name)` (folded as the library groups names), its
  album count left out for an artist only credited. The read-only field shows dim with
  *Esc close*; `⏎` closes too. `PromptDialog` gains `read_only`, `set_hint` and a hint that wraps.
  An empty name is refused; the name unchanged just closes. An artist whose tracks' sources
  can't write tags gets a toast.
- **Saving** sends `WriteTags` with the rename; the highlight follows to the renamed (or merged)
  artist, found by its new name once the library changes, the Artists pane focused.
- **Tests:**
  - `artist_usage` counts album artist, artist and credit values, not values inside a longer
    credit; copies count as files; a made-up *Various Artists* counts nothing until a tag says
    it. `artist_named` folds case and spacing.
  - The hint counts the tracks and says *merge* for an existing name, not for the artist's own;
    an empty name is refused.
  - A made-up *Various Artists* can't be renamed (dim, *Esc close*, `⏎` sends nothing); one
    written in tags can.
  - Renaming to another artist's name merges them and the highlight follows.
  - In the track-artist view the rename reaches the credits, and the highlight follows.
  - An artist with a read-only track isn't renamed; *All artists* does nothing.
- **Commit:** `Rename an artist across the library`

#### Step 54a — In-place FLAC and ID3v2 writes in lofty (`shumatech/lofty-rs`, `sap`)

Writing a tag edit copied the whole file and lofty then shifted everything after the tag, about
four times the file's size per edit: 1.6–3.1 s per 8 MB track over sshfs (§4.11). The fork learns
to write only the tag's bytes, in the branch sap pins.

- **`WriteOptions::shift_data(bool)`**, `true` by default (lofty as it was). With `false`, a
  splice that would move the bytes after its range writes nothing and fails with a
  `WouldShiftError` (in `lofty::error`, the source of the `FileEncodingError`) holding the splice
  it would have made: `range()`, `replacement()`, `into_parts()`. A splice that ends at the end of
  the file is allowed: nothing follows it. The writers that splice go through one helper,
  `util::io::splice_tag`.
- **Unchanged bytes:** a splice of the same size writes only the bytes that differ, and nothing
  when it's what's already there.
- **FLAC:** the old padding blocks are dropped and one is made to fill what the new blocks leave
  of the old metadata space (none on an exact fit; it needs 4 bytes or more). Without shifting, a
  fit is taken however little padding it leaves; otherwise the preferred padding is the least
  there is, as upstream's resize tests expect (a preferred padding of 0 means none, the file
  shrinking). Upstream's `TODO` (issue 445).
- **ID3v2** in an MP3 or AAC file (not the WAV or AIFF chunk): the same rule, the tag padded to
  the old tag's size.
- **A fix found on the way:** `replace_range`'s fast path for a range at the end of the file
  truncated to the size difference instead of to the new end, so shrinking a tag that ends the
  file cut the file short. No writer reached it before; 54b's `moov` writes will. Its own commit.
- **Tests** (in the fork):
  - For FLAC and MP3, an edit that fits leaves the file's size and every byte after the tag as
    they were.
  - One that doesn't fit, with `shift_data(false)`, fails with the splice and leaves the file as
    it was; the splice applied by hand gives a file that reads back with the edit.
  - Writing what's already there doesn't write.
  - Without shifting, a fit is taken even under a large preferred padding.
  - `splice_tag`: unchanged writes nothing, the same size writes only the changed span, a move is
    refused, the end of the file grows and shrinks; `replace_range` at the end of the file.
  - lofty's own tests pass.
- **sap:** pinned to the new revision; nothing in sap changes yet, and its tests pass.
- **Commits:** in the fork, `Fix truncating after shrinking a range at the end of a file` and
  `Write FLAC and ID3v2 tags in place when they fit`, pushed to the `in-place-writes` branch
  (based on `skip-cover-art`); in sap, `Update lofty for in-place tag writes`.

#### Step 54b — MP4 writes only `moov` (`shumatech/lofty-rs`, `sap`)

- **The MP4 writer** (`AtomWriter::new_from_moov`) reads the top-level atoms' headers and then
  only `moov`, not the whole file, into the buffer the existing edit code works on; the buffer
  remembers where `moov` starts, so moving the chunk offsets (`stco`, `co64`) compares file
  positions. It edits `moov` as it did (the `free` atoms beside `ilst` used first), and the new
  `moov` goes back through `splice_tag`:
  - the same size: only the bytes that changed are written;
  - `moov` last in the file: written where it was, the file growing or shrinking there;
  - otherwise (`moov` before `mdat`, its size changed): the chunk offsets are moved by the
    difference, and with `shift_data(false)` the result is a `WouldShiftError` with `moov`'s
    range and the new `moov`; with `true`, spliced in, shifting the rest in place.
  - A fragmented file (`moof` atoms, whose offsets are outside `moov`) is read whole as before,
    and written back the same way, honouring `shift_data`. The old `save_to`, which truncated the
    file and wrote all of it back, is gone.
- **Padding:** an `ilst` that grows, or a new `meta` (a file with no tags), gets the preferred
  padding as a `free` atom after it, so the next edit fits; lofty padded only a tag that shrank.
  Removing the tag takes the `free` atoms beside it too (a taglib test expects the file back as it
  was).
- **A flaky upstream test, fixed on the way:** `register_custom_resolver` panicked on a duplicate
  name while holding the resolver lock, poisoning it, and `FileType::from_ext` then found no type
  for any extension. Its test runs beside the probe tests, which failed about one run in ten once
  54a's tests changed the order. The lock is released before the panic. Its own commit.
- **Tests** (in the fork, on a recording file that logs every range read and written):
  - `moov` last: an edit within the `free` space keeps the file's size; one past it grows the
    file at its end and leaves padding, so the next edit keeps the size; neither reads nor
    writes `mdat`'s data, and the chunk offsets still point at the same bytes, including a file
    with chunks far into `mdat` (built from the `moov`-first asset).
  - `moov` first: an edit that fits is written in place; one that doesn't fails with the splice
    (nothing written, `mdat` not read), whose chunk offsets point at the same bytes once
    applied; with shifting allowed it's spliced in, the offsets moved.
  - A tag that exactly fills `ilst` and its padding is written in place.
  - After a duplicate registration, `FileType::from_ext` still works.
  - lofty's own tests pass, three runs in a row.
- **sap:** pinned to the new revision; its tests pass.
- **Commits:** in the fork, `Don't poison the resolver lock on a duplicate registration` and
  `MP4: Read and write only moov`; in sap, `Update lofty for MP4 writes`.

#### Step 54c — Writing tags in place (`sap-library`)

- **`TagWriter::write`** (§4.11): the file is opened for reading and writing, read and edited,
  and lofty saves it in place with `shift_data(false)` and the preferred padding 1 KiB plus 0.1%
  of the file. On `WouldShiftError` (found in the error's sources), `.<name>.sap-tmp` is built
  from the part before the range (`io::copy` from a `Take` of the file, which uses
  `copy_file_range`), the replacement and the part after, given the file's permissions, and the
  save is finished on it with shifting allowed: the tags before the splice come out the same and
  aren't written, and one after it that doesn't fit either is moved within the copy. Then the
  copy is synced and renamed over the original; any failure removes it. The write in place isn't
  synced.
- **Whole-file writers:** Ogg Vorbis, Opus, WAV, AIFF, and an MP3 with an APE tag, go the old way
  (copy, lofty on the copy, rename), the file as read saved to the copy rather than read again.
- **Tests** (`tags/write/tests/in_place.rs`, on copies of the fixtures; the inode tells a write
  in place from a copy):
  - A FLAC and an MP3 whose tag fits: written in place, the size and audio bytes as they were.
  - Without room: rewritten, the audio bytes the same, padded by the rule; the next edit is in
    place at the same size.
  - An M4A with `moov` last grows in place at the end, padded by the rule; the next edit keeps
    the size.
  - An M4A with `moov` first (built from `same-song-aac.m4a`) that grows: rewritten, the `mdat`
    bytes the same, every chunk offset pointing at the same place in it, padded, its audio
    properties read as before; the next edit is in place.
  - Ogg, and an MP3 with an APE tag, go through a copy.
  - A tag that comes out the same leaves the file's bytes and mtime alone (FLAC, M4A).
  - The 53b tests, changed where in place changes them: a read-only directory refuses only a tag
    that doesn't fit (no copy can be made), and the copy keeps the permissions of a file whose
    tag doesn't fit.
  - Mutation checks: never in place, Ogg in place, an MP3 with APE in place, another padding,
    the refusal not recognised, no permissions on the copy, and padding only on the refusal
    path are each caught.
- **Measured** over sshfs on `~/Music/sap-perf-test`: M4A edits 0.75–1.4 s before, 26–55 ms
  after (growing at the end included); a 35 MB FLAC 4.5 s (12.4 s growing) before, 9–28 ms
  (4.2 s rewritten) after. sshfs has no server-side copy.
- **Commit:** `Write tags in place when they fit`

#### Step 54d — Measuring, and writing files side by side if it's worth it (`sap-library`) — dropped

- **Measured** with 54c in, over sshfs (2026-11-19): 40 copies of a 5 MB M4A, each written in
  place and read back as the library does, took 1.1–1.4 s one at a time (27–34 ms a file),
  0.83 s two at a time, 0.72 s four at a time and 0.69 s eight at a time. A 100-track artist
  rename is about 3 s one at a time against about 1.8 s four at a time; an album, about 0.35 s
  against 0.2 s.
- **Dropped** (decided 2026-11-19): a second at most for a large artist isn't worth the threads
  in the edit loop or the extra load on a slower share.

#### Step 55a — The track and album commands in Settings (`sap`, `sap-ui`)

- **Config:** `library.track_command` and `library.album_command`, strings, empty by default, in
  the template with their comments (DESIGN.md §3.15).
- **Settings** (§3.9a): two rows in the Library group, *Track command* and *Album command*, of a
  new **text** kind: `⏎` opens a prompt holding the value, `←` `→` do nothing, `r` empties it.
  The row shows the value cut to fit, or a dim `none`. The footer gains a row with an example
  and the variables, which the prompt also shows. Held and written as the other settings are; applies now.
- **Tests:** the keys load and default to empty; the rows show `none`, then the command, cut to
  the width; `⏎` edits and the change is held and written; `r` empties it; the footer lists the
  variables; every row's key is in the template (the existing test).
- **Commit:** `Add the track and album commands to Settings`

#### Step 55b — Planning a command's runs (`sap`)

- **`CommandPlan`:** what `Ctrl-T` would run for a dialog's tracks (a track, an album's, an
  artist's as the Artists view lists them), read through the library ports: the tracks with
  their other copies (as an edit reaches them), then, per DESIGN.md §3.6b's table, one run per
  file with the track command, or one per directory of each album with the album command. Each
  run has the command, its directory, its files in disc and track order, the environment
  (`path`, `filename`, `dirname`, `title`, `artist`, `album`, `albumartist`, `year`; a missing
  tag set and empty; `path`, `filename`, `title` and `artist` not set for an album) and its
  header line. The plan counts its tracks, files and directories for the confirmation.
- `None` when no command applies (the key is hidden).
- **`LibraryRead::with_copies`** (`sap-core`, `sap-library`): tracks with every other copy of
  each, as full tracks, for the plan. Directories run in natural order (the first source's
  first), each one's files in disc and track order.
- **Tests** (the fake library): a track runs the track command on it and its copies; an album
  with the album command runs once per directory, copies in another folder and `CD1/` `CD2/`
  each separately, files in disc and track order; an album with only a track command runs it on
  each file; an artist runs the album command per album and directory, including a made-up
  *Various Artists*; the environment's values, empty and unset ones included; the counts;
  `None` with no command, and for a track with only an album command.
- **Commit:** `Plan the runs of a track or album command`

#### Step 55c — Running the commands (`sap`)

- **The runner:** each run is `sh -c <command> sap <files…>` (so `"$@"` is the files), in its
  directory, with its environment and the terminal as stdin, stdout and stderr; never `$SHELL`.
  A dim header line before each. While a command runs, sap catches `SIGINT` with a handler that
  does nothing: an ignored signal would stay ignored in the command across `exec`, so `Ctrl-C`
  couldn't stop it. A run ended by a signal stops the runs left. At the end the summary (*Ran 12
  times; 1 failed (exit 2). Press any key to return to sap.*, *Stopped after 3 of 12*) and a key
  read in raw mode.
- **In `run`:** `Effect::RunCommand(plan)` hands the terminal over as `Ctrl-Z` does
  (`TerminalSession::suspend`, the input reader paused), runs the plan on a worker thread, and
  keeps the loop handling player, library and MPRIS events without drawing until it's done; then
  `resume`, a full redraw, and each failure to the error view (exit status or signal; 127 *not
  found*).
- **Tests:** against `sh` in a temporary directory, with the output captured: the environment,
  the working directory and `"$@"` (a file name with spaces, quotes and `$(…)` arrives as it
  is); exit statuses and 127 in the failures; a command that kills itself with `SIGINT` stops
  the runs after it; the headers and the summary's wording; `SIGINT` caught, and not ignored by
  the command. The app asks for the handover once, and logs the failures. Checked by hand in 55e,
  once a key runs a command: in kitty, full screen and inline, the output stays in the
  scrollback, `Ctrl-C` stops the command and not sap, playback carries on to the next track
  meanwhile.
- **Also:** `SIGQUIT` (`Ctrl-\`) is caught as `SIGINT` is.
- **Commit:** `Run a track or album command with the terminal handed over`

#### Step 55d — Reading files again after a command (`sap-library`, `sap`)

- **`LibraryCommand::Reread(locators)`:** a job in the queue, so never beside a scan. The files
  are read back by directory as a tag write's are (§4.11; the read-back half of
  `edit::write_directory`), with their new size and mtime. The art results of their albums and
  of every artist they name (album artist or credited) are forgotten, so a new `cover.jpg`, or
  an `artist.jpg` above the album's folder, is found. Failures are reported as a tag write's are;
  `Changed` at the end. Done as: a reread is a tag job (`TagWork::Reread`), so `Cancel` leaves
  it; `LibraryEvent::Reread(RereadReport)` says how it went, with no progress shown.
- **The app:** `Changed` after a reread refreshes the Library and the queue (53a) and loads the
  artwork again (`Effect::RefreshArt`). A queued track's new ReplayGain tags take effect: the
  playing track's gain is set again (`PlayerCommand::SetGain`, ramped), and the next track's.
  `RunCommand` sends `Reread` with every file of the plan once the runs are done, failed or not.
- **Tests:** a file whose tags were changed outside sap is read again and its row and token
  updated; a `cover.jpg` added beside an album and an `artist.jpg` in the folder above are found
  after the reread, where they weren't before; a file that's gone is a failure and the others are
  read; a reread waits for the scan before it; the playing track's gain is set again when its
  ReplayGain tags change.
- **Commit:** `Read the files again after a command`

#### Step 55e — `Ctrl-T` in the tag dialogs (`sap-ui`, `sap`)

- **The key** (`Action::RunCommand`, bound to `Ctrl-T` in the tag form's and the rename
  dialog's contexts): in Edit track, Edit album and Rename artist, when the dialog's
  `CommandPlan` isn't `None`. The footer shows `^T run <first word of the command>` only then,
  and so does the help overlay. With changes made in the dialog, it's refused with *Save or
  discard the changes first*. Otherwise the dialog closes; one run starts at once, more ask first
  (*Run rsgain on 26 tracks (52 files, 2 folders)?*). `Intent::RunCommand(plan)` → `App::run_commands` →
  `Effect::RunCommands`.
- **Tests:** the hint and the key only with a command that applies (a track dialog with only an
  album command has neither); the refusal with changes; the confirmation's counts, and `n`
  running nothing; one run sent without asking; Rename artist on a made-up *Various Artists*
  runs; DESIGN.md §3.6a's key table and the help bar tests. Then 55c's check by hand.
- **Done as:** `CommandTarget` and `Commands` moved to `sap_ui::intent`, so the dialogs know
  whether a command applies (`ViewCtx::commands`). Rename artist has its own context
  (`rename_artist`, under `prompt`), so other prompts don't list `Ctrl-T`. The app plans on
  `Intent::RunCommand(target)`; for more than one run it holds the plan and sends the Library
  `ViewCommand::ConfirmCommand(question)`, answered by `Intent::ConfirmCommand(bool)`. The help
  overlay lists `Ctrl-T` once either command is set.
- **Commit:** `Run a command from the tag dialogs`

#### Steps 56a–c — Multiple genres

A28 (DESIGN.md §3.6, *Genres*; added 2026-11-22): a track's genres are read from separate tag
values and split on each format's separators, the filter matches each one, and the player and
lists show the first few. Several values of any tag are shown joined with ` / ` outside the Edit
dialogs. Writing doesn't change: an edited genre is written as separate values, as today.

#### Step 56a — Reading several genres (`sap-core`, `sap-library`, `sap-ui`, `sap`)

- **The model:** `Track.genre: Option<String>` becomes `genres: Vec<String>`, and `TrackRow`'s
  likewise. What reads it moves to the list: the queue's genre sort (the genres compared in
  order), tag completeness (any genre), the player, Library and Queue rows (joined with `; ` as
  now; 56c changes how they're shown), the Edit dialogs (`; `, split on save as now), MPRIS
  (`xesam:genre` gets the list), the fixtures.
- **The reader** (`sap-library::tags`): `normalize::genres(values, id3v2)` splits each value the
  tag holds on `;`, and on `/` when the tag is ID3v2 (lofty's `Tag::tag_type`), keeping a known
  slash name whole even among others (`Rock/Hip-Hop/Rap` is *Rock* and *Hip-Hop/Rap*): the
  names with a slash on lofty's ID3v1 list, and *Hip-Hop/Rap*, *R&B/Soul* and
  *Singer/Songwriter*, ignoring case. The parts are trimmed, empty ones dropped, and repeats
  (folded as the filter folds) dropped, keeping the first spelling and the order.
- **The row:** `tracks.genre` holds the genres joined with `; ` and splits back on it. No schema
  change yet.
- **Tests:** `normalize::genres`: `;` with and without spaces; `/` split only for ID3v2; the
  slash names, alone and among others; repeats differing in case and accents; empty parts;
  order kept. The reader, from fixture files: FLAC with two `GENRE` comments and one `Rock;
  Blues`; ID3v2.4 null-separated; ID3v2.3 `Rock/Blues` and `(17)(24)`; MP4 with two `©gen`
  values and *Hip-Hop/Rap* kept whole. A row rebuilt with its genres; the queue sorted by genre
  lists; Edit track showing one file's `Rock; Blues` as two values and saving a genre edit as
  separate values.
- **Done as:** the fixture builder gained `genres`. Writing several genres into an ID3v2.3
  tag gave `(Rock)Blues` (lofty's form for ID3v1 genre numbers), so they're now one value joined
  with `; ` there (decided 2026-11-22; DESIGN.md §4.11 corrected: 2.3's other frames get nulls,
  not `; `).
- **Commit:** `Read several genres from a tag`

#### Step 56b — Filtering on each genre (`sap-library`)

- **Migration 5:** `track_genres(track_id, position, name)`, `STRICT`, keyed on `(track_id,
  position)`, its rows deleted with their track. Filled in SQL from `tracks.genre` split on `;`
  and trimmed (a recursive CTE); then every track with a genre gets `mtime = -1`, so the next
  scan reads it again and splits it as the reader does (DESIGN.md §4.7).
- **Writing rows:** wherever a track's row is written (a scan, a tag write, a reread), its
  genres replace its `track_genres` rows.
- **The filter:** `Field::Genre` matches `track_genres.name` (a `Place::Related`, as credited
  artists are matched), so every operator compares one genre at a time.
- **Tests:** migrating a version-4 database with `Rock; Classic Rock` and `Metal;Heavy Metal`
  (the rows filled, the mtimes reset); each case in DESIGN.md §3.6's filter text: `genre=rock`,
  `genre==rock`, `genre==rock|metal`, two genre terms, `genre!=rock` and `-genre==rock`, a track
  with no genre under negation, a value with `;` matching nothing; a rescan, a tag write and a
  reread replacing the rows; a removed track's rows gone.
- **Done as:** the migration also rewrites `tracks.genre` from the new rows, so
  `Metal;Heavy Metal` shows as two genres before the scan.
- **Commit:** `Match each genre in the filter`

#### Step 56c — Showing several values (`sap-core`, `sap-ui`, `sap`)

- **Joining:** a helper joins values with ` / `, with an optional limit that keeps the first
  ones and says how many were left out, for a dim `+N`. Artist and album artist texts hold their
  values joined with `; `, so they're shown split on it and joined with ` / `. The separator
  chosen from mock-ups on 2026-11-22: a spaced slash groups the values inside a row of ` · `
  fields, and leaves names with commas (*Earth, Wind & Fire*) whole.
- **The Edit dialogs:** Genre shows its values joined with ` / `, or `; ` when one has a slash of
  its own (`Hip-Hop/Rap; Soul`), and splits on a spaced ` / ` as well as `;` (`Hip-Hop/Rap` stays
  one). Decided 2026-11-22.
- **Where:** the player's Genre line (up to three expanded, two compact) and artist line; the
  Library's Tracks rows (genres up to two; a second line that doesn't fit cuts them to one and
  `+N` before leaving the genre out; an artist that differs from the album artist); the Queue's
  rows (genres up to two in the second line, artists in both styles). The Edit dialogs keep `; `.
- **Tests:** the player with five genres in both layouts (`+2`, `+3`, dim); a Library row giving
  up its genres in order as it narrows; a Queue row; several artists with dots in the player,
  the Library and the Queue; the Edit dialogs unchanged. Snapshots updated.
- **Commit:** `Show several genres and artists with slashes`

#### Steps 57a–e — File info

A29 (DESIGN.md §3.6c; added 2026-11-23): `I` in the Library's Tracks pane and the Queue reads the
file and shows its format and every tag, after `mediainfo`'s General section, with its embedded
cover at the expanded player's size. Decided 2026-11-23: the Queue too (its entries can be files
outside the library), the items lofty doesn't map shown under their keys, `mediainfo`'s binary
units (`9.93 MiB`) with sap's durations (`5:13`), and a line when the file changed since the last
scan. No `e` to Edit track from the dialog (decided 2026-11-23): it adds a dialog to the Queue,
and the Edit dialog's fields aren't the file's tags.

#### Step 57a — Reading a file's info (`sap-core`, `sap-library`)

- **The model:** `FileInfo` in `sap-core::model`: the `Track` `read` gives (the Library's
  fields, the encoding, the duration), the `Container` and an MP4's major brand, size and
  modified time, the `TagFormat`s in the file (in the order sap reads them, ID3v2 with its
  version), the `InfoField`s the library doesn't keep (Encoder, Date, Original date, Release
  date, Composer, Comment, Publisher, Copyright, ISRC, Lyrics, the MusicBrainz artist and album
  artist IDs) with their values, and the `PictureInfo`s (`PictureKind`, ID3v2's types; image
  format; pixel size when the header gives it; bytes), the shown cover first.
- **The port:** `Inspector::inspect(&Locator) -> Result<FileInfo, InspectError>` in
  `sap-core::ports`, implemented by `TagReader`. `TagReader::inspect` reads with cover art on,
  each field from the tag `read` takes it from (`Tags`), the pictures' sizes from the image
  header (`image::ImageReader::into_dimensions`, nothing decoded).
- **`LibraryRead::file_state(&Locator)`:** the `ChangeToken` the library recorded, `None` for a
  file it doesn't have.
- **Tests:** every fixture inspected as it's read (the same `Track`, its size and mtime, its
  container from the manifest's codec); the M4A's brand and picture, FLAC's and the WAV's and
  AIFF's tag formats; the info fields written into FLAC, Ogg, MP4 and ID3v2.4 copies, in order;
  lyrics whole; the Vorbis vendor without an encoder tag; three pictures with the front cover
  moved first, a PNG's and a JPEG's sizes, and bytes that aren't an image keeping their MIME type;
  a missing file, a text file and the port's message; `file_state` for a recorded file and an
  unknown one.
- **Done as:** `read` and `inspect` share one parse, which now reads FLAC, Opus, Vorbis, WAV and
  AIFF through their concrete lofty types, as MPEG, MP4 and AAC already were, to get the ID3v2
  version, the Vorbis vendor and the MP4 brand. Release date became a field of its own. With no
  encoder tag, Encoder is the Vorbis comments' vendor (`reference libFLAC 1.4.3`), as `mediainfo`
  shows it. An MP3's LAME header isn't a tag and isn't read (`mediainfo` shows it). The items
  lofty doesn't map moved to 57b: lofty's generic tag drops them, so they need each format's own
  tag.
- **Commit:** `Read everything a file holds`

#### Step 57b — The other tags (`sap-core`, `sap-library`)

- **`FileInfo::other`:** every item in the file not shown elsewhere in the dialog, from each
  format's own tag, which lofty's generic one drops: ID3v2 frames (a `TXXX` under its
  description, other frames under their ID, pictures left out), Vorbis comments (by name), MP4
  atoms (a freeform `----:mean:name` by its name, others by their four letters), APE items, RIFF
  `INFO` items. An item is shown elsewhere when lofty maps its key to one of the `ItemKey`s File
  info reads. Text as written; anything else as its size in bytes. Repeats across tags (the same
  key and value) once.
- **Tests:** a `TXXX` and a `PRIV` in ID3v2; an unknown Vorbis comment and a known one left out;
  an MP4 freeform atom and a `tmpo` atom; an APE item in an MP3; binary items sized; the order
  kept.
- **Done as:** `tags::other`, with `OwnTags` (the format's own tags, cloned only when inspecting,
  so scans don't pay for them). APE, WavPack, Musepack and Speex are now read through their
  concrete types too. lofty maps every ID3v2 `COMM` frame to the comment, iTunes' `iTunNORM`
  included, so the Comment row takes only comments without a description and the others are
  listed under theirs. A key's values are gathered into one item, and a value repeated in
  another tag kept once. The MusicBrainz `UFID` is the recording ID a row shows; a `POPM` shows
  its rating (`196 of 255`); an MP4 flag atom `yes` or `no`. Checked on the sample formats: an
  FFmpeg transcode's leftovers (`major_brand`, `handler_name`) show up, as they should.
- **Commit:** `Read the tags File info doesn't name`

#### Step 57c — A file's embedded picture (`sap-core`, `sap-library`, `sap-ui`)

- **`ArtKey::Embedded(Locator)`:** the picture `TagReader::read_cover` finds, through the
  thumbnail cache like other embedded art; no folder searched, no fallback. The graphics cache
  treats it as a file's (the album's built-in image if the load fails; the dialog asks only when
  the file has a picture), not decided by the library.
- **Tests:** a file with a picture and a `cover.jpg` beside it gives the picture; one with only
  the folder's `cover.jpg` gives nothing; `file` gives the thumbnail; the graphics cache's kind
  for the key.
- **Done as:** the resolver's usual search over a file alone (no directories), so
  `library.prefer_embedded_art` doesn't matter and the thumbnail cache is shared with the album's
  embedded art. Nothing is remembered in the database: like `File`, the key isn't the library's,
  so a scan doesn't load it again.
- **Commit:** `Load a file's own embedded picture`

#### Step 57d — The File info dialog (`sap-ui`)

- **`views::file_info::FileInfoDialog`**: `Reading`, `Ready` or `Failed`. Its rows from a
  `FileInfo`, in §3.6c's groups under dim headings: Format names (`FLAC`, `MPEG Audio`,
  `MPEG-4 · Apple audio with iTunes info`, …), the Audio line from `AudioProperties`'s long form,
  sizes in binary units to three figures (`9.93 MiB`, `157 KiB`, `812 B`), Modified as Playlists
  dates a file, the tag formats joined with ` + `, the Cover row (`none` when empty, `· 3
  pictures`), `1 of 9`, values joined with ` / `, Lyrics counted, binary items sized. Missing
  fields left out.
- **Layout:** the path on top; the cover's slot at the expanded player's art box beside the file
  rows, left out with no picture, with `ascii` or `off` artwork, or below 60 columns; long values
  wrapped under their column; the stale line; the keys and `▼ N more`. Up to 100 columns wide
  and the manager area's height. `↑` `↓` `PgUp` `PgDn` `Home` `End` scroll; `Esc` and `I` close.
  `KeyContext::FileInfo` and its defaults.
- **Tests:** the rows for each fixture's `FileInfo` (unit tests on the formatting: sizes at each
  unit's edges, brands, the Cover row, other items sorted as read); snapshots with the cover,
  without it, at 59 columns, scrolled to the end, `Reading…`, a failure, and the stale line.
- **Done as:** `views::file_info` (the dialog, its `Layout`) and `file_info::rows` (the `Row`s
  for a `FileInfo`, unit-tested). The cover is a fixed column: the rows scroll beside it, so it's
  never cut off at the top; a box shorter than its 8 rows leaves it out. A label wider than 16
  columns gets a line of its own. `sap_core::text::fmt_binary_bytes` gives `mediainfo`'s sizes;
  `ArtPainter::shows_pictures` leaves `ascii` out. `Action::FileInfo` and `KeyContext::FileInfo`
  come now, `I` bound only in File info (to close it) until 57e binds it where it opens. The
  test `FakeArt` gives embedded keys the red test image.
- **Commit:** `Show a file's info in a dialog`

#### Step 57e — Opening File info (`sap-ui`, `sap`)

- **`I`** (`Action::FileInfo`) on the Tracks pane's highlighted track and the Queue's cursor
  entry opens the dialog `Reading` and asks `Intent::Inspect { locator, track }`; nothing on the
  Artists and Albums panes or on an entry that isn't a file. The Tracks pane's help bar gets
  `I info` after `e edit`; the help overlay lists it in both.
- **The read:** the app reads on a thread of its own through `Services`' `Inspector` (sap's is a
  `TagReader`), takes `file_state` for a library track, and sends `AppEvent::Inspected`; the
  update passes it to the view as `ViewCommand::FileInfo`, which fills the dialog showing that
  locator and drops anything else. Stale when the size or mtime differs from `file_state`.
- **Tests:** the harness with a fake `Inspector`: `I` in the Tracks pane and the Queue showing
  `Reading…` then the rows; a result after `Esc` dropped; a result for another file dropped; a
  failure; the stale line for a changed library file and none for a file outside the library;
  `I` on the Albums pane doing nothing; the help bars.
- **Done as:** `Intent::Inspect(Locator)`: `file_state` already answers `None` for a file the
  library doesn't have, so no track id is needed. The app's port is `Inspections` (`app::inspect`):
  `BackgroundInspections` reads with a `TagReader` on a thread of its own and answers on the bus;
  the harness's `FakeInspections` notes the files asked for and the tests answer. The app keeps
  what it asked (file, mode, recorded state) and drops any other answer. The Queue view got a
  `home` and a `command`, and draws its overlays over an emptied queue too. `ViewCommand` lost
  `Eq` (a `FileInfo` holds floats); `AppEvent::Inspected` boxes its `FileInfo`. `App::new`'s
  views moved to `views()`.
- **Commit:** `Open a file's info from the Library and the Queue`

#### Steps 58a–b — Albums follow their tags

Found 2026-11-23: two Red Hot Chili Peppers albums retagged from `The Red Hot Chili Peppers` stayed
under that artist after a rescan and a full rescan. The tracks were read again, but a track joined
the album with its MusicBrainz release group whatever its album artist, so the albums never left
the old artist. sap's own Edit dialog re-reads its files the same way, so an album artist edited
there stuck too, and an album retitled on every track keeps the first copy's title for the same
reason. Decided 2026-11-23: both fixes; copies whose album artist is spelled differently no longer
merge (they're two artists anyway).

#### Step 58a — A release group stays with its album artist (`sap-library`)

- **`LibraryWrite::album`:** the release-group match also needs the album artist, so a retagged
  album artist gets a new album under the right artist and the emptied one goes with
  `remove_orphans`. DESIGN.md §4.7.
- **Tests:** one release group under two album artists is two albums; a track re-put with a new
  album artist moves its album and leaves no old album or artist; through the service, an album
  artist edited on a release-grouped album moves the album.
- **Commit:** `Keep a release group's album with its album artist`

#### Step 58b — An album's title follows its tracks (`sap-library`)

- **Retitling:** once a scan, an edit or a reread has put its tracks, an album whose title none of
  its tracks still carries takes the most common of their titles (ties to the first added), its
  sort title with it; the key follows unless another album has it. The album keeps its id, so its
  art and anything pointing at it stay. Run beside `remove_orphans`, not per track, so an album
  isn't renamed halfway through a directory.
- **Tests:** a release-grouped album retitled on every track takes the new title, by a rescan and
  by an edit; copies under two titles keep the first while it has tracks, and take the other's
  when they're gone; the key kept when another album has it.
- **Done as:** `LibraryWrite::retitle_albums`, called before `remove_orphans` after a scan, in
  `put_written` (edits and rereads) and in `remove_source`. Candidates are albums no track's album
  tag names; an untagged track's directory name counts as its title, as `display_album` has it.
  A title fixed only in case is taken too (copies join by normalized title, so the first
  spelling stuck the same way). Tests: the retitling rules on the writer, a case fix, an untagged
  album left alone, `most_common_title`'s ties, and through the service an edit and an outside
  retag found by a rescan.
- **Commit:** `Retitle an album when its tracks are`

#### Steps 59a–e — Editions

A30 (DESIGN.md §3.6, *Editions*; added 2026-11-27): autotag tags each release's edition label
(*2015 Remaster*) as `EDITION`, and files editions apart, but sap merges an original and its
remaster under their shared release group. Decided 2026-11-27: each edition is its own album and
never a duplicate of another; `library.show_editions` shows every edition after its album's title,
and off (the default) only for albums of one artist that share a title, across the whole library;
MPRIS follows it; the tag dialogs edit the edition; a full re-read after the migration is fine.

#### Step 59a — Reading the edition (`sap-core`, `sap-library`)

- **`Track::edition`:** read from each format's own tag (lofty's generic tag drops it): Vorbis
  and APE `EDITION`, ID3v2 `TXXX:EDITION`, MP4 `----:com.apple.iTunes:EDITION`; the first value,
  trimmed, empty as none. The main tag first, then the others, as the reader takes other fields.
  Reading the format's own tag shouldn't slow a scan: measured on `testdata` before and after.
- **File info:** Edition is a named row after Album, no longer under *Other tags*.
- **Fixtures:** the builder gains `edition`.
- **Tests:** each format's tag from fixture files, ID3v2.3 and 2.4; an empty value; none; File
  info's row, and the item gone from *Other tags*.
- **Done as:** every read now keeps the format's own tags (only File info did): `testdata`'s
  10,148 files read in 232 ms warm, against 230 ms before. The name matches ignoring case; the MP4
  atom only under `com.apple.iTunes`. A blank value leaves the edition to the next tag, as other
  fields do. Rows read back with no edition until 59b stores it.
- **Commit:** `Read the edition tag`

#### Step 59b — Each edition is an album (`sap-core`, `sap-library`)

- **Migration 6:** `tracks.edition`; `albums.edition` and `albums.title_key` (the normalized
  title), filled for existing rows, with an index on `(artist_id, title_key)`; every track's
  `mtime` set to -1 so the next scan reads the library again (DESIGN.md §4.7).
- **Album identity:** a track joins an album only of its own edition (normalized), on the
  release-group path and the title path; the edition is part of `albums.key`. `retitle_albums`
  keeps `title_key` with the title.
- **Duplicates:** copies of different editions are never grouped, before the recording rule
  (DESIGN.md §3.10); the identity key includes the edition.
- **Rows:** `AlbumRow` and `TrackRow` carry the edition; reads fill `Track::edition`.
- **Tests:** migrating a version-5 database (columns, `title_key`, mtimes); the original and its
  2015 Remaster under one release group are two albums, and by title alone; copies of one edition
  still merge across sources; same-recording tracks of two editions both shown; a retagged edition
  moves its album and leaves no orphan; every track field still survives the database.
- **Done as:** the edition goes at the end of `albums.key` and the identity key, and only when
  there is one, so every stored key stays valid and the migration rewrites none. `title_key` is
  filled by the migration's hook (`normalize` is Rust's). `album::resolve` groups a directory's
  tracks by title and edition, so two editions in one directory get their own years and artists.
  An album's edition takes its tracks' most common spelling once none carries its own, beside
  the retitling (`retitle_albums`), keeping its key. Tests: the writer's rules with and without a
  release group, the key, a retagged edition, a respelled one, `title_key` on a retitle; rows
  carrying the edition; the migration; `same_track` across editions.
- **Commit:** `Keep each edition of an album apart`

#### Step 59c — Filtering on the edition (`sap-core`, `sap-library`)

- **`Field::Edition`:** `edition` (`ed`), a text field on `tracks.edition`; a bare word matches
  it too. Filter playlists get it with the filter.
- **Tests:** `edition=remaster`, `edition==`, `edition=a|b`, `-edition=remaster` keeping tracks
  with no edition, a bare `remaster`, `album=` not matching the edition, a `.flt` playlist.
- **Done as:** a bare word goes through `tracks.search`, which now holds the edition too;
  migration 6's re-read rewrites it for every track that has one.
- **Commit:** `Match the edition in the filter`

#### Step 59d — Editing the edition (`sap-core`, `sap-library`, `sap-ui`, `sap`)

- **`TagField::Edition`:** written by the native writers to the tags 59a reads, in the main tag
  and each other tag that holds it; emptied, removed from all (DESIGN.md §4.11).
- **Dialogs:** an Edition row after Album in Edit track and Edit album; `multiple values` when an
  album's tracks disagree.
- **Commands:** `edition` among the track and album commands' variables (DESIGN.md §3.6b).
- **Tests:** written and read back in every format, ID3v2.3 staying 2.3, an MP3's APE tag
  following; removed; the other items untouched. Through the service, one track's new edition
  splits its album, and the album's edition moves it. Dialog snapshots; a command's `$edition`.
- **Done as:** the native tags take a `Key`, lofty's `ItemKey` or the edition, which each tag
  type names as the reader reads it (ID3v1, RIFF INFO and AIFF text chunks have no place for
  it). A Vorbis comment keeps its place and spelling (`edition`), as other fields do. The
  dialogs' rows are checked in text rather than snapshots, as the other dialog tests are; the
  app test that counts rows to reach Year and Track total counts the new one. The config
  template and the Settings hints list `$edition`.
- **Commit:** `Edit the edition in the tag dialogs`

#### Step 59e — Showing editions (`sap-core`, `sap-ui`, `sap`)

- **`library.show_editions`:** in the config and Settings (Library), default off, applied at once.
- **`title_shared`:** on `AlbumRow`, `TrackRow` and `Track`, whether another album of the same
  artist has the same `title_key`, from an `EXISTS` on the new index; `false` outside the library.
- **The text:** `album_text(title, edition, show)` gives `Title (Edition)`, unless the title
  already ends with the edition in parentheses or brackets (compared as the filter compares).
  Shown in the Albums pane, Tracks rows under *All albums*, the Tracks pane title, the player, the
  Queue and MPRIS; Albums-pane quick-find matches it. Not the Edit dialogs, File info, `album=`
  or saved playlists.
- **Sorting:** same-titled albums by year, then edition, none first.
- **Queued tracks:** an album added or retitled changes `title_shared` for the other albums of its
  title, so the change the Queue follows (53a) also names their tracks.
- **Tests:** `album_text` on and off, shared and not, the suffix not doubled; each place it's
  shown; a remaster added beside its original labelling both views; the setting toggled live; the
  sort; a queued track of the original picking up the shared title. Snapshots updated.
- **Done as:** `UiState::show_editions` carries the setting to every view, and `MediaState::new`
  takes the `UiState` for it. The Library view puts each album's shown title into its rows as it
  reads them (so the pane, the breadcrumb, quick-find and *Edit album*'s heading agree), and
  reads them again when the setting changes. Queued tracks needed nothing new: 53a reads every
  queued library track again on each change, `title_shared` with it. `with_edition` leaves a
  title alone when nothing's added, without copying. The Queue's row building moved out of its
  `render`, which the new field took past clippy's length. Tests: `with_edition` and
  `shown_album`; `title_shared` and the order from the reader; the Albums pane under both
  settings and live, *All albums*, quick-find and the breadcrumb; the player in both layouts;
  both Queue styles; MPRIS; the setting applied at once; a queued remaster after its original
  is added. The Settings snapshot counts 28.
- **Commit:** `Show an album's edition after its title`

#### Step 60 — The inline player's theme (`sap`)

DESIGN.md §3.14: the inline player can have a theme of its own.

- **`ui.inline_theme`:** in the config and Settings (Inline player, *Theme*), default `same` (the
  full screen's theme), else a theme name. Applied at once. The chooser lists `same`, then the
  themes; a themes-directory file named `same` isn't offered there.
- **The app** keeps `inline_theme: Option<Theme>` beside `theme`, `None` for `same`, so `same`
  follows `ui.theme` as it changes. `view_ctx!` hands the views the one for the display mode;
  nothing in `sap-ui` changes. A theme that doesn't load at startup warns and falls back to the
  full screen's; in Settings it's said and put back, as `ui.theme` is.
- **`--theme`** sets both for the run. Each row says so (*--theme nord this run*) until that
  setting is chosen here; `NO_COLOR`'s note is on both.
- **Text art:** `theme_has_color` asks the theme on screen. `run` keeps what `ui.artwork` asks
  for and, before each draw, sets the cache to what that theme allows (blocks, or the ASCII
  placeholder under `mono`), so it follows display switches and theme changes alike.
- **Tests:** the config key and its default; `Settings` loading it (`NO_COLOR`, a missing one);
  the theme on screen and `theme_has_color` following the display mode; the Settings row's
  choices, choosing one, one that doesn't load, `same` following `ui.theme`; the `--theme` and
  `NO_COLOR` notes. The Settings snapshot counts 29.
- **Commit:** `Add a theme setting for the inline player`

#### Step 61 — No ASCII artwork (`sap-ui`, `sap`)

DESIGN.md §3.4: the `ascii` artwork mode, a framed `♪♫` placeholder, is gone. It took up the
column without showing anything.

- **`Artwork::Ascii` and `ArtworkSetting::Ascii`** are removed, and `ui.artwork` loses `ascii`
  (config, template, Settings). `auto` on a terminal with neither images nor true color resolves
  to no artwork, and `blocks` under a theme without color (`NO_COLOR`, `mono`) does too, so the
  artwork column is left out.
- **`ArtPainter`:** the frame goes; artwork that failed to encode shows the `░` fill.
  `shows_pictures` goes, File info asking `shows_artwork`. `Encoder::new` can't fail.
- **Tests:** the resolve and `text_art_for` cases; the player snapshot's ASCII cases draw without
  art.
- **Commit:** `Remove the ASCII artwork mode`

#### Step 62 — One migration per release (`sap-library`)

DESIGN.md §4.7: each release has at most one migration from the release before it. The
migrations made while developing are squashed before a release; nothing has been released, so
all six become `0001`.

- **`0001_initial.sql`:** the schema as migrations 1–6 left it, with each later column beside
  the ones it goes with (`albums.title_key` and `edition`, `tracks.edition`, the ReplayGain
  peaks) and `track_genres` and `playlists` made directly. `external_playlists` is gone.
  `title_key` loses the `DEFAULT ''` that only `ALTER TABLE` needed. `albums_artist` goes:
  `albums_artist_title` starts with `artist_id`.
- **`migrations()`:** one migration and no hook; `fill_title_keys` goes.
- **The development database** is rebuilt: it's at version 6, which this sap refuses as too new.
- **Step 47** squashes again if the schema changes before the release.
- **Tests:** the upgrade tests for migrations 2–6 go; a new database is at version 1 and has
  every table.
- **Commit:** `Squash the schema migrations into one`

#### Step 63 — Three-line tracks (`sap-ui`)

DESIGN.md §3.6 *Entry styles*: the Tracks pane gets style C, three lines a track: the title, then
the time, year and every genre, then the expanded player's format and `+1 copy`. Nothing is left
out to fit; a line that doesn't fit is cut with an ellipsis.

- **`EntryStyle`:** `next` takes whether the pane has a tall style, which the Tracks pane always
  has; `track_lines` gives 1, 2 or 3. The Tracks pane starts in style B, so it stays two lines
  until `v` asks for three; a saved `artwork` style for it now draws three.
- **`TrackLook`:** `lines` replaces `two_lines`. `TrackEntry` gets `facts` and `format` for the
  third style's lines, sharing the album, disc and year fields with the second's `details`.
  Under *All albums* the album leads the second line, as in two lines.
- **Tests:** `v` cycles the Tracks pane B → C → A → B; a snapshot of three-line tracks, one
  album with every genre and the whole format, and *All albums* cut to fit.
  `FakeLibrary::set_audio` sets a track's encoding.
- **Commit:** `Add a three-line style to the Tracks pane`

#### Step 64 — Probing through tmux (`sap-ui`)

Found in step 46b2's manual check: in tmux inside kitty, with tmux's `allow-passthrough` off
(its default), sap's probe timed out after 200 ms (`no images … tmux · timed out`) and fell back
to `blocks`. DESIGN.md §5 says ratatui-image's `Picker` turns passthrough on for the pane, but
sap's own probe runs before any `Picker` exists, so the image query never reaches kitty and the
`Picker` is never made. The 200 ms also lands on the time to the first frame.

- **Fix:** `turn_on_passthrough` runs `tmux set -p allow-passthrough on` (ratatui-image's own
  command) before the query, when the hints say tmux and `TMUX` is set. Without `TMUX` (an ssh
  session started from tmux, where `TERM` still says tmux) there's no tmux server to ask. tmux
  runs with stdin, stdout and stderr away from the terminal. If it refuses (a tmux older than 3.3
  has no `allow-passthrough`) or can't be run, the log says why at `info` and the probe goes on
  as before. The probe's 200 ms deadline starts after tmux answers (about 2 ms); the elapsed
  time in the log counts both.
- **Tests:** tmux is asked for passthrough inside tmux; not outside it, nor with `TMUX` unset or
  empty; and a refusal is reported, not fatal (through a fake tmux).
- **Manual check:** tmux inside kitty with `allow-passthrough` off: kitty images, and the probe
  answered in a few milliseconds in the log.
- **Commit:** `Turn on tmux passthrough before probing`

### Phase 7 — Hardening and release

#### Step 46a — Fuzz targets

- **Fuzz targets** with `cargo-fuzz`, in `fuzz/`:
  - `filter`: `parse` on any UTF-8. Its spans must slice the input, and a query that parses
    prints to text that parses back to the same query. A dictionary (`fuzz/filter.dict`) holds
    the language's fields, operators and values.
  - `m3u`: `read` on any bytes. What it reads must survive `write` and `read` in both path
    styles. Seeded from `tests/fixtures/playlists`.
  - `tags`: `TagReader::read`, `inspect` and `read_cover` on any bytes, through one reused file
    (a memfd on Linux). Seeded from the audio and image fixtures.
- **Workspace member, not its own workspace:** the targets build against the patched lofty, and
  clippy checks them on stable in the gate. `cargo xtask fuzz` turns off the release profile's
  LTO and symbol stripping for fuzz builds. `deny.toml` allows libFuzzer's NCSA license for
  `libfuzzer-sys` only, which is never shipped.
- **`cargo xtask fuzz [target] [--time seconds]`:** 300 s a target by default. The gate runs each
  target for 10 s when nightly and cargo-fuzz are installed, and says so when they aren't. The
  corpus grows in `fuzz/corpus/`, which isn't committed, as `fuzz/artifacts/` isn't.
- **Found and fixed:**
  - An `#EXTINF` length too long for a `Duration` panicked (`from_secs_f64`). It's now no
    length.
  - A Windows drive path read from a playlist (`E:\Music\a.flac`) was written back as a broken
    `file://e%3A/…` URI. It's now written as it was read.
  - A lone CR didn't end a line, so a classic Mac playlist (old iTunes exports) read as one
    line. CR now ends a line in M3U and filter playlists, and in deleting, replacing and
    appending lines (one splitter, `decode::line_pieces`). An append to a CR file ends its line
    with CR.
- **Tests:**
  - Each fuzz target runs briefly in the gate when nightly is available.
  - xtask's target list matches `fuzz/Cargo.toml`, and the seeds and dictionary exist.
  - Each finding has a unit test.
- **Commit:** `Add fuzz targets`

#### Step 46b1 — Performance workloads and profiling

DESIGN.md §7.7. Step 46b was split in two: the workloads and `xtask profile` here, the frame
timings in the app in 46b2. The profiling itself is step 46c.

- **Synthetic library:** `LibraryFixture::synthetic(tracks, seed)` builds the §7.7 library at any
  size in one transaction, with its own small PRNG (no new dependency). The same seed gives the
  same rows. `SyntheticArt` is its `ArtProvider`. About 5.7 s for 100k tracks in release.
- **Workloads:** the `sap` crate's `perf` module, behind the non-default `perf` feature: the §7.7
  scenarios as scripts on a `Driver`, which wraps `AppHarness` (`with_library`, `into_library`)
  with ratatui's crossterm backend over a byte counter and a synchronous `ArtworkCache`. The
  harness stays `pub(crate)`. Each frame records its step, its update, render, flush and artwork
  times, and its bytes. A size change builds the terminal again: ratatui's own resize asks the
  terminal for the cursor.
- **Runner:** the `workload` example prints a report per step, with p50/p90/max.
- **`cargo xtask profile [workload [options]]`:** `cargo flamegraph` on the runner, in release
  with symbols, into `target/profile/<workload and options>.svg`. Frame pointers
  (`-C force-frame-pointers=yes`, `CFLAGS=-fno-omit-frame-pointer` for SQLite) and
  `--call-graph fp`, built in `target/profile/build`: DWARF call graphs lost the stacks in
  SQLite and wrote about 90 MB a run (0.5 MB now). The generator and the covers are
  `#[inline(never)]`, so `--post-process` can drop their stacks by name. `perf.data` and the
  scan's files (hard links to the fixtures) go in `target/profile/` too. Without a workload it
  lists them.
- **Tests:**
  - The generator is deterministic, produces the requested size, and has compilations, double
    albums, duplicates, several artists and CJK names. The covers decode.
  - Every UI workload runs at 10k tracks in the gate, as a smoke test, and the scan on 30 files.
  - Kitty artwork is encoded; percentiles and short durations; the flamegraph's file name.
- **Commit:** `Add performance workloads and profiling`

#### Step 46b2 — Frame timings

- **`sap::timing`:** `FrameClock` (empty when off), `Recorder` with fixed log histograms and the
  ten slowest frames, and the summary, logged when the clock drops. `timing::init` reads the
  filter once in `run_tui`; `mark_launch` at the top of `sap::run`.
- **Event stamps:** the bus carries each event with its send time when timings are on. Services
  get a `BusSender` (input, MPRIS, File info) whose `send` works as `mpsc::Sender`'s does;
  `recv_stamped`/`try_recv_stamped` give the time to the run loop. `AppEvent::kind` names an
  event in a word.
- **Run loop:** the draw and the event intake move into `draw` and `take_events`, timed through
  the clock.
- **Bytes:** `CountedStdout` in `sap-ui`'s console counts every write to the terminal
  (`bytes_written`).
- **Queries:** `ReadConn` times artists, albums, track rows, tracks and totals.
- **Filter:** the default filter turns `sap_timing` off, so `-v` doesn't turn timings on.
- **Tests:**
  - The histogram's buckets (exact below 8, within an eighth above, the top one open-ended) and
    nearest-rank percentiles.
  - The slowest frames kept in order; a frame without an event weighed by its own time.
  - The summary's text, from recorded frames.
  - With timings off, the clock holds nothing; a running clock records the oldest event, its
    wait and the bytes.
  - `-v` leaves timings off; `SAP_LOG` turns them on.
- **Manual check:** run sap with `SAP_LOG=info,sap_timing=debug` in kitty and in tmux inside
  kitty, then read the summary in the log.
- **Commit:** `Add frame timings`

#### Step 46c — Profiling pass

- **Profile** every workload at 100k tracks with `xtask profile`, both with the deterministic
  artwork protocol and with the kitty encoder. Also run the real app with frame timings in kitty
  and in tmux inside kitty.
- **Findings:** a table in this step with each finding, its evidence (a profile, timings, counts),
  the proposed change and its size. I stop for review here.
- **Follow-up:** each finding you approve becomes a step of its own (46c1, 46c2, …), done before
  46d. A finding that changes the design goes through §1.1's redesign route. Profiles aren't
  committed.
- **Commit:** `Record profiling findings` (docs, and the workload fixes below)

**Profiled 2026-12-05:** every workload at 100k tracks with `blocks` and `kitty`, the scan at
500 and 5,000 files, and the real app with frame timings in kitty and in tmux inside kitty. Times
are this machine's, for comparing before and after; queries were also timed alone in `sqlite3`
on a generated 100k library.

| # | Finding | Evidence | Proposed change | Size |
|---|---|---|---|---|
| F1 | Queries scoped to one artist read nearly every track: with no statistics, SQLite picks the `tracks_preferred` index (`preferred = 1`, about 95% of the rows) and then filters on the artist, instead of artist → albums → tracks. | Browse spends 82% in `LibraryView::refresh`, the `albums` and `totals` queries about 16 ms each; moving between artists is 32 ms at p90. Alone: 16 ms → 0.3 ms with `+t.preferred` or after `ANALYZE`. The same holds for *All albums* of an artist (`track_rows`). | Drop the `tracks_preferred` index (no query is helped by an index that matches nearly every row), editing `0001` while unreleased (step 62). Check the plans of the other Library queries with `EXPLAIN QUERY PLAN` tests so a planner change can't bring it back. | Small |
| F2 | The Tracks pane of every track (*All artists*, *All albums*) takes about half a second to open at 100k. | Quick-find workload: 488 ms for that frame, 70% in `track_rows`. Of its SQL (140 ms), 118 ms is the per-track multi-disc `EXISTS`, which for a one-disc album reads all its tracks to say no, again for every track. The rest is building 95k `Track`s, their credits and sort keys, and the pane's rows. | (a) Work out multi-disc and shared-title once per album (a grouped subquery joined in, or columns on `albums` kept by the writer): about 100 ms off, and off every track list. (b) A design question: load a pane's rows lazily (ids and sort keys first, details for the rows shown), for a pane of every track to open in a frame. | (a) Small; (b) Large, redesign |
| F3 | The *All* totals read the whole library again just after the artists query has. | `totals(All)` is 23–35% of startup and of each filter applied, about 25 ms at 100k. The album-artist view's totals follow from the artist rows (rows, the album and track counts summed). | Work out the *All* totals from the artist rows in the album-artist view, adding the duration to the artists query. Keep the query for the track-artist view, where tracks are counted under several artists. | Small |
| F4 | The Queue view does work over every entry on every frame. | 0.55–0.6 ms a frame with 5,000 entries, against 0.08 ms for a Library frame; 76% of it formats every entry's duration to find the time column's width. The title sums the durations again. | Size the time column from the longest duration, formatted once; keep the rest. Revisit if 50k-entry queues matter. | Small |
| F5 | Every event redraws the whole screen, changed or not: `App::update` always sets `dirty`. | Idle ticks (once a second) and keys that do nothing each draw a frame; 0.1–0.2 ms in the workloads, but up to 5–20 ms in the real kitty run (F6). | Low priority on its own. Revisit after F6: if frames are costly in a real terminal, views say whether they changed. | Medium |
| F6 | Open: in the real kitty run, nearly every frame wrote exactly 18,431 bytes, about 13 frames a second for 2¼ minutes, and some ticks rendered for about 20 ms. The workloads don't do this, even with the player's artwork drawn. | Your `sap_timing` summaries (kitty: bytes p50 = p90 = p99 = 18,431; tmux with `blocks`: p50 831). | A trace run in kitty (`SAP_LOG=info,sap_timing=trace`) to see which events and frames write it; then a finding of its own. | Investigation |
| F7 | In tmux with passthrough off, the probe waits 200 ms and artwork falls back to `blocks`. | tmux run: `timed out in 200 ms`, first frame 246 ms (53 ms in kitty). | Fixed in step 64. | Small |

**Outcomes** (reviewed 2026-12-05): F1–F4 fixed in 46c1–46c4; F7 fixed in step 64.

- **F6, resolved, not a bug:** a trace run in kitty (paging through every artist, album, track
  and a filter playlist's entries, then playing) showed no frame writing 18,431 bytes. That
  figure was the top of the histogram's bucket for 16,384–18,431, which the summary printed as
  if exact (fixed in 46c5). Of 1,238 frames, 717 were artwork arriving, about 16 KB each (a new
  image sent to kitty); keys wrote about 4.9 KB at the median, idle ticks 25–151 bytes. The
  earlier 20 ms ticks were filters applied on a tick, before F1's fix. The slowest frames: a
  28 ms key (most likely loading the filter playlist), a 10 ms key (paging the tracks), a 6.7 ms
  first redraw; render p99 575 µs.
- **F5, dropped:** idle ticks cost about 0.2 ms and 25 bytes a second in a real terminal, which
  doesn't pay for views reporting whether they changed.
- **F2b, deferred:** in Scott's library, paging every track costs about 10 ms a query; the
  349 ms is at 100k tracks. Recorded as a known limit in DESIGN.md §7.7.

Not findings: scanning is about 52 µs a file and linear; a keystroke in the filter bar draws in
about 0.1 ms and writes 30–40 bytes; a quick-find keystroke over 95k tracks matches in at most
6.5 ms; the flush is under 0.1 ms; making the app takes 0.3 ms.

**Workload fixes found on the way** (in this step's commit):

- The scan workload hard-linked the fixtures, so every copy had the same tags and one duplicate
  group held about 2,000 copies: 2.8 ms a file at 5,000 files, reranking that group on every
  batch. Each copy is now its own track (`TagWriter`), and the scan is linear.
- The quick-find workload searched the first album's 20 tracks: the Library starts on the first
  artist. It goes to *All artists* and *All albums* first now.
- The queue workload read and sorted the whole library to queue 5,000 tracks; it reads them by
  id now.
- `SyntheticArt` didn't serve the player's `ArtKey::File`, so the player only ever drew the
  built-in image; three files in four have a cover now.

#### Step 46c1 — Queries for one artist (F1, `sap-library`)

- **Migration `0002`:** drops `tracks_preferred`, which matched nearly every track: SQLite chose
  it for one artist's queries and read the whole library. Step 47 squashes it into `0001`.
- **`read.rs`:** each Library query's SQL comes from a function of its own (`artists_sql`,
  `albums_sql`, `totals_sql`, `fetch_sql`), so tests can ask for its plan.
- **Measured at 100k tracks:** moving between artists 32 ms → 0.25 ms (render p90), between
  albums 16 ms → 0.7 ms (max), the first frame 99 ms → 51 ms, clearing a filter 96 ms → 50 ms.
- **Tests:** `EXPLAIN QUERY PLAN` of the albums, totals and *All albums* queries for one artist
  starts from `albums_artist_title`, and an album's tracks from `tracks_album`, neither reading
  every track; a version-1 database loses the index; a new one is at version 2.
- **Commit:** `Drop the index on preferred tracks`

#### Step 46c2 — Per-album facts once per album (F2a, `sap-library`)

- **`fetch`:** the track queries read `TRACK_COLUMNS_WITHOUT_FACTS` (the album's two facts left
  `0`) and no longer `TITLE_SHARED`, which repeated the shared-title test. `fill_album_facts`
  then works out multi-disc and shared-title with one query over the albums fetched, before
  sorting (a track's disc counts once its album has several). `track_fields!` gives both
  column lists their fields. Writing and reranking, which read a few rows, keep
  `TRACK_COLUMNS`.
- **Measured at 100k tracks:** the pane of every track opens in 349 ms, from 488 ms; the rest
  is building its 95k rows (F2b).
- **Tests:** the existing multi-disc and shared-title tests, and a filter that leaves out an
  album's disc 2 still finds it has two.
- **Commit:** `Work out album facts once per album`

#### Step 46c3 — *All* totals from the artist rows (F3, `sap-ui`, `sap-library`)

- **`ArtistRow::duration`:** the artists query adds each artist's tracks' length.
- **`Totals::of_album_artists`:** the album-artist view's *All* totals, added up from its rows,
  where each album and track is under one artist. `LibraryView::refresh` uses it there; the
  track-artist view keeps the totals query, since a track counts under each of its artists.
- **Measured at 100k tracks:** the first frame 51 ms → 42 ms, applying a filter 146 ms →
  106 ms, clearing it 50 ms → 40 ms.
- **Tests:** on a generated library, with filters and with every copy or not, the added-up
  totals equal the query's; the Library's snapshots are unchanged.
- **Commit:** `Add up the All totals from the artists`

#### Step 46c4 — The queue's time column (F4, `sap-ui`)

- **`QueueView::render`:** the time column's width comes from the longest length, formatted
  once, not from formatting every entry's on every frame.
- **Measured with 5,000 entries:** a frame renders in 0.14 ms, from 0.56–0.6 ms.
- **Tests:** a longer duration is never narrower (proptest); the Queue's snapshots are
  unchanged.
- **Commit:** `Size the queue's time column once`

#### Step 46c5 — Percentiles marked approximate (`sap`)

- **`sap_timing`'s summary** says that p50, p90 and p99 are up to an eighth above the true value
  (a bucket's top), and max is exact: a bucket's top was taken for an exact figure (F6).
- **Docs:** the outcomes of F5, F6 and F2b in step 46c; the 100k-track limit in DESIGN.md §7.7.
- **Tests:** the summary's text.
- **Commit:** `Mark the timing percentiles as approximate`

#### Step 46d1 — Work budgets

DESIGN.md §7.7, *Work budgets*. Step 46d was split in two: the budgets in the gate here, the
on-demand instruction counts in 46d2, which needs valgrind and the `gungraun` runner.

- **Counters:** `sap_library::counters::statements`, SQLite's statement tracing on every
  connection with the new `counters` feature (`rusqlite/trace`), which `perf` turns on.
  `sap_ui::graphics::decodes` and `encodes`, always counted by the artwork worker.
- **Driver:** each frame records `Counts` since the frame before: statements, decodes, encodes,
  cells changed and their rows (a diff with the last frame's buffer; every cell after the
  terminal is made again), and allocations when `Options::allocations` gives a probe.
  `Report::by_step` and `counts_table` give them to the tests; the runner prints the table too.
- **Budgets** (`perf::budgets`, at 10k tracks): the invariants, the statements at 5k and 10k,
  and each UI workload's counts table as a snapshot.
- **Allocations:** the `allocations` test binary, with `dhat` (new dev-dependency) as its global
  allocator: browse, playing and queue at 4k and 8k, the size bound, and the 8k tables as
  snapshots. About 20 s, most of it generating the libraries.
- **Deviations from the plan:** 10k tracks, not 100k (generating 100k in the gate's debug build
  takes minutes); allocations compared with a bound, not for equality, since a frame's
  allocations follow what it shows.
- **Commit:** `Add work budgets`

#### Step 46d2 — Instruction counts

DESIGN.md §7.7, *Instruction counts*. Needs `valgrind` (Arch) and
`cargo install gungraun-runner --version 0.20.1` (the runner matches the library's version).

- **Benchmarks:** `crates/sap/benches/instructions.rs` (`gungraun` 0.20.1, a new
  dev-dependency; `required-features = ["perf"]`), over `perf::bench`: `prepared` (a copy of
  the saved library named by `SAP_PERF_LIBRARY`, and the covers), `Session` (start, keys, wait,
  redraw) and `ScanFile`. Callgrind, Gungraun's default, rather than Cachegrind: the same
  instruction counts, with no client requests to add. Gungraun clears the environment, so the
  benchmarks pass `SAP_PERF_LIBRARY` through.
- **Saved libraries:** `LibraryFixture::save` (`VACUUM INTO`) and `copy_of`; the workload
  runner's `--save-library FILE`.
- **`cargo xtask perf [--against <rev>] [--tracks <n>]`:** checks for valgrind and
  `gungraun-runner`; checks the revision out in `target/perf/worktree`; for it and then the
  working tree, saves the library and runs the benchmarks, sharing `target/perf/build` and
  Gungraun's home `target/perf/gungraun`. The revision saves the baseline `against`; the working
  tree compares with `--callgrind-limits=ir=2%`. The worktree is removed afterwards, on failure
  too. A revision from before this step has no `--save-library`, so it fails with a message.
- **Measured** on 10k tracks: two runs differ by under 0.1% (a scan's file, which allocates
  around SQLite's pages), by a few parts in a million otherwise; the 11 benchmarks take about a
  minute a side.
- **Tests:** the arguments (`--against`, `--tracks`, defaults, refusals); a saved library copies
  whole. Manual: `xtask perf` against `HEAD` on a clean tree reports no change.
- **Commit:** `Add instruction-count benchmarks`

#### Step 47 — Packaging and release tooling

Split in four on 2026-12-05. Decided then: GitHub (`github.com/shumatech/sap`, public) with
GitHub Actions for CI and releases; release tarballs for x86_64 and aarch64; AUR packages `sap`
(from source) and `sap-bin` (the release tarball). Not crates.io: the name `sap` is taken there,
and the `[patch]` forks of lofty and cpal can't be published, so sap installs from the git
repository or a checkout. The README with install and usage came before this step (5d392c7).

#### Step 47a — The release's migration (`sap-library`)

DESIGN.md §4.7: `0002` (step 46c1) is squashed into `0001`.

- **`0001_initial.sql`:** without `tracks_preferred`. `0002_drop_tracks_preferred.sql` goes.
- **The development database** is rebuilt: it's at version 2, which this sap refuses as too new.
- **Tests:** a new database is at version 1; the version-1 upgrade test goes. The read tests'
  query plans still check that nothing reads every track.
- **Commit:** `Squash migration 0002 into 0001`

#### Step 47b — `xtask dist` (`sap`, `xtask`)

- **Completions and man page:** the `sap` crate's `dist` feature (new optional dependencies
  `clap_complete` and `clap_mangen`) adds `sap::dist`, which writes the bash, zsh and fish
  completions (`sap.bash`, `_sap`, `sap.fish`) and the man page (`sap.1`) from `Cli::command()`.
  The man page adds EXAMPLES, ENVIRONMENT and FILES (DESIGN.md §4.8, §4.9) after the options;
  `Cli` names its author, for AUTHORS. The `dist-assets` example (needing `dist`) writes them
  into a directory. `xtask` doesn't build the app's dependencies.
- **`cargo xtask dist`:** one `cargo build --release --locked -p sap --features dist` of the
  binary and the example, so sap's library is compiled once (the binary doesn't use `dist`; the
  linker leaves it out); the example writes the assets into a staging directory; then
  `target/dist/sap-<version>-<target>.tar.gz`, `<target>` being rustc's host triple, holding
  `sap-<version>-<target>/` with `sap`, `LICENSE`, `README.md`, `completions/` and `man/`; and
  beside it the tarball's `.sha256` (`sha256sum` format, with `sha2`). `tar` writes it with
  owner 0 and sorted names. About 30 s after a release build, a few minutes from clean.
- **Tests:** each shell's completions name every option; the man page's sections, in order, and
  its options; `write`'s files; the tarball's layout, owners and executable binary, assembled
  from stand-in files in a temporary directory; the checksum file; a missing asset directory.
  Manual: `cargo xtask dist`, then `sha256sum -c` and `man -l`.
- **Commit:** `Add xtask dist`

#### Step 47c — GitHub Actions

- **`ci.yml`:** on pushes to `main` and pull requests, on `ubuntu-24.04`: the build packages
  (ALSA, PipeWire, PulseAudio, and JACK since the gate builds every feature; clang, cmake,
  dbus), the toolchain `rust-toolchain.toml` names, the tools pinned to the local versions
  (`cargo-nextest` 0.9.150, `cargo-deny` 0.20.2, `typos` 1.51.1, through
  `taiki-e/install-action`), a cargo cache (`Swatinem/rust-cache`), then `cargo xtask ci`. A
  second job checks `sap` with the MSRV (`rust-version`, 1.97). A newer push cancels a running
  one.
- **`release.yml`:** on a `v*` tag, `cargo xtask dist` on `ubuntu-24.04` and
  `ubuntu-24.04-arm`, without a cache, failing when the tag isn't `v` and the workspace
  version; then a GitHub Release of the tag (`gh release create --verify-tag
  --generate-notes`) with both tarballs and their checksums.
- **DESIGN.md §6.5:** rewritten to what runs: Linux only (no macOS or Windows builds), no
  nightly workflow (fuzzing stays in the local gate), coverage informational and local (no
  floor).
- **Tests:** none local beyond parsing the YAML; the first push runs `ci.yml`, and the first
  tag `release.yml`.
- **Commit:** `Add GitHub Actions workflows`

#### Step 47d — AUR packages and install docs

- **`packaging/aur/sap/PKGBUILD`:** builds the tag's source archive with the stable toolchain
  (`cargo fetch --locked`, then one `cargo build --frozen --release --features dist` of the
  binary and `dist-assets`), runs `dist-assets`, and installs the binary, completions, man page,
  README and license. `options=('!lto')`: the release profile does its own LTO. `depends` is
  what the binary links: `alsa-lib`, `libpipewire` (and `glibc`, `gcc-libs`).
- **`packaging/aur/sap-bin/PKGBUILD`:** the release tarballs for x86_64 and aarch64;
  `provides`/`conflicts` `sap`. Both PKGBUILDs keep `SKIP` checksums; `updpkgsums` fills them in
  when publishing.
- **`build.rs`:** the commit is only read when the git checkout is sap's own, so building inside
  another repository (an AUR checkout) gives the plain version.
- **Header check:** `PKGBUILD` takes `#` comments.
- **No libpulse:** cpal's PulseAudio host is pure Rust (the `pulseaudio` crate), so
  `libpulse-dev` leaves the workflows, the README and DESIGN.md §6.3.
- **Docs:** README's install section (release tarballs, `cargo install --git`, the completions
  from a clone; an AUR section waits until the packages are published); DESIGN.md §6.4 without crates.io; `docs/RELEASING.md`, the release
  checklist (migrations, version, checks, tag, AUR).
- **Tests:** the header rule. Manual: `makepkg` of `sap` from a tarball of the working tree,
  inside a git repository like an AUR checkout: the package's files, and `sap --version` without
  a commit. `namcap` and `updpkgsums` (`pacman-contrib`) aren't installed yet.
- **Commit:** `Add AUR packages`

---

## 6. Progress

| Step | Title | Status |
|---|---|---|
| 1 | Repository and workspace bootstrap | ☑ |
| 2a | Synthetic test fixtures | ☑ |
| 2b | Sample library tools | ☑ |
| 3 | Artwork proof of concept (throwaway) | ☑ |
| 4a | Text formatting | ☑ |
| 4b | Core model and format strings | ☑ |
| 5a | Terminal graphics probe and text art | ☑ |
| 5b | Artwork cache and rendering | ☑ |
| 6 | Play queue | ☑ |
| 7 | Queue sorting | ☑ |
| 8 | M3U playlist codec | ☑ |
| 9 | Filter language | ☑ |
| 10 | Duplicate identity and quality ranking | ☑ |
| 11 | Configuration, paths and logging | ☑ |
| 12a | Database schema | ☑ |
| 12b | Read queries | ☑ |
| 13 | Tag reader | ☑ |
| 14a | Source ports and folder source | ☑ |
| 14a′ | lofty fork that skips cover art | ☑ |
| 14b | Scanner and library writer | ☑ |
| 15a | Incremental rescan and missing sources | ☑ |
| 15b | Nested folders and source removal | ☑ |
| 16a | Album identity across sources | ☑ |
| 16b | Deduplicator | ☑ |
| 17 | Filter-to-SQL | ☑ |
| 18a | Thumbnail cache and album art | ☑ |
| 18b | Artist images, remembered art and cache eviction | ☑ |
| 19a | Library service | ☑ |
| 19b | Interrupted-scan reset | ☑ |
| 20 | Decoding | ☑ |
| 21 | DSP: resampling, channel mapping and gain | ☑ |
| 22a | Output backends | ☑ |
| 22b | Engine thread | ☑ |
| 22c | Playing at the track's rate | ☑ |
| 23a | Playback clock | ☑ |
| 23b | Gapless playback | ☑ |
| 24a | Terminal session | ☑ |
| 24b | Themes and icons | ☑ |
| 25a | Key chords, actions and default bindings | ☑ |
| 25b | Keymap presets, overrides and help | ☑ |
| 26a | Progress bar, tab bar and help bar | ☑ |
| 26b | Text field | ☑ |
| 27a | Rich list | ☑ |
| 27b | Quick-find | ☑ |
| 28 | Player panel | ☑ |
| 29a | Components, intents and the screen | ☑ |
| 29b | App loop and test harness | ☑ |
| 30a | Playback controller | ☑ |
| 30b | Run loop and inline player | ☑ |
| 31a | Responsive layout | ☑ |
| 31b | The app follows the terminal size | ☑ |
| 31c | Pane frames and `ui.borders` | ☑ |
| 32a | Queue list | ☑ |
| 32b | Queue edits | ☑ |
| 32c | Sort menu and quick-find in the queue | ☑ |
| 33a | Library panes | ☑ |
| 33a′ | Album years | ☑ |
| 33b | Playing from the Library | ☑ |
| 33c | Narrow Library | ☑ |
| 34a | Filter bar | ☑ |
| 34b | Filter history | ☑ |
| 34c | Quick-find in the Library | ☑ |
| 35a | File picker | ☑ |
| 35b | Picker paths and quick-find | ☑ |
| 36a | Sources view | ☑ |
| 36b | Editing sources | ☑ |
| 37a | Playlist store | ☑ |
| 37b | Playlists view | ☑ |
| 37c | Dropping file deletion | ☑ |
| 37d | Playlist database | ☑ |
| 37e | Opening, renaming and removing playlists | ☑ |
| 37f | Save dialog | ☑ |
| 38 | ~~Deleting files~~ (dropped) | — |
| 39a | Toasts | ☑ |
| 39b | Error detail view | ☑ |
| 39c | Help overlay | ☑ |
| 40a | Session store | ☑ |
| 40b | Saving and restoring the app's state | ☑ |
| 40c | The views' state | ☑ |
| 41a | The mouse, the position bar and the tabs | ☑ |
| 41b | The mouse in the lists | ☑ |
| 42a | The media controls port | ☑ |
| 42b | MPRIS over D-Bus | ☑ |
| 42c | Cover art for controllers | ☑ |
| 43a | ReplayGain peaks | ☑ |
| 43b | The gains applied | ☑ |
| 43c | Changing ReplayGain while playing, and showing it | ☑ |
| 44a | Paths from stdin | ☑ |
| 44b | ~~Inline history lines~~ (dropped) | — |
| 45 | ~~Source watching~~ (dropped) | — |
| 45a | Dropping inline history and source watching | ☑ |
| 45b | Reading the delay and length an MP4 records | ☑ |
| 45c | Trimming AAC's encoder delay | ☑ |
| 48a | Filter playlist files | ☑ |
| 48b | Running filter playlists | ☑ |
| 48c | Filter playlists in the Playlists view | ☑ |
| 48d | Saving the Library's filter | ☑ |
| 48e | Editing a filter playlist's line | ☑ |
| 48f | Deleting a playlist's lines | ☑ |
| 48g | Undoing line changes | ☑ |
| 49a | Playlist files on the command line | ☑ |
| 49b | Playlists by name on the command line | ☑ |
| 49c | Sorting the queue from the command line | ☑ |
| 50a | `"last"` for the layout and the Artists pane | ☑ |
| 50b | The Settings tab | ☑ |
| 50c | Changing settings | ☑ |
| 50d | The behavior settings applied live | ☑ |
| 50e | Writing `config.toml` | ☑ |
| 50f | The look applied live | ☑ |
| 50g | Artwork, mouse and media keys applied live | ☑ |
| 50h | The chooser | ☑ |
| 50i | Durations | ☑ |
| 50j | The output device | ☑ |
| 51 | Bar and player backgrounds | ☑ |
| 52a | The player's disc | ☑ |
| 52b | Disc headings in the Tracks pane | ☑ |
| 53a | Queued tracks follow the library | ☑ |
| 53b | Writing a file's tags | ☑ |
| 53c | Years and the other tags | ☑ |
| 53d | The library writes tags | ☑ |
| 53c′ | Write a year only to the date it's read from | ☑ |
| 53e | The tag form | ☑ |
| 53f | Editing a track | ☑ |
| 53g | Editing an album | ☑ |
| 53h | Renaming an artist | ☑ |
| 54a | In-place FLAC and ID3v2 writes in lofty | ☑ |
| 54b | MP4 writes only `moov` | ☑ |
| 54c | Writing tags in place | ☑ |
| 54d | Measuring, and writing files side by side | dropped |
| 55a | The track and album commands in Settings | ☑ |
| 55b | Planning a command's runs | ☑ |
| 55c | Running the commands | ☑ |
| 55d | Reading files again after a command | ☑ |
| 55e | `Ctrl-T` in the tag dialogs | ☑ |
| 56a | Reading several genres | ☑ |
| 56b | Filtering on each genre | ☑ |
| 56c | Showing several values | ☑ |
| 57a | Reading a file's info | ☑ |
| 57b | The other tags | ☑ |
| 57c | A file's embedded picture | ☑ |
| 57d | The File info dialog | ☑ |
| 57e | Opening File info | ☑ |
| 58a | A release group stays with its album artist | ☑ |
| 58b | An album's title follows its tracks | ☑ |
| 59a | Reading the edition | ☑ |
| 59b | Each edition is an album | ☑ |
| 59c | Filtering on the edition | ☑ |
| 59d | Editing the edition | ☑ |
| 59e | Showing editions | ☑ |
| 60 | The inline player's theme | ☑ |
| 61 | No ASCII artwork | ☑ |
| 62 | One migration per release | ☑ |
| 63 | Three-line tracks | ☑ |
| 64 | Probing through tmux | ☑ |
| 46a | Fuzz targets | ☑ |
| 46b1 | Performance workloads and profiling | ☑ |
| 46b2 | Frame timings | ☑ |
| 46c | Profiling pass | ☑ |
| 46c1 | Queries for one artist | ☑ |
| 46c2 | Per-album facts once per album | ☑ |
| 46c3 | *All* totals from the artist rows | ☑ |
| 46c4 | The queue's time column | ☑ |
| 46c5 | Percentiles marked approximate | ☑ |
| 46d1 | Work budgets | ☑ |
| 46d2 | Instruction counts | ☑ |
| 47a | The release's migration | ☑ |
| 47b | `xtask dist` | ☑ |
| 47c | GitHub Actions | ☑ |
| 47d | AUR packages and install docs | ☑ |
