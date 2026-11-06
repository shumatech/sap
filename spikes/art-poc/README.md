<!-- Copyright (c) 2026 Scott Shumate -->
<!-- SPDX-License-Identifier: MIT -->

# art-poc

A throwaway proof of concept for terminal artwork (IMPLEMENTATION.md step 3). It's deleted in
step 5. The results are in [FINDINGS.md](FINDINGS.md).

## Running it

```sh
cargo build --release -p art-poc
./target/release/art-poc --probe     # what the terminal query finds
./target/release/art-poc             # full screen
./target/release/art-poc --inline    # inline, under the prompt
./target/release/art-poc --bench     # encode and extraction timings
```

Albums come from `testdata/covers` (`cargo xtask sample-library`). Without the sample library,
the committed fixture images are used.

Options:

- `--art auto|kitty|sixel|iterm2|halfblocks|ascii|blocks|sextants` forces a protocol. `blocks` and
  `sextants` are the spike's own chafa-like text renderer, without and with sextant symbols.
- `--probe-with owned|library` picks the probe: the spike's own (the default) or ratatui-image's.
- `--albums N` sets how many albums to load (30 by default).
- `--cell 10x20` sets the cell size for `--bench` instead of probing.

Builds:

- The default build uses plain halfblocks for ratatui-image's text fallback.
- `--features chafa` renders that fallback with chafa instead, for comparison. libchafa must be
  installed (Arch `chafa`).
- `--no-default-features` turns off ratatui's scrolling regions, so inline history lines redraw
  the player instead of scrolling above it.

## Keys

| Key | Action |
|---|---|
| `q`, `Esc` | Quit |
| `f` | Switch between full screen and inline |
| `e` | Switch between the 4-line and 8-line player |
| `↑` `↓` `PgUp` `PgDn` `Home` `End` | Move through the album list |
| `Enter`, `n`, `p` | Play the selected, next or previous album |
| `0`–`7` | Artwork: auto, kitty, sixel, iTerm2, halfblocks, ASCII, blocks, sextants |
| `S` | Stress scroll: one entry per frame to the end and back, then report frame times |
| `h`, `H` | Print 1 or 20 history lines above the inline player |
| `a` | Print a history line every second |
| `c` | Clear the artwork cache |
| `x` | Delete all kitty images now |
| `g` | Turn deleting kitty images on display switches on or off |
| `r` | Probe the terminal again, such as after changing the font size |

The full-screen status line shows the protocol, the probe result, the average frame time and the
cache counters. The probe result and any stress-scroll results are printed again after quitting.

## Manual checklist

Run this in each terminal: kitty or Ghostty, a sixel terminal (such as foot, WezTerm, Konsole or
`xterm -ti vt340`), tmux inside the kitty or Ghostty window, zellij if you use it, and one terminal
without graphics. Note anything odd: misplaced, stretched or cropped art, images left behind, or
flicker.

1. `art-poc --probe`. Paste the output.
2. `art-poc`. Is the art square and lined up with the text? Which protocol does the status line
   show?
3. Press `S` and watch the scroll. Is it smooth? Are images left behind? Paste the stress line
   printed after quitting.
4. Press `1`–`5` in turn, and `S` again for each protocol that draws anything. Which protocols
   draw correctly?
5. Press `4` (halfblocks), then `e` to switch between the 8×4 and 16×8 players. Is halfblocks good
   enough at 8×4?
6. Quit, then `art-poc --inline` from a shell prompt with some output above it. Press `h` a few
   times, then `H`, then `a` for about 10 seconds. Does the art stay with the player? Do the
   history lines scroll normally?
7. Still inline: press `e` twice, then `f` (to full screen) and `f` again (back). Any images left
   behind or misplaced? Press `g` (cleanup off) and repeat.
8. Resize the window in both modes. Change the font size, then press `r`.
9. Press `q` inline. Does the prompt come back where it started, with nothing left on screen?
