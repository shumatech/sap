<!-- Copyright (c) 2026 Scott Shumate -->
<!-- SPDX-License-Identifier: MIT -->

# sap — Simple Audio Player

**sap** is a keyboard-driven music player and library manager for the terminal, written in Rust. It displays real album art, supports gapless playback, and can run either full screen or as a compact player right below your shell prompt.

![The Library in full screen with the tokyo-night theme](docs/library_full_tokyo.webp)

*The Library filtered to `genre=blues`, showing artist images, album art, and the player below.*

## Why sap

Most terminal music players make you choose between playback and library management. Some are good at playing files but offer little in the way of a library. Others manage collections well but are complicated to use and often need separate plugins or player daemons.

sap tries to bring everything together in one unified application:

- **Quick to use.** Most actions take one or two keystrokes, and the same keys work consistently across views.
- **Easy on the eyes.** Real album art on kitty, sixel, and iTerm2 terminals, neatly formatted metadata, and twelve built-in themes. Terminals without graphics support get colored block art instead.
- **Library only when you need it.** Run `sap ~/Music/Rush` to play a folder in a compact player below your prompt. Press `Ctrl-F` to open the full library without interrupting playback.
- **Safe with your music.** sap never deletes files, and scanning never modifies them. Queue edits can be undone, and overwriting a playlist always requires confirmation.
- **Responsive, even with large libraries.** The interface never waits on disk operations, decoding, or image loading. Libraries are scanned in the background, with progress shown as it happens.

## Features

### Two display modes

**Inline mode** puts the player directly below your shell prompt. It comes in two sizes: a compact 4-line layout and an expanded 8-line layout (`Ctrl-P`). Launching sap with files, folders, or playlists opens it in this mode.

![The inline player, expanded](docs/inline_large.webp)

*The expanded inline player, shown below the command that launched it.*

![The inline player, compact](docs/inline_small.webp)

*The same track in the compact layout.*

**Full-screen mode** adds a library manager above the same player. It has five views: Library (`1`), Queue (`2`), Playlists (`3`), Sources (`4`), and Settings (`5`). A help bar along the bottom shows the available keys for the current view. Press `?` to open a searchable help overlay that can also run commands.

When you leave full-screen mode, sap restores the terminal to its previous state.

### The Library

- **Three panes:** artists, albums, and tracks, each with *All artists* and *All albums* entries. You can change how entries are displayed, from a single line to a three-line layout with artwork (`v`).
- **Album artists by default.** This keeps compilations and guest appearances from scattering an album across multiple artists. Press `t` to switch to every credited track artist instead.
- **A filter bar** for narrowing down the entire Library using simple expressions like `genre=blues`, `year>=1970`, or `artist=="Yes"`. You can save a filter as a *filter playlist*, which automatically reflects changes as your Library grows.
- **Quick-find** (`/`) to narrow down the current pane as you type, much like fzf.
- **Duplicate detection.** If you have the same album or tracks in different formats, sap shows the better-quality copy and keeps the others as hidden alternates.
- **Edition handling** keeps an original release and its remaster as separate albums. Tracks with multiple genres are matched against each genre individually.
- **Queue tracks from anywhere:** append (`a`), prepend (`A`), or play next (`i`). Press `c` to jump to the currently playing track.

### Album art

sap displays real images using the kitty, sixel, and iTerm2 graphics protocols, which it detects at startup. On terminals without graphics support, it uses its own block-art renderer instead.

Artist images are loaded from `artist.jpg` files, while album art comes from cover files or pictures embedded in the audio tracks.

![Block art in the Library](docs/library_medium_tokyo_blockart.webp)

*Block art on a terminal without graphics protocol support.*

### The Queue

The Queue can be sorted by artist, album, title, track number, year, or genre, or shuffled. Sorting is stable, with tie-breaking that keeps album tracks in order. If you've selected a block of tracks, sorting applies only to that selection.

You can move individual tracks or entire blocks, save the current queue as a playlist, and undo edits with `u`. That means you can clear or remove tracks without having to confirm each change.

If a track's file is missing, sap marks it and skips it during playback.

![The Queue with the dracula theme](docs/queue_dracula.webp)

*The Queue with the `dracula` theme, including total and remaining playback time.*

### Playlists and sources

- **M3U playlists:** sap reads `.m3u` and `.m3u8` files and writes extended M3U playlists in UTF-8, using relative paths so they keep working when you move your music folder. A preview pane lets you see what's in a playlist before loading it.
- **Filter playlists:** A `.flt` file contains Library filters, one per line. Loading it queues the tracks that match each filter at that point in time. Add a new seventies rock album later, and it will automatically appear in *Seventies Rock* the next time you load the playlist.
- **Sources** are the folders that make up your Library. You can add them using the built-in file picker, rescan individual sources or all of them, and open the Library filtered to a particular source.

### File info and tag fixes

Press `I` to inspect a track's file, much like you would with `mediainfo`. You'll see its format, audio properties, embedded cover art, and every tag it contains, including tags that the Library doesn't use.

![File info with the everforest-dark theme](docs/library_fileinfo_everforest.webp)

*File info for a track, using the `everforest-dark` theme.*

Press `e` to fix small tagging mistakes as you come across them: a misspelled artist name, a missing track total, or an album accidentally split into two because of a typo.

You can edit an individual track's tags, shared album tags, or an artist's name across the entire Library. sap writes the changes to the files and updates the Library to match.

Editing is limited to the tags the Library actually uses: title, artist, album artist, album, edition, track and disc numbers, year, and genre.

sap isn't intended to be a full-featured tag editor. Sorting tags, MusicBrainz IDs, ReplayGain, cover art, and everything else are left untouched for dedicated tools. Press `Ctrl-T` to run your preferred tagger on a track or album, then have sap read the files again.

### Themes and settings

sap comes with twelve built-in themes: `default` (uses your terminal's own colors), `mono`, `catppuccin-mocha`, `catppuccin-latte`, `dracula`, `everforest-dark`, `github-light`, `gruvbox-dark`, `nord`, `solarized-dark`, `solarized-light`, and `tokyo-night`.

You can also create your own themes as TOML files. Custom themes can extend a built-in theme and override just the colors you want to change. Press `Ctrl-L` to reload a theme while you're editing it.

The Settings view lets you change common options without leaving sap. Changes take effect immediately, so you can see how they look before committing them. When you leave the view, sap writes the updated configuration while preserving existing comments.

![The Settings view with the everforest-dark theme](docs/settings_everforest.webp)

*The Settings view with the `everforest-dark` theme.*

You can make the interface as colorful or minimal as you like. For example, this Library uses one-line panes, full borders, and the `gruvbox-dark` theme:

![A minimal Library with the gruvbox-dark theme](docs/library_minimal_gruvbox.webp)

*One-line panes, full borders, the compact player, and the `gruvbox-dark` theme.*

There are plenty of other options too, including Unicode, ASCII, or Nerd Font icons, different progress-bar styles, artwork modes, mouse support, and key bindings. You can use the default keymap or a vim preset, with additional overrides.

### A layout for any terminal

sap adjusts its layout to fit the terminal's dimensions and font size. A larger font means fewer rows and columns in the same window, but the panes, artwork, and player adapt to make the best use of the available space.

![The Library with a large font](docs/library_full_tokyo_bigfont.webp)

*The same window as the first screenshot, but with a larger font.*

Below 60 columns, the Library switches to showing one pane at a time, with a breadcrumb to keep track of where you are. This keeps sap usable even in a narrow tmux split.

![The Library in a narrow window](docs/library_full_tokyo_responsive.webp)

*A narrow window showing only the focused pane, with a smaller player and help bar.*

### Playback

- **Audio formats:** MP3, AAC, ALAC, FLAC, Opus, Ogg Vorbis, WAV, and AIFF, including `.m4a` and `.m4b`.
- **Gapless playback** with AAC encoder delay trimming, so live albums and classical recordings play without unwanted gaps.
- **Audio output** through PipeWire, PulseAudio, or ALSA, with JACK available as a build option. sap plays tracks at their native sample rates when the output device supports them, and only resamples when necessary.
- **Software volume and mute** work with every output backend. ReplayGain is also supported, in either track or album mode, using the values stored in the files' tags.
- **MPRIS support** lets media keys, desktop widgets, and `playerctl` see and control playback.
- **Mouse support** in full-screen mode: click to focus and select, scroll through lists with the wheel, and click the progress bar to seek.

## Installation

sap runs on Linux, on x86_64 and aarch64.

### Release tarballs

Each [release](https://github.com/shumatech/sap/releases) has tarballs for x86_64 and aarch64 with a `.sha256` checksum. Each one holds the `sap` binary, completions for bash (`completions/sap.bash`), zsh (`completions/_sap`), and fish (`completions/sap.fish`), and the man page (`man/sap.1`):

```sh
sha256sum -c sap-0.1.0-x86_64-unknown-linux-gnu.tar.gz.sha256
tar -xzf sap-0.1.0-x86_64-unknown-linux-gnu.tar.gz
install -Dm755 sap-0.1.0-x86_64-unknown-linux-gnu/sap ~/.local/bin/sap
```

The binary is built on Ubuntu 24.04 (glibc 2.39) and needs ALSA (`libasound`) and PipeWire's client library (`libpipewire-0.3`).

### From source

You'll need:

- **Rust 1.97 or newer.** If you use rustup, `rust-toolchain.toml` automatically selects the pinned toolchain.
- **Build dependencies:** a C compiler, `clang` (for the PipeWire bindings), `cmake` (libopus is compiled in), `pkg-config`, and the ALSA and PipeWire development libraries. SQLite is compiled in, and PulseAudio and D-Bus require no additional libraries.

Then install straight from the repository:

```sh
cargo install --locked --git https://github.com/shumatech/sap sap
```

Or, from a clone:

```sh
cargo install --locked --path crates/sap
```

Either way, `sap` goes into your cargo install folder, `~/.cargo/bin` by default. sap isn't on crates.io.

To enable JACK output, install its development library and add the JACK feature:

```sh
cargo install --locked --path crates/sap --features sap-audio/jack
```

To generate the completions and man page from a clone, run `cargo run --release --features dist --example dist-assets -- DIR`, which writes them into `DIR/completions` and `DIR/man`.

### Terminal support

sap works in any modern terminal. For real album art, you'll need a terminal that supports a graphics protocol, such as kitty, WezTerm, Ghostty, foot, or iTerm2, or another terminal with sixel support.

If your terminal doesn't support graphics, sap uses block art instead. A Nerd Font is needed for the `nerd` icon set.

## Usage

```sh
sap                          # Restore the last session in full screen or inline
sap ~/Music/Rush             # Play a folder inline
sap intro.flac "Road Trip"   # Play a file, then the playlist named "Road Trip"
sap -s shuffle ~/Music/Blues # Play a folder shuffled
fd -e flac | sap -           # Play the paths piped in
```

Run `sap --help` to see all available options.

| Key | Action |
|---|---|
| `Space` | Play / pause |
| `.` / `,` | Next / previous track |
| `]` / `[` | Seek forward / back |
| `+` / `-` | Volume up / down |
| `Ctrl-F` | Switch between full screen and inline |
| `1`–`5` | Library, Queue, Playlists, Sources, Settings |
| `?` | Help: every key binding, searchable |
| `q` | Quit |

To get started with a Library, open Sources (`4`) and add a folder containing your music. On the first run, sap will offer to use your system's music folder.

### Files

| What | Where |
|---|---|
| Configuration and themes | `~/.config/sap/` |
| Library database | `~/.local/share/sap/` |
| Session state | `~/.local/state/sap/` |
| Thumbnails | `~/.cache/sap/` |

On the first run, sap creates `config.toml` with every available option and its default value.

## Development

### How sap was built

sap was planned before development began. Three documents in [`docs/`](docs/) guide the project:

- [`REQUIREMENTS.md`](docs/REQUIREMENTS.md): describes what sap does, including the changes and additions made during development and the reasoning behind them.
- [`DESIGN.md`](docs/DESIGN.md): covers the user experience in each view, the architecture, data model, choice of third-party crates, and testing approach.
- [`IMPLEMENTATION.md`](docs/IMPLEMENTATION.md): breaks the work into small steps and tracks progress in a table.

Each step is implemented alongside its tests, run through the full project gate, and reviewed before being committed as exactly one commit.

sap was developed using [Claude Code](https://claude.com/claude-code) as a pair programmer, following this process throughout.

### Architecture

The workspace is divided into crates, with their boundaries enforced by the compiler:

| Crate | Responsibility |
|---|---|
| `sap-core` | Pure domain logic: the model, play queue, filter language, M3U codec, text formatting |
| `sap-library` | SQLite storage, source scanning, tag reading and writing, duplicates, artwork |
| `sap-audio` | The playback engine: decoding, resampling, gain, output, gapless sequencing |
| `sap-ui` | Everything drawn: terminal session, widgets, themes, keymap, image protocols |
| `sap` | The binary: command line, config, the app's event loop, MPRIS, session persistence |

`unsafe` code is forbidden throughout the workspace.

### Checks

`cargo xtask` handles the project's development tasks, so you can run everything through cargo:

```sh
cargo xtask ci        # The gate: rustfmt, clippy, every test, headers, typos, cargo-deny
cargo xtask fuzz      # Fuzz the filter, M3U and tag parsers (nightly and cargo-fuzz)
cargo xtask profile   # Profile a performance workload into a flame graph
cargo xtask perf      # Compare instruction counts against a revision (valgrind)
cargo xtask help      # Everything else
```

The CI gate requires `cargo-nextest`, `cargo-deny`, and `typos`. If you're reviewing UI snapshot changes, you'll also need `cargo-insta`.

Testing is organized in layers:

- Unit and property-based tests (`proptest`) cover the core logic.
- Snapshot tests (`insta`) check the rendered UI.
- Scenario tests exercise the entire application in headless mode.
- Integration tests run against synthetic audio fixtures in `tests/fixtures/`.

Performance is tracked using count-based work budgets in the CI gate, such as cells drawn per frame, database statements, and allocations. This avoids relying on timing measurements that can vary significantly between machines.

## License

sap is released under the [MIT License](LICENSE).