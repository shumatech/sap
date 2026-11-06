// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Terminal probing and the artwork protocol choice.

use std::io::{self, Write as _};
use std::os::fd::AsFd as _;
use std::time::{Duration, Instant};

use ratatui::crossterm::terminal;
use ratatui_image::FontSize;
use ratatui_image::picker::cap_parser::{Parser, QueryStdioOptions, Response};
use ratatui_image::picker::{Picker, ProtocolType};
use rustix::event::{PollFd, PollFlags, Timespec};

use crate::blocks::Symbols;

/// The startup budget for the terminal query (DESIGN.md §8.1).
pub(crate) const PROBE_TIMEOUT: Duration = Duration::from_millis(200);

/// How artwork is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, clap::ValueEnum)]
pub(crate) enum ArtMode {
    /// Whatever the probe found.
    Auto,
    Kitty,
    Sixel,
    Iterm2,
    /// ratatui-image's text fallback (chafa when built with the `chafa` feature).
    Halfblocks,
    /// sap's framed glyph placeholder, no image at all.
    Ascii,
    /// The spike's own text renderer with halves, quadrants and eighths.
    Blocks,
    /// The spike's own text renderer, adding sextants.
    Sextants,
}

impl ArtMode {
    /// The modes in the order of the number keys 0–7.
    pub(crate) const ALL: [Self; 8] = [
        Self::Auto,
        Self::Kitty,
        Self::Sixel,
        Self::Iterm2,
        Self::Halfblocks,
        Self::Ascii,
        Self::Blocks,
        Self::Sextants,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Kitty => "kitty",
            Self::Sixel => "sixel",
            Self::Iterm2 => "iterm2",
            Self::Halfblocks => halfblocks_label(),
            Self::Ascii => "ascii",
            Self::Blocks => "blocks",
            Self::Sextants => "sextants",
        }
    }

    /// Replaces `Auto` with the detected protocol.
    pub(crate) fn resolve(self, detected: ProtocolType) -> Self {
        match self {
            Self::Auto => Self::from_protocol(detected),
            other => other,
        }
    }

    /// The ratatui-image protocol, or `None` for the modes drawn by the spike itself (and the
    /// unresolved `Auto`).
    pub(crate) fn protocol(self) -> Option<ProtocolType> {
        match self {
            Self::Auto | Self::Ascii | Self::Blocks | Self::Sextants => None,
            Self::Kitty => Some(ProtocolType::Kitty),
            Self::Sixel => Some(ProtocolType::Sixel),
            Self::Iterm2 => Some(ProtocolType::Iterm2),
            Self::Halfblocks => Some(ProtocolType::Halfblocks),
        }
    }

    /// The symbols for the spike's own text renderer, if this mode uses it.
    pub(crate) fn symbols(self) -> Option<Symbols> {
        match self {
            Self::Blocks => Some(Symbols::Blocks),
            Self::Sextants => Some(Symbols::Sextants),
            _ => None,
        }
    }

    pub(crate) fn from_protocol(protocol: ProtocolType) -> Self {
        match protocol {
            ProtocolType::Kitty => Self::Kitty,
            ProtocolType::Sixel => Self::Sixel,
            ProtocolType::Iterm2 => Self::Iterm2,
            ProtocolType::Halfblocks => Self::Halfblocks,
        }
    }
}

/// What the text fallback is in this build.
pub(crate) fn halfblocks_label() -> &'static str {
    if cfg!(feature = "chafa") {
        "halfblocks (chafa)"
    } else {
        "halfblocks"
    }
}

/// The result of querying the terminal.
#[derive(Clone)]
pub(crate) struct Probe {
    pub(crate) picker: Picker,
    pub(crate) elapsed: Duration,
    pub(crate) outcome: String,
}

/// Which probe to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum ProbeKind {
    /// ratatui-image's `Picker::from_query_stdio_with_options`.
    Library,
    /// The same query and parser, read on this thread against a hard deadline.
    Owned,
}

/// Queries the terminal for its graphics protocol and cell size.
///
/// Must run before anything else reads stdin.
pub(crate) fn probe(kind: ProbeKind) -> Probe {
    match kind {
        ProbeKind::Library => probe_library(),
        ProbeKind::Owned => probe_owned(),
    }
}

/// ratatui-image's probe. Its reader thread outlives a timeout: it swallows the next input and
/// then restores the terminal mode it saw at the start, undoing raw mode.
fn probe_library() -> Probe {
    let options = QueryStdioOptions {
        timeout: PROBE_TIMEOUT,
        ..QueryStdioOptions::default()
    };
    let start = Instant::now();
    let result = Picker::from_query_stdio_with_options(options);
    let elapsed = start.elapsed();
    match result {
        Ok(picker) => Probe {
            outcome: if elapsed >= PROBE_TIMEOUT {
                "library: timed out".to_owned()
            } else {
                "library: answered".to_owned()
            },
            picker,
            elapsed,
        },
        Err(error) => Probe {
            picker: Picker::halfblocks(),
            elapsed,
            outcome: format!("library: failed: {error}"),
        },
    }
}

/// sap's own probe: ratatui-image's query and response parser, but read with `poll` against a
/// hard deadline on the calling thread, so nothing is left reading stdin afterwards.
fn probe_owned() -> Probe {
    let start = Instant::now();
    let result = query_owned(start + PROBE_TIMEOUT);
    let elapsed = start.elapsed();
    match result {
        Ok((picker, answered)) => Probe {
            picker,
            elapsed,
            outcome: if answered {
                "owned: answered".to_owned()
            } else {
                "owned: timed out".to_owned()
            },
        },
        Err(error) => Probe {
            picker: Picker::halfblocks(),
            elapsed,
            outcome: format!("owned: failed: {error}"),
        },
    }
}

fn query_owned(deadline: Instant) -> io::Result<(Picker, bool)> {
    let stdin = io::stdin();
    let fd = stdin.as_fd();
    if !rustix::termios::isatty(fd) {
        return Err(io::Error::other("stdin isn't a terminal"));
    }
    // The environment hints: tmux, and iTerm2-style terminals that can't be queried.
    #[expect(
        deprecated,
        reason = "the only public constructor that takes a cell size"
    )]
    let hints = Picker::from_fontsize(FontSize::new(10, 20));
    let tmux = hints.tmux_detected();
    let mut options = QueryStdioOptions::default();
    // Same exclusions as ratatui-image: WezTerm and Konsole get kitty and sixel wrong.
    if ["WEZTERM_EXECUTABLE", "KONSOLE_VERSION"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
    {
        options.blacklist_protocols = vec![ProtocolType::Kitty, ProtocolType::Sixel];
    }

    let was_raw = terminal::is_raw_mode_enabled()?;
    if !was_raw {
        terminal::enable_raw_mode()?;
    }
    let responses = read_responses(fd, &Parser::query(tmux, options), deadline);
    if !was_raw {
        terminal::disable_raw_mode()?;
    }
    let (responses, answered) = responses?;

    let mut protocol = None;
    let mut cell = None;
    for response in responses {
        match response {
            Response::Kitty => protocol = Some(ProtocolType::Kitty),
            Response::Sixel => {
                protocol.get_or_insert(ProtocolType::Sixel);
            }
            Response::CellSize(Some((width, height))) if width > 0 && height > 0 => {
                cell = Some(FontSize::new(width, height));
            }
            _ => {}
        }
    }
    let cell = cell.or_else(cell_from_window_size);
    let protocol = match cell {
        // Real images need the cell size to be laid out.
        None => ProtocolType::Halfblocks,
        Some(_) => protocol.unwrap_or(hints.protocol_type()),
    };
    #[expect(
        deprecated,
        reason = "the only public constructor that takes a cell size"
    )]
    let mut picker = Picker::from_fontsize(cell.unwrap_or(FontSize::new(10, 20)));
    picker.set_protocol_type(protocol);
    Ok((picker, answered))
}

/// Writes the query and collects responses until the status report or the deadline.
fn read_responses(
    fd: std::os::fd::BorrowedFd<'_>,
    query: &str,
    deadline: Instant,
) -> io::Result<(Vec<Response>, bool)> {
    let mut stdout = io::stdout();
    stdout.write_all(query.as_bytes())?;
    stdout.flush()?;
    let mut parser = Parser::new();
    let mut responses = Vec::new();
    let mut buffer = [0_u8; 256];
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok((responses, false));
        }
        let timeout = Timespec {
            tv_sec: remaining.as_secs().try_into().unwrap_or(i64::MAX),
            tv_nsec: remaining.subsec_nanos().into(),
        };
        let mut fds = [PollFd::new(&fd, PollFlags::IN)];
        if rustix::event::poll(&mut fds, Some(&timeout))? == 0 {
            continue;
        }
        let count = rustix::io::read(fd, &mut buffer)?;
        if count == 0 {
            return Ok((responses, false));
        }
        for &byte in &buffer[..count] {
            for response in parser.push(char::from(byte)) {
                if response == Response::Status {
                    return Ok((responses, true));
                }
                responses.push(response);
            }
        }
    }
}

/// The cell size from the terminal's pixel size, when it reports one.
fn cell_from_window_size() -> Option<FontSize> {
    let size = terminal::window_size().ok()?;
    if size.width == 0 || size.height == 0 || size.columns == 0 || size.rows == 0 {
        return None;
    }
    Some(FontSize::new(
        size.width / size.columns,
        size.height / size.rows,
    ))
}

impl Probe {
    /// A probe result for tests, with the default 10×20 cell size.
    #[cfg(test)]
    pub(crate) fn fixed() -> Self {
        Self {
            picker: Picker::halfblocks(),
            elapsed: Duration::ZERO,
            outcome: "not probed".to_owned(),
        }
    }

    pub(crate) fn font(&self) -> FontSize {
        self.picker.font_size()
    }

    /// One line for the status bar.
    pub(crate) fn summary(&self) -> String {
        let font = self.font();
        format!(
            "probe {} ms {} · {} · cell {}×{}{}",
            self.elapsed.as_millis(),
            self.outcome,
            ArtMode::from_protocol(self.picker.protocol_type()).label(),
            font.width,
            font.height,
            if self.picker.tmux_detected() {
                " · tmux"
            } else {
                ""
            },
        )
    }

    /// Everything the probe found, plus the environment hints, for `--probe`.
    pub(crate) fn report(&self) -> Vec<String> {
        let font = self.font();
        let mut lines = vec![
            format!(
                "query:        {} in {} ms (timeout {} ms)",
                self.outcome,
                self.elapsed.as_millis(),
                PROBE_TIMEOUT.as_millis()
            ),
            format!(
                "protocol:     {}",
                ArtMode::from_protocol(self.picker.protocol_type()).label()
            ),
            format!("cell size:    {}×{} px", font.width, font.height),
            format!("tmux:         {}", self.picker.tmux_detected()),
            format!("capabilities: {:?}", self.picker.capabilities()),
        ];
        for variable in [
            "TERM",
            "TERM_PROGRAM",
            "COLORTERM",
            "TMUX",
            "ZELLIJ",
            "KITTY_WINDOW_ID",
            "WEZTERM_EXECUTABLE",
            "KONSOLE_VERSION",
        ] {
            if let Ok(value) = std::env::var(variable) {
                lines.push(format!("{variable:<14}{value}"));
            }
        }
        lines
    }
}

/// How many columns make a square of `rows` rows with this cell size.
pub(crate) fn art_cols(rows: u16, font: FontSize) -> u16 {
    let width = u32::from(font.width.max(1));
    let height = u32::from(rows) * u32::from(font.height.max(1));
    let cols = (height + width / 2) / width;
    u16::try_from(cols.max(1)).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artwork_is_square_in_pixels() {
        assert_eq!(art_cols(4, FontSize::new(10, 20)), 8);
        assert_eq!(art_cols(8, FontSize::new(10, 20)), 16);
        assert_eq!(art_cols(3, FontSize::new(10, 20)), 6);
        // Cells that aren't 1:2 round to the nearest column.
        assert_eq!(art_cols(4, FontSize::new(9, 19)), 8);
        assert_eq!(art_cols(4, FontSize::new(8, 20)), 10);
        assert_eq!(art_cols(1, FontSize::new(0, 0)), 1);
    }

    #[test]
    fn auto_resolves_to_the_detected_protocol() {
        assert_eq!(ArtMode::Auto.resolve(ProtocolType::Kitty), ArtMode::Kitty);
        assert_eq!(ArtMode::Ascii.resolve(ProtocolType::Kitty), ArtMode::Ascii);
        for mode in ArtMode::ALL {
            if let Some(protocol) = mode.protocol() {
                assert_eq!(ArtMode::from_protocol(protocol), mode);
            }
        }
    }
}
