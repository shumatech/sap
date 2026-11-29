// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The commented default config file, written on first run. A test checks that it spells out
//! every key with its default value.
//!
//! A key's comment is also its help line in Settings, up to a bare `#` line: what comes after
//! that is only for the file.

/// The default `config.toml`.
pub const DEFAULT_FILE: &str = r#"# sap configuration
#
# Every key is optional: delete any you don't change, and sap uses its default. The values below
# are the defaults. Keys sap doesn't know are ignored with a warning.

[ui]
# The theme: a built-in name or a file in the themes directory, without ".toml".
theme = "default"
# The display mode at startup: last | fullscreen | inline.
start = "last"
# Album art: auto | kitty | sixel | iterm2 | blocks | ascii | off. auto picks the best your
# terminal can do.
#
# That's its image protocol if it has one, else blocks on a true-color terminal, else ascii.
artwork = "auto"
# The icon set: unicode | ascii | nerd (needs a Nerd Font).
icons = "unicode"
# The key binding preset: default | vim.
keymap = "default"
# Mouse support, in full screen only.
mouse = true
# The desktop's media controls (MPRIS on Linux), for the media keys and playerctl.
media_controls = true
# What inline mode leaves when sap exits: clear | keep.
inline_exit = "clear"
# Show the help bar in inline mode. When it's hidden, messages use the track details line.
inline_help = true
# The inline player's theme: same (the theme above) or a theme name.
inline_theme = "same"
# How every progress bar is drawn: dots | line | blocks | ascii.
progress_style = "dots"
# Pane borders: full | minimal. With minimal, only dialogs and popups get borders, which leaves
# more room.
borders = "full"

[player]
# The player panel at startup: last | compact | expanded. last remembers how you left it with
# Ctrl-P.
layout = "last"
# The time on the right of the progress bar: total | remaining.
time_right = "total"

[playback]
# The audio backend: auto | pipewire | pulseaudio | alsa | jack (or coreaudio / wasapi).
backend = "auto"
# The output device name, or "default".
device = "default"
# How far the seek keys move, such as "10s", "1m" or "1m 30s".
seek_small = "10s"
seek_large = "1m"
# Play tracks back to back with no gap.
gapless = true
# Apply ReplayGain: off | track | album.
replaygain = "off"
# Restore the last position at startup: paused | playing | none.
resume = "paused"

[library]
# Where the library database lives. Leave it empty for the default
# (~/.local/share/sap/library.db on Linux).
db_path = ""
# What Enter does in the Library: replace | append | next. replace swaps out the queue, like
# Enter on a playlist.
enter = "replace"
# Duplicate tracks: best | all. best shows only the best copy of each, all shows every copy.
duplicates = "best"
# What the Artists pane lists at startup: last | album | track artists. last remembers how you
# left it with t.
artists = "last"
# Always show an album's edition after its title, like "Fear of the Dark (2015 Remaster)".
#
# When it's off, an edition only shows to tell apart an artist's albums with the same title.
show_editions = false
# Leading words skipped when sorting names that have no sort tag.
ignore_articles = ["The"]
# Image file names, without extension, taken as album covers and artist images.
cover_names = ["cover", "folder", "front", "album", "albumart"]
artist_images = ["artist"]
# Use art embedded in the files even when the folder has a cover image.
prefer_embedded_art = false
# How much disk space cached artwork thumbnails can use, like "200 MB" or "1 GiB". 0 keeps none.
#
# Units are B, KB, MB, GB, KiB, MiB and GiB. When it's full, the least recently shown go first.
art_cache_size = "200 MB"
# A command Ctrl-T runs on a track, with sh -c in the track's folder. Leave it empty for none.
#
# The track's details are in environment variables: $path, $filename, $dirname, $title, $artist,
# $album, $edition, $albumartist and $year. "$@" is the file. On an album or artist, it runs for
# each track when there's no album command.
track_command = ""
# A command Ctrl-T runs once per album folder, with sh -c in that folder. Leave it empty for none.
#
# "$@" is the folder's files, and the album's details are in environment variables: $dirname,
# $album, $edition, $albumartist and $year. On an artist, it runs for each of their albums.
album_command = ""

[playlists]
# Where playlists live. Leave it empty for ~/Music/Playlists, or ~/.local/share/sap/playlists
# without a music folder.
dir = ""
# How saved playlists write track paths: relative (to the playlist) | absolute.
paths = "relative"
# Play the best copy when a playlist entry is a duplicate.
upgrade = true

[keys]
# Key binding overrides: action = key, or action = [keys]. For example:
# "queue.move_up" = ["alt-up", "K"]
# "global.next"   = [".", ">", "n"]
"#;
