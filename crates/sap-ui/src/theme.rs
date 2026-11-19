// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Themes (DESIGN.md §3.14): a palette of named colors and a style for each semantic element,
//! loaded from TOML.
//!
//! A theme is found by name: a file in the themes directory (`~/.config/sap/themes/<name>.toml`)
//! first, then the built-ins compiled in from `assets/themes`. A theme can `extends` another, to
//! change only a few keys:
//!
//! - Palette entries override the parent's by name, so the parent's styles that use `accent`
//!   take the new `accent`.
//! - A style replaces the parent's style for that key entirely.
//!
//! A user theme that `extends` its own name gets the built-in of that name. Unknown keys, style
//! names and colors are warnings, not errors: a palette entry that isn't a color is dropped (the
//! parent's stays), and so is a style's color. A style a theme doesn't set is plain.
//!
//! `NO_COLOR` forces the `mono` theme ([`no_color`], [`Theme::choose`]).

mod icons;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use ratatui::style::{Color, Modifier, Style};
use serde::Deserialize;

pub use icons::{IconSet, Icons};

/// Defines [`StyleKey`] with each key's name in theme files.
macro_rules! style_keys {
    ($($(#[$doc:meta])* $variant:ident = $name:literal,)*) => {
        /// A semantic element that a theme styles, named in theme files as `"player.title"`.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum StyleKey {
            $($(#[$doc])* $variant,)*
        }

        impl StyleKey {
            /// Every key, in order.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)*];

            /// The key's name in theme files.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }

            /// The key with this name.
            #[must_use]
            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

style_keys! {
    /// Ordinary text, under everything else.
    Text = "text",
    /// Hints, counts and other quiet text.
    TextDim = "text.dim",
    /// Error messages, such as a filter that doesn't parse.
    TextError = "text.error",
    /// The current tab.
    TabActive = "tab.active",
    /// The other tabs.
    TabInactive = "tab.inactive",
    /// The tab bar's status area (scan progress).
    TabStatus = "tab.status",
    /// The tab bar's and the help bar's rows, in full screen: laid under what's drawn there.
    Bar = "bar",
    /// An unfocused pane's border.
    Border = "border",
    /// The focused pane's border.
    BorderFocused = "border.focused",
    /// A pane's title and the counts in its border.
    PaneTitle = "pane.title",
    /// Quick-find's query in a pane's border, so a narrowed list stands out.
    PaneQuery = "pane.query",
    /// The second and third lines of list entries.
    ListSecondary = "list.secondary",
    /// The selected row in the focused pane.
    ListSelected = "list.selected",
    /// The selected row in an unfocused pane.
    ListSelectedBlur = "list.selected.blur",
    /// The entry that's playing.
    ListPlaying = "list.playing",
    /// Rows marked for a multi-row action (queue selection).
    ListMarked = "list.marked",
    /// The `▌` and `▸` marks in a list's gutter.
    ListGutter = "list.gutter",
    /// Quick-find matches.
    ListMatch = "list.match",
    /// The filter bar's prompt while the panes have focus.
    FilterPrompt = "filter.prompt",
    /// The filter bar's prompt while it has focus.
    FilterPromptFocused = "filter.prompt.focused",
    /// The player's rows, in full screen: laid under what's drawn there.
    PlayerPanel = "player.panel",
    /// The player's title.
    PlayerTitle = "player.title",
    /// The player's artist.
    PlayerArtist = "player.artist",
    /// The player's album.
    PlayerAlbum = "player.album",
    /// The player's field labels (`Year`, `Format`).
    PlayerLabel = "player.label",
    /// The player's status column (play state, position, repeat, volume).
    PlayerStatus = "player.status",
    /// The played part of a progress bar.
    ProgressFilled = "progress.filled",
    /// The rest of a progress bar.
    ProgressEmpty = "progress.empty",
    /// The player's position knob.
    ProgressKnob = "progress.knob",
    /// The knob while paused.
    ProgressKnobPaused = "progress.knob.paused",
    /// A key in the help bar.
    HelpKey = "help.key",
    /// What a key in the help bar does.
    HelpText = "help.text",
    /// A toast message.
    Toast = "toast",
    /// A toast reporting an error.
    ToastError = "toast.error",
    /// An overlay's border (help, menus, dialogs).
    OverlayBorder = "overlay.border",
    /// An overlay's title.
    OverlayTitle = "overlay.title",
    /// A group's heading in a list: a disc in the Tracks pane.
    ListHeading = "list.heading",
    /// A group's heading in Settings.
    SettingsGroup = "settings.group",
    /// A setting's value.
    SettingsValue = "settings.value",
    /// The sample beside a setting's value.
    SettingsSample = "settings.sample",
}

/// The built-in themes, by name, with their TOML: the plain two, then the colored ones by name.
const BUILTINS: [(&str, &str); 12] = [
    ("default", include_str!("../assets/themes/default.toml")),
    ("mono", include_str!("../assets/themes/mono.toml")),
    (
        "catppuccin-latte",
        include_str!("../assets/themes/catppuccin-latte.toml"),
    ),
    (
        "catppuccin-mocha",
        include_str!("../assets/themes/catppuccin-mocha.toml"),
    ),
    ("dracula", include_str!("../assets/themes/dracula.toml")),
    (
        "everforest-dark",
        include_str!("../assets/themes/everforest-dark.toml"),
    ),
    (
        "github-light",
        include_str!("../assets/themes/github-light.toml"),
    ),
    (
        "gruvbox-dark",
        include_str!("../assets/themes/gruvbox-dark.toml"),
    ),
    ("nord", include_str!("../assets/themes/nord.toml")),
    (
        "solarized-dark",
        include_str!("../assets/themes/solarized-dark.toml"),
    ),
    (
        "solarized-light",
        include_str!("../assets/themes/solarized-light.toml"),
    ),
    (
        "tokyo-night",
        include_str!("../assets/themes/tokyo-night.toml"),
    ),
];

/// The names of the built-in themes.
pub fn builtin_names() -> impl Iterator<Item = &'static str> {
    BUILTINS.iter().map(|(name, _)| *name)
}

/// Whether `NO_COLOR` asks for no color: set and not empty (<https://no-color.org>).
#[must_use]
pub fn no_color(value: Option<&OsStr>) -> bool {
    value.is_some_and(|value| !value.is_empty())
}

/// Why a theme couldn't be loaded.
#[derive(Debug, thiserror::Error)]
pub enum ThemeError {
    /// No file in the themes directory and no built-in has this name.
    #[error("no theme named \"{0}\"")]
    NotFound(String),
    /// Themes extend each other in a loop.
    #[error("themes extend each other in a loop: {}", .0.join(" → "))]
    Cycle(Vec<String>),
    /// A theme file couldn't be read.
    #[error("can't read {}: {source}", path.display())]
    Read {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// A theme isn't valid TOML, or a key has the wrong type.
    #[error("in {origin}: {source}")]
    Parse {
        /// The file, or the built-in's name.
        origin: String,
        /// Why.
        source: Box<toml::de::Error>,
    },
}

/// A loaded theme, with what was wrong with it.
#[derive(Debug, Clone)]
pub struct Loaded {
    /// The theme.
    pub theme: Theme,
    /// Unknown keys, style names and colors, which were ignored.
    pub warnings: Vec<String>,
}

/// Styles for every [`StyleKey`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    name: String,
    /// Indexed by `StyleKey as usize`.
    styles: Vec<Style>,
}

impl Default for Theme {
    /// The `default` built-in.
    fn default() -> Self {
        Self::builtin("default").unwrap_or_else(|| Self::plain("default"))
    }
}

impl Theme {
    /// A theme with no styles at all.
    fn plain(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            styles: vec![Style::new(); StyleKey::ALL.len()],
        }
    }

    /// The built-in theme `name`.
    #[must_use]
    pub fn builtin(name: &str) -> Option<Self> {
        let chain = resolve(name, None, &mut Vec::new()).ok()?;
        Some(build(name, &chain, &mut Vec::new()))
    }

    /// The theme `name`: `themes_dir/<name>.toml`, else the built-in.
    ///
    /// # Errors
    ///
    /// When there's no such theme, a file can't be read or parsed, or themes extend each other
    /// in a loop.
    pub fn load(name: &str, themes_dir: &Path) -> Result<Loaded, ThemeError> {
        let mut warnings = Vec::new();
        let chain = resolve(name, Some(themes_dir), &mut warnings)?;
        let theme = build(name, &chain, &mut warnings);
        Ok(Loaded { theme, warnings })
    }

    /// The theme to use: `mono` when `no_color` (from [`no_color`]), else [`Theme::load`].
    ///
    /// # Errors
    ///
    /// As [`Theme::load`].
    pub fn choose(name: &str, themes_dir: &Path, no_color: bool) -> Result<Loaded, ThemeError> {
        if no_color {
            return Ok(Loaded {
                theme: Self::builtin("mono").unwrap_or_else(|| Self::plain("mono")),
                warnings: Vec::new(),
            });
        }
        Self::load(name, themes_dir)
    }

    /// The theme's name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The style for `key`.
    #[must_use]
    pub fn style(&self, key: StyleKey) -> Style {
        self.styles[key as usize]
    }

    /// Whether any style sets a color. Without color, artwork falls back to the ASCII
    /// placeholder (DESIGN.md §3.4).
    #[must_use]
    pub fn uses_color(&self) -> bool {
        let colored = |color: Option<Color>| color.is_some_and(|color| color != Color::Reset);
        self.styles
            .iter()
            .any(|style| colored(style.fg) || colored(style.bg))
    }
}

/// A theme file as written.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ThemeFile {
    /// Informational; the theme is known by its file name.
    name: Option<String>,
    extends: Option<String>,
    palette: BTreeMap<String, toml::Value>,
    styles: BTreeMap<String, StyleSpec>,
}

/// One style as written. Colors are palette names, hex (`#89b4fa`), 0–255 indexes or ANSI
/// names. `true` adds a modifier and `false` removes it from whatever the style is drawn over.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
struct StyleSpec {
    fg: Option<toml::Value>,
    bg: Option<toml::Value>,
    bold: Option<bool>,
    dim: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    reverse: Option<bool>,
    strikethrough: Option<bool>,
}

/// Where a theme came from, for messages and loop detection.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Origin {
    File(PathBuf),
    Builtin(&'static str),
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(path) => write!(f, "{}", path.display()),
            Self::Builtin(name) => write!(f, "built-in theme {name}"),
        }
    }
}

/// A parsed theme file.
struct Parsed {
    origin: Origin,
    file: ThemeFile,
}

/// Finds `name` and what it extends, parsing each. Returns the chain from the root ancestor to
/// `name` itself.
fn resolve(
    name: &str,
    themes_dir: Option<&Path>,
    warnings: &mut Vec<String>,
) -> Result<Vec<Parsed>, ThemeError> {
    let mut chain: Vec<Parsed> = Vec::new();
    let mut next = Some(name.to_owned());
    while let Some(name) = next.take() {
        let visited: Vec<&Origin> = chain.iter().map(|parsed| &parsed.origin).collect();
        let (origin, text) = find(&name, themes_dir, &visited)?;
        let file = parse(&origin, &text, warnings)?;
        next.clone_from(&file.extends);
        chain.push(Parsed { origin, file });
    }
    chain.reverse();
    Ok(chain)
}

/// The first theme called `name` that hasn't been visited: the file, then the built-in.
fn find(
    name: &str,
    themes_dir: Option<&Path>,
    visited: &[&Origin],
) -> Result<(Origin, String), ThemeError> {
    let mut skipped = false;
    let plain_name = !name.is_empty() && !name.contains(['/', '\\']) && name != "..";
    if let (Some(dir), true) = (themes_dir, plain_name) {
        let path = dir.join(format!("{name}.toml"));
        let origin = Origin::File(path.clone());
        if visited.contains(&&origin) {
            skipped = true;
        } else {
            match std::fs::read_to_string(&path) {
                Ok(text) => return Ok((origin, text)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(source) => return Err(ThemeError::Read { path, source }),
            }
        }
    }
    if let Some((builtin, text)) = BUILTINS.iter().find(|(builtin, _)| *builtin == name) {
        let origin = Origin::Builtin(builtin);
        if !visited.contains(&&origin) {
            return Ok((origin, (*text).to_owned()));
        }
        skipped = true;
    }
    if skipped {
        let mut names: Vec<String> = visited.iter().map(ToString::to_string).collect();
        names.push(name.to_owned());
        return Err(ThemeError::Cycle(names));
    }
    Err(ThemeError::NotFound(name.to_owned()))
}

/// Parses a theme file, noting the keys sap doesn't know.
fn parse(origin: &Origin, text: &str, warnings: &mut Vec<String>) -> Result<ThemeFile, ThemeError> {
    let error = |source| ThemeError::Parse {
        origin: origin.to_string(),
        source: Box::new(source),
    };
    let deserializer = toml::Deserializer::parse(text).map_err(error)?;
    let mut unknown = Vec::new();
    let mut file: ThemeFile =
        serde_ignored::deserialize(deserializer, |path| unknown.push(path.to_string()))
            .map_err(error)?;
    for key in unknown {
        warnings.push(format!("{origin}: unknown key `{key}`"));
    }
    file.palette.retain(|name, value| {
        let valid = literal_color(value).is_some();
        if !valid {
            warnings.push(format!(
                "{origin}: palette \"{name}\": unknown color {value}"
            ));
        }
        valid
    });
    for name in file.styles.keys() {
        if StyleKey::from_name(name).is_none() {
            warnings.push(format!("{origin}: unknown style \"{name}\""));
        }
    }
    Ok(file)
}

/// Merges the chain, root first, and resolves every style.
fn build(name: &str, chain: &[Parsed], warnings: &mut Vec<String>) -> Theme {
    let mut palette: BTreeMap<&str, &toml::Value> = BTreeMap::new();
    let mut specs: BTreeMap<StyleKey, (&Origin, &StyleSpec)> = BTreeMap::new();
    for parsed in chain {
        for (color, value) in &parsed.file.palette {
            palette.insert(color, value);
        }
        for (style, spec) in &parsed.file.styles {
            if let Some(key) = StyleKey::from_name(style) {
                specs.insert(key, (&parsed.origin, spec));
            }
        }
    }
    let mut theme = Theme::plain(name);
    for (key, (origin, spec)) in specs {
        let mut color = |value: &Option<toml::Value>| {
            let value = value.as_ref()?;
            let color = resolve_color(value, &palette);
            if color.is_none() {
                warnings.push(format!(
                    "{origin}: style \"{}\": unknown color {value}",
                    key.name()
                ));
            }
            color
        };
        let mut style = Style::new();
        if let Some(fg) = color(&spec.fg) {
            style = style.fg(fg);
        }
        if let Some(bg) = color(&spec.bg) {
            style = style.bg(bg);
        }
        for (set, modifier) in [
            (spec.bold, Modifier::BOLD),
            (spec.dim, Modifier::DIM),
            (spec.italic, Modifier::ITALIC),
            (spec.underline, Modifier::UNDERLINED),
            (spec.reverse, Modifier::REVERSED),
            (spec.strikethrough, Modifier::CROSSED_OUT),
        ] {
            style = match set {
                Some(true) => style.add_modifier(modifier),
                Some(false) => style.remove_modifier(modifier),
                None => style,
            };
        }
        theme.styles[key as usize] = style;
    }
    theme
}

/// A palette name, else a color written out. Palette entries are colors (checked on parsing),
/// not other palette names.
fn resolve_color(value: &toml::Value, palette: &BTreeMap<&str, &toml::Value>) -> Option<Color> {
    if let toml::Value::String(name) = value
        && let Some(named) = palette.get(name.as_str())
    {
        return literal_color(named);
    }
    literal_color(value)
}

/// `#rrggbb`, a 0–255 index (number or string), an ANSI name, or `default`.
fn literal_color(value: &toml::Value) -> Option<Color> {
    match value {
        toml::Value::Integer(index) => u8::try_from(*index).ok().map(Color::Indexed),
        toml::Value::String(text) => parse_color(text),
        _ => None,
    }
}

fn parse_color(text: &str) -> Option<Color> {
    if let Some(hex) = text.strip_prefix('#') {
        if hex.len() != 6 || !hex.is_ascii() {
            return None;
        }
        let channel = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).ok();
        return Some(Color::Rgb(channel(0)?, channel(2)?, channel(4)?));
    }
    if let Ok(index) = text.parse::<u8>() {
        return Some(Color::Indexed(index));
    }
    // ratatui's names differ from ANSI's: its `Gray` is ANSI white, and `White` is bright white.
    Some(match text {
        "default" => Color::Reset,
        "black" => Color::Black,
        "red" => Color::Red,
        "green" => Color::Green,
        "yellow" => Color::Yellow,
        "blue" => Color::Blue,
        "magenta" => Color::Magenta,
        "cyan" => Color::Cyan,
        "white" => Color::Gray,
        "bright-black" => Color::DarkGray,
        "bright-red" => Color::LightRed,
        "bright-green" => Color::LightGreen,
        "bright-yellow" => Color::LightYellow,
        "bright-blue" => Color::LightBlue,
        "bright-magenta" => Color::LightMagenta,
        "bright-cyan" => Color::LightCyan,
        "bright-white" => Color::White,
        _ => return None,
    })
}
