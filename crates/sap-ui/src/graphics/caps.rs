// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! What the terminal can draw, and which way of drawing artwork to use.

use std::fmt;
use std::time::Duration;

use ratatui_image::picker::cap_parser::Response;

/// A terminal cell's size in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CellSize {
    /// Width in pixels.
    pub width: u16,
    /// Height in pixels.
    pub height: u16,
}

impl CellSize {
    /// The 1:2 cell assumed when the terminal doesn't report one (DESIGN.md §3.4).
    pub const ASSUMED: Self = Self {
        width: 10,
        height: 20,
    };

    /// A cell size, or `None` if either side is zero.
    #[must_use]
    pub fn new(width: u16, height: u16) -> Option<Self> {
        (width > 0 && height > 0).then_some(Self { width, height })
    }
}

/// Follows the terminal's cell size as its window reports it, to notice the font size changing
/// while sap runs (DESIGN.md §3.4). The terminal says it was resized, and the cell size may be
/// new with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CellWatch {
    last: Option<CellSize>,
}

impl CellWatch {
    /// A watch starting from the window's cell size at startup, if it reports one.
    #[must_use]
    pub const fn new(now: Option<CellSize>) -> Self {
        Self { last: now }
    }

    /// The window's cell size after a resize, `now`, when it isn't the one seen last. `None`
    /// when it's the same, or the window doesn't report one (the last one stands).
    pub fn changed(&mut self, now: Option<CellSize>) -> Option<CellSize> {
        let now = now?;
        if self.last == Some(now) {
            return None;
        }
        self.last = Some(now);
        Some(now)
    }
}

/// The width in columns of square artwork `rows` tall, at least one column.
#[must_use]
pub fn art_cols(rows: u16, cell: CellSize) -> u16 {
    let width = u32::from(cell.width).max(1);
    let pixels = u32::from(rows) * u32::from(cell.height);
    let cols = (pixels + width / 2) / width;
    u16::try_from(cols).unwrap_or(u16::MAX).max(1)
}

/// A terminal image protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImageProtocol {
    /// kitty's graphics protocol, with Unicode placeholders.
    Kitty,
    /// iTerm2's inline images.
    Iterm2,
    /// DEC sixel graphics.
    Sixel,
}

/// How artwork is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Artwork {
    /// Real images.
    Image(ImageProtocol),
    /// Block and sextant symbols in true color, drawn by sap.
    Blocks,
    /// A framed glyph placeholder.
    Ascii,
}

/// The `ui.artwork` setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ArtworkSetting {
    /// The best the terminal supports.
    #[default]
    Auto,
    /// kitty images, whatever the terminal reports.
    Kitty,
    /// Sixel images, whatever the terminal reports.
    Sixel,
    /// iTerm2 images, whatever the terminal reports.
    Iterm2,
    /// Block and sextant symbols.
    Blocks,
    /// The glyph placeholder.
    Ascii,
    /// No artwork column at all.
    Off,
}

impl ArtworkSetting {
    /// How to draw artwork on a terminal with `caps`, or `None` for no artwork.
    ///
    /// `Auto` picks the terminal's image protocol, then blocks on a true-color terminal, then
    /// ASCII. A forced protocol is used as is: on a terminal without it, the art is broken.
    #[must_use]
    pub fn resolve(self, caps: &GraphicsCaps) -> Option<Artwork> {
        Some(match self {
            Self::Auto => match caps.image {
                Some(protocol) => Artwork::Image(protocol),
                None if caps.true_color => Artwork::Blocks,
                None => Artwork::Ascii,
            },
            Self::Kitty => Artwork::Image(ImageProtocol::Kitty),
            Self::Sixel => Artwork::Image(ImageProtocol::Sixel),
            Self::Iterm2 => Artwork::Image(ImageProtocol::Iterm2),
            Self::Blocks => Artwork::Blocks,
            Self::Ascii => Artwork::Ascii,
            Self::Off => return None,
        })
    }
}

/// How the terminal query went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeOutcome {
    /// The terminal answered everything.
    Answered,
    /// The deadline passed first. Whatever had arrived was still used.
    TimedOut,
    /// Input ended before the answers did.
    InputClosed,
    /// The terminal wasn't queried, for the reason given.
    Skipped(&'static str),
    /// The query couldn't be made.
    Failed(String),
}

impl fmt::Display for ProbeOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Answered => f.write_str("answered"),
            Self::TimedOut => f.write_str("timed out"),
            Self::InputClosed => f.write_str("input closed"),
            Self::Skipped(reason) => write!(f, "skipped ({reason})"),
            Self::Failed(error) => write!(f, "failed ({error})"),
        }
    }
}

/// What the terminal can draw, from the environment and the terminal query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphicsCaps {
    /// The best image protocol, if the terminal has one and reported its cell size.
    pub image: Option<ImageProtocol>,
    /// The measured cell size.
    pub cell: Option<CellSize>,
    /// Whether sap is running inside tmux, so image escapes need passthrough wrapping.
    pub tmux: bool,
    /// Whether the terminal shows 24-bit color.
    pub true_color: bool,
    /// Whether the terminal answered the kitty keyboard protocol query, so its enhancement flags
    /// can be pushed. Not graphics, but asked in the same exchange.
    pub keyboard: bool,
    /// How the query went.
    pub outcome: ProbeOutcome,
    /// How long the query took.
    pub elapsed: Duration,
}

impl GraphicsCaps {
    /// The measured cell size, or the assumed 1:2 cell.
    #[must_use]
    pub fn cell_or_assumed(&self) -> CellSize {
        self.cell.unwrap_or(CellSize::ASSUMED)
    }

    /// One line for the log: `kitty · cell 8×18 · tmux · answered in 13 ms`.
    #[must_use]
    pub fn summary(&self) -> String {
        let protocol = match self.image {
            Some(ImageProtocol::Kitty) => "kitty",
            Some(ImageProtocol::Iterm2) => "iTerm2",
            Some(ImageProtocol::Sixel) => "sixel",
            None if self.true_color => "no images, true color",
            None => "no images",
        };
        let cell = self.cell.map_or_else(
            || "cell unknown".to_owned(),
            |cell| format!("cell {}×{}", cell.width, cell.height),
        );
        let tmux = if self.tmux { " · tmux" } else { "" };
        let keyboard = if self.keyboard {
            " · kitty keyboard"
        } else {
            ""
        };
        format!(
            "{protocol} · {cell}{tmux}{keyboard} · {} in {} ms",
            self.outcome,
            self.elapsed.as_millis()
        )
    }
}

/// `TERM_PROGRAM` values of terminals with iTerm2 images, as ratatui-image lists them.
const ITERM2_PROGRAMS: [&str; 9] = [
    "iTerm",
    "WezTerm",
    "mintty",
    "vscode",
    "Tabby",
    "Hyper",
    "rio",
    "Bobcat",
    "WarpTerminal",
];

/// What the environment says, before any query.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent environment flags"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Hints {
    pub(crate) tmux: bool,
    /// WezTerm and Konsole answer the kitty and sixel queries but draw them wrong.
    pub(crate) skip_kitty_and_sixel: bool,
    pub(crate) iterm2: bool,
    pub(crate) true_color: bool,
    /// Terminals that shouldn't be sent escape sequences they may print.
    pub(crate) skip_query: Option<&'static str>,
}

impl Hints {
    /// Reads the hints through `var`, which returns an environment variable's value.
    pub(crate) fn from_env(var: impl Fn(&str) -> Option<String>) -> Self {
        let set = |name: &str| var(name).is_some_and(|value| !value.is_empty());
        let term = var("TERM").unwrap_or_default();
        let program = var("TERM_PROGRAM").unwrap_or_default();
        let tmux = term.starts_with("tmux") || program == "tmux";
        let iterm2 = ITERM2_PROGRAMS.iter().any(|name| program.contains(name))
            || var("LC_TERMINAL").is_some_and(|terminal| terminal.contains("iTerm"))
            // Inside tmux, the outer terminal only shows in variables tmux passes through.
            || (tmux && (set("ITERM_SESSION_ID") || set("WEZTERM_EXECUTABLE")));
        let colorterm = var("COLORTERM").unwrap_or_default().to_ascii_lowercase();
        Self {
            tmux,
            skip_kitty_and_sixel: set("WEZTERM_EXECUTABLE") || set("KONSOLE_VERSION"),
            iterm2,
            true_color: colorterm == "truecolor"
                || colorterm == "24bit"
                || term.ends_with("-direct"),
            skip_query: match term.as_str() {
                "linux" => Some("Linux console"),
                "dumb" => Some("dumb terminal"),
                _ => None,
            },
        }
    }
}

/// Combines the hints, the terminal's replies and the window-size fallback for the cell size.
pub(crate) fn interpret(
    hints: Hints,
    responses: &[Response],
    window_cell: Option<CellSize>,
    outcome: ProbeOutcome,
    elapsed: Duration,
) -> GraphicsCaps {
    let kitty = responses.contains(&Response::Kitty);
    let sixel = responses.contains(&Response::Sixel);
    let cell = responses
        .iter()
        .find_map(|response| match response {
            Response::CellSize(Some((width, height))) => CellSize::new(*width, *height),
            _ => None,
        })
        .or(window_cell);
    // Images are laid out in pixels, so they need the cell size. The order is DESIGN.md §3.4's.
    let image = cell.and(if kitty {
        Some(ImageProtocol::Kitty)
    } else if hints.iterm2 {
        Some(ImageProtocol::Iterm2)
    } else if sixel {
        Some(ImageProtocol::Sixel)
    } else {
        None
    });
    GraphicsCaps {
        image,
        cell,
        tmux: hints.tmux,
        // A terminal with images shows true color too.
        true_color: hints.true_color || image.is_some(),
        keyboard: false,
        outcome,
        elapsed,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn hints(vars: &[(&str, &str)]) -> Hints {
        let vars: HashMap<String, String> = vars
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        Hints::from_env(|name| vars.get(name).cloned())
    }

    fn caps(hints: Hints, responses: &[Response], window: Option<CellSize>) -> GraphicsCaps {
        interpret(
            hints,
            responses,
            window,
            ProbeOutcome::Answered,
            Duration::ZERO,
        )
    }

    const CELL: Response = Response::CellSize(Some((8, 18)));

    #[test]
    fn a_cell_watch_reports_only_a_new_cell_size() {
        let cell = |width, height| CellSize::new(width, height);
        let mut watch = CellWatch::new(cell(8, 16));
        assert_eq!(watch.changed(cell(8, 16)), None, "the same");
        assert_eq!(watch.changed(None), None, "unknown: the last one stands");
        assert_eq!(watch.changed(cell(10, 20)), cell(10, 20));
        assert_eq!(watch.changed(cell(10, 20)), None);
        assert_eq!(watch.changed(cell(8, 16)), cell(8, 16), "and back");

        let mut unknown = CellWatch::new(None);
        assert_eq!(
            unknown.changed(cell(9, 18)),
            cell(9, 18),
            "the first one seen"
        );
    }

    #[test]
    fn square_art() {
        assert_eq!(art_cols(4, CellSize::ASSUMED), 8);
        assert_eq!(art_cols(8, CellSize::ASSUMED), 16);
        assert_eq!(art_cols(3, CellSize::ASSUMED), 6);
        // Cells that aren't 1:2 round to the nearest column.
        assert_eq!(
            art_cols(
                4,
                CellSize {
                    width: 8,
                    height: 18
                }
            ),
            9
        );
        assert_eq!(
            art_cols(
                4,
                CellSize {
                    width: 8,
                    height: 17
                }
            ),
            9
        );
        assert_eq!(
            art_cols(
                8,
                CellSize {
                    width: 8,
                    height: 17
                }
            ),
            17
        );
        assert_eq!(
            art_cols(
                4,
                CellSize {
                    width: 9,
                    height: 19
                }
            ),
            8
        );
        assert_eq!(art_cols(0, CellSize::ASSUMED), 1);
        assert_eq!(CellSize::new(0, 20), None);
    }

    #[test]
    fn hints_from_the_environment() {
        let kitty = hints(&[("TERM", "xterm-kitty"), ("COLORTERM", "truecolor")]);
        assert_eq!(
            kitty,
            Hints {
                true_color: true,
                ..Hints::default()
            }
        );
        let wezterm = hints(&[
            ("TERM_PROGRAM", "WezTerm"),
            ("WEZTERM_EXECUTABLE", "/usr/bin/wezterm-gui"),
        ]);
        assert!(wezterm.iterm2 && wezterm.skip_kitty_and_sixel && !wezterm.tmux);
        let tmux_in_wezterm = hints(&[
            ("TERM", "tmux-256color"),
            ("TERM_PROGRAM", "tmux"),
            ("WEZTERM_EXECUTABLE", "/usr/bin/wezterm-gui"),
        ]);
        assert!(tmux_in_wezterm.tmux && tmux_in_wezterm.iterm2);
        assert!(hints(&[("LC_TERMINAL", "iTerm2")]).iterm2);
        assert!(hints(&[("KONSOLE_VERSION", "250800")]).skip_kitty_and_sixel);
        assert!(!hints(&[("KONSOLE_VERSION", "")]).skip_kitty_and_sixel);
        assert!(hints(&[("TERM", "xterm-direct")]).true_color);
        assert!(hints(&[("COLORTERM", "24BIT")]).true_color);
        assert_eq!(
            hints(&[("TERM", "linux")]).skip_query,
            Some("Linux console")
        );
        assert_eq!(hints(&[("TERM", "dumb")]).skip_query, Some("dumb terminal"));
        assert_eq!(hints(&[]), Hints::default());
    }

    #[test]
    fn protocols_in_order() {
        let both = [Response::Kitty, Response::Sixel, CELL];
        assert_eq!(
            caps(Hints::default(), &both, None).image,
            Some(ImageProtocol::Kitty)
        );
        let iterm2 = Hints {
            iterm2: true,
            ..Hints::default()
        };
        assert_eq!(
            caps(iterm2, &[Response::Sixel, CELL], None).image,
            Some(ImageProtocol::Iterm2)
        );
        assert_eq!(
            caps(Hints::default(), &[Response::Sixel, CELL], None).image,
            Some(ImageProtocol::Sixel)
        );
        let plain = caps(Hints::default(), &[CELL], None);
        assert_eq!((plain.image, plain.true_color), (None, false));
    }

    #[test]
    fn images_need_a_cell_size() {
        let unknown = caps(Hints::default(), &[Response::Kitty], None);
        assert_eq!((unknown.image, unknown.cell), (None, None));
        assert_eq!(unknown.cell_or_assumed(), CellSize::ASSUMED);
        let window = CellSize::new(9, 19);
        let fallback = caps(Hints::default(), &[Response::Kitty], window);
        assert_eq!(
            (fallback.image, fallback.cell),
            (Some(ImageProtocol::Kitty), window)
        );
        // A reported size of zero isn't a size.
        let zero = caps(
            Hints::default(),
            &[Response::Kitty, Response::CellSize(Some((0, 0)))],
            None,
        );
        assert_eq!(zero.image, None);
        assert_eq!(
            caps(Hints::default(), &[CELL], window).cell,
            CellSize::new(8, 18)
        );
    }

    #[test]
    fn images_imply_true_color() {
        let kitty = caps(Hints::default(), &[Response::Kitty, CELL], None);
        assert!(kitty.true_color);
    }

    #[test]
    fn settings_resolve_against_the_caps() {
        let kitty = caps(Hints::default(), &[Response::Kitty, CELL], None);
        let true_color = caps(
            Hints {
                true_color: true,
                ..Hints::default()
            },
            &[],
            None,
        );
        let plain = caps(Hints::default(), &[], None);
        let auto = ArtworkSetting::Auto;
        assert_eq!(
            auto.resolve(&kitty),
            Some(Artwork::Image(ImageProtocol::Kitty))
        );
        assert_eq!(auto.resolve(&true_color), Some(Artwork::Blocks));
        assert_eq!(auto.resolve(&plain), Some(Artwork::Ascii));
        for caps in [&kitty, &true_color, &plain] {
            assert_eq!(
                ArtworkSetting::Sixel.resolve(caps),
                Some(Artwork::Image(ImageProtocol::Sixel))
            );
            assert_eq!(
                ArtworkSetting::Kitty.resolve(caps),
                Some(Artwork::Image(ImageProtocol::Kitty))
            );
            assert_eq!(
                ArtworkSetting::Iterm2.resolve(caps),
                Some(Artwork::Image(ImageProtocol::Iterm2))
            );
            assert_eq!(ArtworkSetting::Blocks.resolve(caps), Some(Artwork::Blocks));
            assert_eq!(ArtworkSetting::Ascii.resolve(caps), Some(Artwork::Ascii));
            assert_eq!(ArtworkSetting::Off.resolve(caps), None);
        }
        assert_eq!(ArtworkSetting::default(), ArtworkSetting::Auto);
    }

    #[test]
    fn summaries() {
        let mut kitty = caps(
            Hints {
                tmux: true,
                ..Hints::default()
            },
            &[Response::Kitty, CELL],
            None,
        );
        kitty.elapsed = Duration::from_millis(13);
        assert_eq!(
            kitty.summary(),
            "kitty · cell 8×18 · tmux · answered in 13 ms"
        );
        kitty.keyboard = true;
        assert_eq!(
            kitty.summary(),
            "kitty · cell 8×18 · tmux · kitty keyboard · answered in 13 ms"
        );
        let skipped = interpret(
            Hints::default(),
            &[],
            None,
            ProbeOutcome::Skipped("Linux console"),
            Duration::ZERO,
        );
        assert_eq!(
            skipped.summary(),
            "no images · cell unknown · skipped (Linux console) in 0 ms"
        );
        assert_eq!(
            ProbeOutcome::Failed("no tty".to_owned()).to_string(),
            "failed (no tty)"
        );
    }
}
