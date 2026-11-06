<!-- Copyright (c) 2026 Scott Shumate -->
<!-- SPDX-License-Identifier: MIT -->

Observations
============

## Kitty

**Probe**

```
 $ ./target/release/art-poc --probe
 query:        owned: answered in 13 ms (timeout 200 ms)
 protocol:     kitty
 cell size:    8×18 px
 tmux:         false
 capabilities: []
 TERM          xterm-kitty
 COLORTERM     truecolor
 KITTY_WINDOW_ID6
 ```

**Visual**

* kitty mode looked great and scrolling by keyboard was very fast
* halfblocks looked surprisingly good and also scrolled and performed great
* ascii mode looked fine
* sixel/iterm2 not working
* inline mode looked great though switching to expand mode caused the display to move to the top of the screen and on top of the existing window text.  Switching back worked but cleared the screen and kept the player at the top.
* switching back to full screen mode always worked

**Stress**

```
$ ./target/release/art-poc
probe 0 ms owned: answered · kitty · cell 8×18
stress scroll (kitty, 30 albums): 59 frames, mean 0.20 ms, p95 0.30 ms, max 0.38 ms, 7 encodes, 13 ms total
stress scroll (kitty, 30 albums): 59 frames, mean 0.20 ms, p95 0.31 ms, max 0.33 ms, 0 encodes, 12 ms total
stress scroll (kitty, 30 albums): 59 frames, mean 0.20 ms, p95 0.24 ms, max 0.28 ms, 0 encodes, 12 ms total
stress scroll (kitty, 30 albums): 59 frames, mean 0.19 ms, p95 0.22 ms, max 0.23 ms, 0 encodes, 11 ms total
stress scroll (kitty, 30 albums): 59 frames, mean 0.19 ms, p95 0.24 ms, max 0.31 ms, 0 encodes, 11 ms total
```

## WezTerm

**Probe**

```
./target/release/art-poc --probe
query:        owned: answered in 3 ms (timeout 200 ms)
protocol:     iterm2
cell size:    8×18 px
tmux:         false
capabilities: []
TERM          xterm-256color
TERM_PROGRAM  WezTerm
COLORTERM     truecolor
WEZTERM_EXECUTABLE/usr/bin/wezterm-gui
```

**Visual**

* sixel mode looked great and scrolling by keyboard was very fast
* iterm2 mode looked great and scrolling by keyboard was very fast
* halfblocks looked surprisingly good and also scrolled and performed great
* ascii mode looked fine
* kitty not supported and showed garbage on screen
* album names and artists were not bold and the same font weight as the metadata
* inline mode looked great but had the same expand mode switching bugs as kitty

**Stress**

```
$ ./target/release/art-poc
probe 3 ms owned: answered · iterm2 · cell 8×18
stress scroll (sixel, 30 albums): 59 frames, mean 0.72 ms, p95 0.70 ms, max 25.03 ms, 8 encodes, 43 ms total
stress scroll (sixel, 30 albums): 59 frames, mean 0.69 ms, p95 0.76 ms, max 23.29 ms, 0 encodes, 41 ms total
stress scroll (sixel, 30 albums): 59 frames, mean 0.70 ms, p95 0.72 ms, max 24.11 ms, 0 encodes, 41 ms total
stress scroll (sixel, 30 albums): 59 frames, mean 0.73 ms, p95 0.69 ms, max 26.07 ms, 0 encodes, 43 ms total
stress scroll (sixel, 30 albums): 59 frames, mean 0.71 ms, p95 0.71 ms, max 23.69 ms, 0 encodes, 42 ms total
stress scroll (iterm2, 30 albums): 59 frames, mean 0.60 ms, p95 0.55 ms, max 19.91 ms, 8 encodes, 35 ms total
stress scroll (iterm2, 30 albums): 59 frames, mean 0.56 ms, p95 0.54 ms, max 18.46 ms, 0 encodes, 33 ms total
stress scroll (iterm2, 30 albums): 59 frames, mean 0.57 ms, p95 0.73 ms, max 16.35 ms, 0 encodes, 33 ms total
stress scroll (iterm2, 30 albums): 59 frames, mean 0.55 ms, p95 0.50 ms, max 17.30 ms, 0 encodes, 32 ms total
stress scroll (iterm2, 30 albums): 59 frames, mean 0.56 ms, p95 0.57 ms, max 18.27 ms, 0 encodes, 33 ms total
```

## Alacritty

**Probe**

```
$ ./target/release/art-poc --probe
query:        owned: answered in 0 ms (timeout 200 ms)
protocol:     halfblocks (chafa)
cell size:    8×17 px
tmux:         false
capabilities: []
TERM          alacritty
COLORTERM     truecolor
```

**Visual**

* halfblocks looked surprisingly good and also scrolled and performed great
* sixel, iterm2, and kitty not supported
* inline mode looked great but had the same expand mode switching bugs as kitty

**Stress**

```
$ ./target/release/art-poc
probe 0 ms owned: answered · halfblocks (chafa) · cell 8×17
stress scroll (halfblocks (chafa), 30 albums): 60 frames, mean 0.21 ms, p95 0.34 ms, max 0.40 ms, 5 encodes, 17 ms total
stress scroll (halfblocks (chafa), 30 albums): 59 frames, mean 0.21 ms, p95 0.34 ms, max 0.34 ms, 0 encodes, 13 ms total
stress scroll (halfblocks (chafa), 30 albums): 59 frames, mean 0.22 ms, p95 0.34 ms, max 0.34 ms, 0 encodes, 13 ms total
stress scroll (halfblocks (chafa), 30 albums): 59 frames, mean 0.22 ms, p95 0.34 ms, max 0.35 ms, 0 encodes, 13 ms total
stress scroll (halfblocks (chafa), 30 albums): 59 frames, mean 0.21 ms, p95 0.34 ms, max 0.34 ms, 0 encodes, 13 ms total
```

## tmux in kitty

**Probe**

```
./target/release/art-poc --probe
query:        owned: answered in 6 ms (timeout 200 ms)
protocol:     kitty
cell size:    8×18 px
tmux:         true
capabilities: []
TERM          tmux-256color
TERM_PROGRAM  tmux
COLORTERM     truecolor
TMUX          /tmp/tmux-1000/default,55780,9
```

**Visual**

* Identical looks and behavior as regular kitty

**Stress**

```
./target/release/art-poc
probe 17 ms owned: answered · kitty · cell 8×18 · tmux
stress scroll (kitty, 30 albums): 59 frames, mean 0.24 ms, p95 0.43 ms, max 1.68 ms, 7 encodes, 14 ms total
stress scroll (kitty, 30 albums): 59 frames, mean 0.24 ms, p95 0.47 ms, max 2.04 ms, 0 encodes, 14 ms total
stress scroll (kitty, 30 albums): 59 frames, mean 0.22 ms, p95 0.67 ms, max 0.99 ms, 0 encodes, 13 ms total
stress scroll (kitty, 30 albums): 59 frames, mean 0.21 ms, p95 0.48 ms, max 0.71 ms, 0 encodes, 12 ms total
stress scroll (kitty, 30 albums): 59 frames, mean 0.22 ms, p95 0.52 ms, max 0.74 ms, 0 encodes, 13 ms total
```
