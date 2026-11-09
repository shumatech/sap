// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Snapshot text for rendered buffers (DESIGN.md §7.3): the text, then a style map with a letter
//! per cell (`.` for no style), then what each letter means.

use std::fmt::Write as _;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::Widget;

/// Renders `widget` into a `width` × `height` buffer and describes it.
#[must_use]
pub fn render(widget: impl Widget, width: u16, height: u16) -> String {
    let mut buffer = Buffer::empty(Rect::new(0, 0, width, height));
    widget.render(buffer.area, &mut buffer);
    describe(&buffer)
}

/// The buffer's text, its style map and the legend.
#[must_use]
pub fn describe(buffer: &Buffer) -> String {
    let area = buffer.area;
    let mut styles: Vec<Style> = Vec::new();
    let mut text = String::new();
    let mut map = String::new();
    for y in area.top()..area.bottom() {
        text.push('│');
        map.push('│');
        let mut skip = 0;
        for x in area.left()..area.right() {
            let cell = &buffer[(x, y)];
            if skip > 0 {
                // The second column of a wide character.
                skip -= 1;
                map.push(' ');
                continue;
            }
            let symbol = cell.symbol();
            text.push_str(symbol);
            skip = sap_core::text::width(symbol).saturating_sub(1);
            let style = normalize(cell.style());
            if style == Style::new() {
                map.push('.');
                continue;
            }
            let index = styles
                .iter()
                .position(|&known| known == style)
                .unwrap_or_else(|| {
                    styles.push(style);
                    styles.len() - 1
                });
            map.push(letter(index));
        }
        text.push_str("│\n");
        map.push_str("│\n");
    }
    let mut out = text;
    out.push_str(&map);
    for (index, style) in styles.iter().enumerate() {
        let _ = writeln!(out, "{}: {}", letter(index), legend(*style));
    }
    out
}

/// The style with the terminal's default colors left out, so an unstyled cell has no style.
fn normalize(style: Style) -> Style {
    let set = |color: Option<Color>| color.filter(|&color| color != Color::Reset);
    Style {
        fg: set(style.fg),
        bg: set(style.bg),
        underline_color: set(style.underline_color),
        ..style
    }
}

fn letter(index: usize) -> char {
    let letters = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    char::from(letters[index % letters.len()])
}

fn legend(style: Style) -> String {
    let mut parts = Vec::new();
    if let Some(fg) = style.fg {
        parts.push(format!("fg {fg}"));
    }
    if let Some(bg) = style.bg {
        parts.push(format!("bg {bg}"));
    }
    for (modifier, name) in [
        (Modifier::BOLD, "bold"),
        (Modifier::DIM, "dim"),
        (Modifier::ITALIC, "italic"),
        (Modifier::UNDERLINED, "underlined"),
        (Modifier::REVERSED, "reversed"),
        (Modifier::CROSSED_OUT, "crossed out"),
    ] {
        if style.add_modifier.contains(modifier) {
            parts.push(name.to_owned());
        }
        if style.sub_modifier.contains(modifier) {
            parts.push(format!("not {name}"));
        }
    }
    if parts.is_empty() {
        "plain".to_owned()
    } else {
        parts.join(", ")
    }
}
