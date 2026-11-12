// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Word wrapping by display width.

use unicode_segmentation::UnicodeSegmentation as _;
use unicode_width::UnicodeWidthStr as _;

/// `text` in lines at most `columns` wide, broken at spaces. A word wider than a line is broken
/// between grapheme clusters. Spaces where a line breaks are dropped; an empty `text` is one
/// empty line, and so is anything when `columns` is 0.
#[must_use]
pub fn wrap(text: &str, columns: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut line_width = 0;
    if columns == 0 {
        return vec![String::new()];
    }
    for word in text.split(' ').filter(|word| !word.is_empty()) {
        let word_width = word.width();
        let gap = usize::from(!line.is_empty());
        if line_width + gap + word_width <= columns {
            if gap == 1 {
                line.push(' ');
            }
            line.push_str(word);
            line_width += gap + word_width;
            continue;
        }
        if !line.is_empty() {
            lines.push(std::mem::take(&mut line));
            line_width = 0;
        }
        if word_width <= columns {
            line.push_str(word);
            line_width = word_width;
            continue;
        }
        // Too wide for any line: as much as fits on each.
        for grapheme in word.graphemes(true) {
            let grapheme_width = grapheme.width();
            if line_width + grapheme_width > columns && !line.is_empty() {
                lines.push(std::mem::take(&mut line));
                line_width = 0;
            }
            line.push_str(grapheme);
            line_width += grapheme_width;
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_break_at_spaces() {
        assert_eq!(
            wrap("Couldn't play Black Dog — skipped", 16),
            ["Couldn't play", "Black Dog —", "skipped"]
        );
        assert_eq!(wrap("fits", 10), ["fits"]);
        assert_eq!(wrap("two  spaces ", 20), ["two spaces"]);
    }

    #[test]
    fn a_long_word_is_broken() {
        assert_eq!(
            wrap("at /home/u/Music/a.flac", 8),
            ["at", "/home/u/", "Music/a.", "flac"]
        );
    }

    #[test]
    fn widths_are_display_widths() {
        assert_eq!(wrap("日本語 です", 6), ["日本語", "です"]);
        assert_eq!(wrap("日本語", 4), ["日本", "語"]);
    }

    #[test]
    fn nothing_is_one_empty_line() {
        assert_eq!(wrap("", 10), [""]);
        assert_eq!(wrap("text", 0), [""]);
    }
}
