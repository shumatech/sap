<!-- Copyright (c) 2026 Scott Shumate -->
<!-- SPDX-License-Identifier: MIT -->

# Artwork proof of concept: findings

The spike's code was removed in step 5b, once `sap-ui::graphics` replaced it. It's in commit
8223d75 (`git show 8223d75:spikes/art-poc/README.md`).

Tested in kitty, WezTerm, Alacritty (no graphics) and tmux 3.8 inside kitty. Raw notes are in
[OBSERVATIONS.md](OBSERVATIONS.md). The benchmark used a fixed 10×20 cell, and the probe tests
also ran in a pseudo-terminal that never answers.

Versions: ratatui 0.30.2, ratatui-image 11.1.0, image 0.25.10, lofty 0.25.5, chafa 1.18.3.
Timings are from a release build.

## 1. Do ratatui-image and ratatui 0.30 work together, and fit the planned design?

**Yes.** ratatui-image 11.1 is built for ratatui 0.30, and they compile and render together.

The planned `ImageRenderer` and `ArtworkCache` fit well:

- A `Protocol` (one encoded image for one cell box) is `Clone + Send + Sync`. It can be encoded
  on a worker thread and cached by (`ArtKey`, cell size, protocol), as planned. The spike's
  cache does exactly this.
- The `Image` widget is stateless and cheap to render from a cached `Protocol`. We don't need
  `StatefulImage` or `ThreadProtocol`, which resize at render time.
- Pre-resizing to the exact pixel box (cols × cell width, rows × cell height) and passing that
  size means ratatui-image never resizes. Resizing stays under our control (filter, square
  cropping).

Things the design should account for:

- **A kitty protocol transmits its image only on its first render**, tracked with a flag shared
  by its clones. After kitty images are deleted (`a=d`), every cached kitty protocol must be
  dropped, or the placeholders point at nothing. Clearing kitty images and clearing the cache go
  together.
- **Sixel and iTerm2 images only draw when they fit their area completely.** A list entry cut off
  at the bottom of a pane gets no image. `Protocol::needs_placeholder` reports this.
  ratatui-image's `SlicedImage` can draw partial rows if we want it.
- **Creating any `Picker` inside tmux runs `tmux set -p allow-passthrough on`** for the current
  pane. Every constructor does it, including `Picker::halfblocks()`. That's why kitty images
  worked in tmux although `allow-passthrough` is `off` globally. The setting stays on for that
  pane after sap exits. We can't avoid it with ratatui-image 11, so sap's docs should say so.
- **The `chafa-dyn` feature links libchafa at build time**, not at run time. A binary built with
  it won't start without libchafa installed. DESIGN.md §5.2 assumed it would use chafa only if
  present. `chafa-static` needs `libchafa.a` and a static glib, which Arch doesn't ship. Question
  5 replaces chafa with our own renderer.
- **`image`'s default features include an AVIF encoder** (rav1e, with an NCSA-licensed
  dependency that cargo-deny rejects) and many unneeded formats. sap should enable only `jpeg`,
  `png` and `webp`, and ratatui-image should go without `image-defaults`. That cuts about 20
  crates.
- **lofty depends on `paste`**, which RustSec marks unmaintained (RUSTSEC-2024-0436, no known
  vulnerability). It's ignored in `deny.toml` with a reason.

## 2. Is protocol and cell-size detection reliable within 200 ms?

**Yes, with our own probe. Every terminal answered in 13 ms or less:**

| Terminal | Answered in | Protocol | Cell |
|---|---|---|---|
| kitty | 13 ms | kitty | 8×18 |
| tmux 3.8 in kitty | 6 ms | kitty (through tmux) | 8×18 |
| WezTerm | 3 ms | iTerm2 | 8×18 |
| Alacritty | 0 ms | halfblocks | 8×17 |

WezTerm supports sixel and iTerm2 but not kitty's Unicode placeholders. The probe rules out kitty
and sixel there, as ratatui-image does, and picks iTerm2. Forcing kitty in WezTerm draws garbage,
and forcing sixel or iTerm2 in kitty draws nothing. sap's config docs should warn that forcing a
protocol the terminal lacks breaks the art.

**ratatui-image's own probe isn't safe to use as is.** Its timeout is configurable (it defaults to
2 s), but when the terminal doesn't answer in time, its reader thread is left blocked on stdin.
The next keypress goes to that thread, which then restores the terminal mode it saw at startup,
undoing raw mode. Tested in a pseudo-terminal that never answers:

| Probe | First `q` after startup | Terminal mode afterwards |
|---|---|---|
| ratatui-image `from_query_stdio_with_options` (200 ms) | Swallowed | Line mode and echo: keys need Enter |
| The spike's own probe | Quits | Raw, as expected |

The same thing happens when the terminal answers late, at whatever moment the late reply
arrives. A timeout also counts as success: it returns the fallback picker, not an error.

**Recommendation:** sap runs its own probe, as the spike does (`caps::probe_owned`):
- It reuses ratatui-image's public query string and response parser (`cap_parser::Parser`).
- It reads stdin with `poll` against a hard deadline, on the calling thread, so nothing is left
  reading afterwards.
- It builds the `Picker` from the result.

It costs about 100 lines and a `rustix` dependency (`event` and `termios`), which crossterm
already uses.

Also found: **an inline viewport needs a cursor-position reply.** crossterm waits 2 s for it,
and then `Terminal::with_options` fails. A terminal that never answers can't start inline mode.
sap should treat that as "fall back to full screen" rather than exit.

## 3. What does encoding cost, and is scrolling smooth?

Per image, 30 covers of 400×400, 10×20 cells:

| Protocol | Cells | Pixels | Resize | Encode | Encode p95 | Bytes sent |
|---|---|---|---|---|---|---|
| halfblocks (chafa) | 6×3 | 60×60 | 0.52 ms | 0.90 ms | 1.08 ms | (text) |
| halfblocks (chafa) | 8×4 | 80×80 | 0.54 ms | 0.93 ms | 1.03 ms | (text) |
| halfblocks (chafa) | 16×8 | 160×160 | 0.93 ms | 1.19 ms | 1.40 ms | (text) |
| sixel | 6×3 | 60×60 | 0.45 ms | 0.18 ms | 0.24 ms | 12 KB |
| sixel | 8×4 | 80×80 | 0.50 ms | 0.27 ms | 0.34 ms | 19 KB |
| sixel | 16×8 | 160×160 | 0.79 ms | 0.82 ms | 0.96 ms | 57 KB |
| kitty | 6×3 | 60×60 | 0.45 ms | 0.00 ms | 0.00 ms | 19 KB (once) |
| kitty | 8×4 | 80×80 | 0.50 ms | 0.00 ms | 0.00 ms | 34 KB (once) |
| kitty | 16×8 | 160×160 | 0.79 ms | 0.02 ms | 0.02 ms | 137 KB (once) |
| iTerm2 | 6×3 | 60×60 | 0.43 ms | 0.02 ms | 0.03 ms | (PNG) |
| iTerm2 | 8×4 | 80×80 | 0.49 ms | 0.04 ms | 0.04 ms | (PNG) |
| iTerm2 | 16×8 | 160×160 | 0.83 ms | 0.13 ms | 0.17 ms | (PNG) |

Decoding a 400×400 JPEG cover takes 0.7 ms on average (all 313 covers: 0.8 ms, max 2 ms).

**Encoding is cheap for every protocol.** Decoding, resizing and encoding a thumbnail costs
about 2 ms of worker time, so a screen of 15 new thumbnails is ready in about 30 ms.

**Scrolling is smooth in every terminal tested.** Stress scroll, 30 albums, one entry per frame
down and back, five runs each. The time is for drawing a frame, which includes writing it to the
terminal:

| Terminal | Protocol | Frame mean | Frame p95 | Slowest frame |
|---|---|---|---|---|
| kitty | kitty | 0.19–0.20 ms | 0.22–0.31 ms | 0.38 ms |
| tmux in kitty | kitty | 0.21–0.24 ms | 0.43–0.67 ms | 2.04 ms |
| WezTerm | sixel | 0.69–0.73 ms | 0.69–0.76 ms | 23–26 ms |
| WezTerm | iTerm2 | 0.55–0.60 ms | 0.50–0.73 ms | 16–20 ms |
| Alacritty | halfblocks (chafa) | 0.21–0.22 ms | 0.34 ms | 0.40 ms |

- **kitty sends each image once and then only placeholder characters**, so scrolling costs no
  more than text, even through tmux.
- **Sixel and iTerm2 resend every visible image whenever it moves** (about 130 KB per scroll step
  in a 14-entry list). WezTerm takes it fast enough that it doesn't show: one slow frame of about
  20 ms per run, and under 1 ms otherwise. The pseudo-terminal's 13–20 ms means were the
  pseudo-terminal reading slowly, not a real cost.

**Is caching by (image, cell size) enough?** Yes. Add the protocol to the key (the spike does).
Drawing placeholders while scrolling fast, which the draft suggested for sixel and iTerm2, isn't
needed.

## 4. Inline mode: placeholders, ghost images, sixel

ratatui-image's kitty protocol uses Unicode placeholders with a virtual placement (`U=1`). That's
what DESIGN.md §8.1 hoped for: the image is drawn wherever its placeholder characters are, so it
moves with the text.

The spike prints history lines with ratatui's `scrolling-regions` feature on (the default
build), so lines are inserted above the viewport without redrawing it.

On a display switch, the spike deletes all kitty images (`a=d,d=A`) and clears its cache, unless
cleanup is turned off with `g`.

**Terminal results:** inline mode looked right in kitty, WezTerm and Alacritty, and switching to
full screen always worked.

**A spike bug showed up on `e` (resizing the inline player):** the player jumped to the top of
the screen, over the text already there. Switching back cleared the screen and left the player at
the top. The cause was `CompletedFrame::area`: for an inline viewport it's the whole terminal,
not the viewport. The spike used its `y` (always 0) as the place to put the cursor back before
reopening, and before quitting. It now uses the drawn buffer's area, and a pseudo-terminal that
answers cursor queries confirms the viewport stays put through `e`, `e`, `q`. For sap:

- Track the inline viewport from `completed.buffer.area`, not `completed.area`.
- Resizing an inline viewport means clearing it, putting the cursor back at its top, and making a
  new `Terminal`. That costs a cursor-position query, and so does `Terminal::clear`, because it
  saves and restores the cursor.

After the fix, `e` and display switches worked in kitty, WezTerm and Alacritty, with no images
left behind. Two more things showed up:

- **kitty keeps separate images for the main screen and the alternate screen.** With cleanup off
  (`g`), switching from inline to full screen lost the art. The cached protocols had already
  transmitted on the main screen, so they didn't transmit again on the alternate screen.
  Switching screens must always drop cached kitty protocols. Deleting the images is just
  tidying up. The spike now clears its cache on every screen switch, and `g` only turns the
  deleting off.
- **Resizing the window moved the inline player to the top and cleared the screen**, in all three
  terminals, and quitting then left the prompt at the top. That's ratatui's design: when the
  width shrinks, `Terminal::resize` puts an inline viewport at row 0 and clears the whole screen,
  because the terminal may have reflowed the lines and the old row isn't known. It runs on its
  own from `draw`. The spike now handles resizes itself:
  1. After each frame, it parks the hidden cursor at the viewport's top left.
  2. Terminals that reflow carry the cursor along with that line.
  3. On a resize, before drawing, it clears from the cursor down and opens a new inline
     `Terminal` there.

  In a pseudo-terminal, narrowing and widening keep the viewport on its row, with no
  whole-screen clear. **Still to check in real terminals.**

## 5. Is halfblocks good enough at 8×4?

**No: plain halfblocks is recognizable, but chafa looks quite a bit better.** chafa's output looked
"surprisingly good" in kitty, WezTerm and Alacritty, and scrolled as fast as kitty images. But
chafa comes with a C library linked at build time (question 1), and loading it only when present
would need `unsafe` bindings of our own.

**So the spike has its own chafa-like renderer** (`blocks.rs`, about 200 lines):

1. Each cell is sampled as an 8×24 grid, which divides evenly into halves, thirds and eighths.
2. Every candidate symbol is a mask over that grid. Its ink takes the mean colour of the pixels
   it covers, and the rest takes the mean of the others.
3. The symbol that leaves the least squared error wins. A mask and its complement match equally
   well with the colours swapped, so only one of each pair is tried.

It has two symbol sets:

| Mode | Symbols | Masks | Encode 8×4 | Encode 16×8 |
|---|---|---|---|---|
| blocks | Half blocks, quadrants and eighth bars (U+2580–U+259F) | 19 | 0.03 ms | 0.12 ms |
| sextants | Blocks, plus the sextants (U+1FB00–U+1FB3B, Unicode 13) | 49 | 0.07 ms | 0.27 ms |
| chafa (for comparison) | Almost every symbol class chafa has | — | 0.91 ms | 0.97 ms |

Encode times are at an 8×18 cell, and resizing to the sample grid costs the same 0.5–0.9 ms as
the other protocols.

**Side by side with chafa and the graphics protocols, sextants came very close.** Sextants are a
little more blocky. chafa is smoother, but sometimes looks a little cartoon-like, because it also
uses diagonal symbols to smooth out diagonal edges. Sextants drew correctly in kitty, WezTerm and
Alacritty.

**Decision: drop chafa and use the sextant renderer as sap's text artwork.** It's pure Rust with
no `unsafe` and no system library, it's several times faster than chafa, and every build draws
the same. If diagonals ever matter, the wedge and triangle symbols (U+1FB3C–U+1FB6F) can be added
as more masks the same way.

## 6. How fast is embedded-art extraction with lofty?

The 35 sample `.m4a` files (AAC 256k, 400×400 or 600×600 JPEG art of 13–200 KB), plus three
files with large covers made for this test. Each figure is the fastest of 5 reads, so the page
cache is warm:

| File | Art | Art bytes | Tags and art | Tags only | Art decode |
|---|---|---|---|---|---|
| Sample, typical 400×400 | 400×400 | 13–75 KB | 0.04 ms | 0.04 ms | 0.2–0.6 ms |
| Sample, typical 600×600 | 600×600 | 23–200 KB | 0.05 ms | 0.05 ms | 0.3–1.6 ms |
| Flat 4000×4000 | 4000×4000 | 94 KB | 0.05 ms | 0.04 ms | 11 ms |
| Test pattern 3000×3000 | 3000×3000 | 524 KB | 0.11 ms | 0.08 ms | 10 ms |
| Noise 3000×3000 | 3000×3000 | 6.6 MB | 0.51 ms | 0.33 ms | 43 ms |

**Extraction is not a cost worth designing around.** Reading the tags with the picture takes
well under 1 ms even with a 6.6 MB cover. lofty only reads the MP4 atoms, not the audio.
Decoding the picture is what costs: roughly 1–5 ms per megapixel, depending on how much detail
the JPEG holds. It happens once per album on the art worker, and then the disk thumbnail cache
(step 18) avoids it.

Using `ParseOptions::read_cover_art(false)` makes no measurable difference to scanning speed
for typical files. It still saves memory, because the scanner doesn't need picture data.

## Other observations

- **In WezTerm, album titles and artists looked the same weight as the dimmed metadata.** A plain
  `printf` of bold, normal and dim text shows all three in each terminal, but WezTerm's are much
  closer together than kitty's or Alacritty's. That's WezTerm's rendering, and sap can keep using
  bold and dim.

## Recommendations

1. Keep ratatui-image 11.1 with `default-features = false, features = ["crossterm"]`, for the
   kitty, sixel and iTerm2 protocols only. No chafa.
2. sap runs its own terminal probe (question 2), and treats a failed cursor-position query as
   "start in full screen".
3. Cache encoded protocols by (`ArtKey`, cell box, protocol) and pre-resize to the exact pixel
   box on the worker. Deleting kitty images always clears the cache too.
4. Limit `image` to `jpeg`, `png` and `webp`.
5. Track the inline viewport from the drawn buffer's area, and handle resizes of the inline
   viewport ourselves by parking the cursor at its top (question 4).
6. Clear cached kitty protocols whenever sap switches between the main and alternate screens.
7. Draw text artwork with sap's own sextant renderer, replacing ratatui-image's halfblocks.
8. Document that sap enables tmux `allow-passthrough` for its pane, and that forcing an
   unsupported protocol breaks the art.
