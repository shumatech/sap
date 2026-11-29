// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The commented default config file, written on first run. A test checks that it spells out
//! every key with its default value.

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
# How album art is drawn: auto | kitty | sixel | iterm2 | blocks | ascii | off.
# auto picks the terminal's image protocol, then blocks on a true-color terminal, then ascii.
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
# Whether the inline player shows its help bar. Without it, toasts take the player's details line.
inline_help = true
# How every progress bar is drawn: dots | line | blocks | ascii.
progress_style = "dots"
# How panes are framed: full | minimal.
# minimal keeps borders only on dialogs and other floating windows, saving rows and columns.
borders = "full"

[player]
# The player panel at startup: last | compact | expanded. Ctrl-P toggles it; last starts as
# Ctrl-P left it, and compact or expanded starts that way every time.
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
# The library database. Empty means the platform data directory
# (~/.local/share/sap/library.db on Linux).
db_path = ""
# What Enter does in the Library: replace (the queue, as Enter on a playlist does) | append | next.
enter = "replace"
# Duplicate tracks: best shows only the best copy, all shows every copy.
duplicates = "best"
# What the Artists pane lists at startup: last | album (album artists) | track (track artists).
# t toggles it; last starts as t left it, and album or track starts that way every time.
artists = "last"
# Show every album's edition after its title, as in "Fear of the Dark (2015 Remaster)". Off,
# an edition shows only to tell apart an artist's albums with the same title.
show_editions = false
# Leading words skipped when sorting names that have no sort tag.
ignore_articles = ["The"]
# Image file names, without extension, taken as album covers and artist images.
cover_names = ["cover", "folder", "front", "album", "albumart"]
artist_images = ["artist"]
# Use art embedded in the files even when the folder has a cover image.
prefer_embedded_art = false
# The most disk space artwork thumbnails take (B, KB, MB, GB, KiB, MiB, GiB). The least
# recently shown are deleted first. 0 keeps none.
art_cache_size = "200 MB"
# Run by Ctrl-T on a track, with sh -c in its folder; empty means none. Also on each track of
# an album or artist when there's no album command. Its values are environment variables:
# $path, $filename, $dirname, $title, $artist, $album, $edition, $albumartist and $year; "$@" is
# the file.
track_command = ""
# Run by Ctrl-T once per folder of an album (or of each of an artist's), with sh -c in the
# folder; empty means none. "$@" is the folder's files, and its values are environment
# variables: $dirname, $album, $edition, $albumartist and $year.
album_command = ""

[playlists]
# The playlist directory. Empty means Playlists in your music folder (~/Music/Playlists), or
# ~/.local/share/sap/playlists without one.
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
