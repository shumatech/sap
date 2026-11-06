// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Shortening text to a display width without splitting grapheme clusters.

use std::borrow::Cow;

use unicode_segmentation::UnicodeSegmentation as _;
use unicode_width::UnicodeWidthStr as _;

/// The ellipsis that marks shortened text. It's one column wide.
pub const ELLIPSIS: &str = "…";

/// What a path ellipsis puts in place of the dropped components.
const PATH_ELLIPSIS: &str = "/…/";

/// The display width of `text` in terminal columns.
#[must_use]
pub fn width(text: &str) -> usize {
    text.graphemes(true).map(str::width).sum()
}

/// Shortens `text` to at most `max_width` columns by cutting the end and adding `…`.
///
/// Text that fits comes back unchanged. Whitespace before the ellipsis is dropped, and a wide
/// character that doesn't fit leaves the result a column short rather than splitting it.
#[must_use]
pub fn ellipsize_end(text: &str, max_width: usize) -> Cow<'_, str> {
    if width(text) <= max_width {
        return Cow::Borrowed(text);
    }
    if max_width == 0 {
        return Cow::Borrowed("");
    }
    let head = prefix(text, max_width - 1).trim_end();
    Cow::Owned(format!("{head}{ELLIPSIS}"))
}

/// Shortens `text` to at most `max_width` columns by cutting the middle and adding `…`, keeping
/// the start and the end. The end gets the extra column when the space doesn't split evenly.
#[must_use]
pub fn ellipsize_middle(text: &str, max_width: usize) -> Cow<'_, str> {
    if width(text) <= max_width {
        return Cow::Borrowed(text);
    }
    if max_width == 0 {
        return Cow::Borrowed("");
    }
    let budget = max_width - 1;
    let head = prefix(text, budget / 2);
    let tail = suffix(&text[head.len()..], budget - width(head));
    Cow::Owned(format!("{head}{ELLIPSIS}{tail}"))
}

/// Shortens a `/`-separated path to at most `max_width` columns.
///
/// Whole components are dropped from the middle first, keeping the last component and as many
/// leading components as fit, then as many more trailing ones as fit:
/// `/mnt/nas/music/…/Deutsche Grammophon`. If even `/…/` and the last component don't fit, it
/// falls back to [`ellipsize_middle`]. A trailing `/` is dropped from a shortened path.
#[must_use]
pub fn ellipsize_path(path: &str, max_width: usize) -> Cow<'_, str> {
    if width(path) <= max_width {
        return Cow::Borrowed(path);
    }
    let trimmed = path.trim_end_matches('/');
    let parts: Vec<&str> = trimmed.split('/').collect();
    // `head` leading components and the components from `tail` on are kept. At least one
    // component between them is dropped.
    let shortened = |head: usize, tail: usize| {
        format!(
            "{}{PATH_ELLIPSIS}{}",
            parts[..head].join("/"),
            parts[tail..].join("/")
        )
    };
    let fits = |head: usize, tail: usize| width(&shortened(head, tail)) <= max_width;
    if parts.len() >= 3 && fits(1, parts.len() - 1) {
        let mut head = 1;
        let mut tail = parts.len() - 1;
        while head + 1 < tail && fits(head + 1, tail) {
            head += 1;
        }
        while tail - 1 > head && fits(head, tail - 1) {
            tail -= 1;
        }
        return Cow::Owned(shortened(head, tail));
    }
    ellipsize_middle(trimmed, max_width)
}

/// The longest run of whole graphemes from the start that is at most `max_width` wide.
fn prefix(text: &str, max_width: usize) -> &str {
    let mut used = 0;
    for (index, grapheme) in text.grapheme_indices(true) {
        used += grapheme.width();
        if used > max_width {
            return &text[..index];
        }
    }
    text
}

/// The longest run of whole graphemes from the end that is at most `max_width` wide.
fn suffix(text: &str, max_width: usize) -> &str {
    let mut used = 0;
    let mut start = text.len();
    for (index, grapheme) in text.grapheme_indices(true).rev() {
        used += grapheme.width();
        if used > max_width {
            break;
        }
        start = index;
    }
    &text[start..]
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const WOMAN_TECHNOLOGIST: &str = "👩\u{200d}💻";

    #[test]
    fn widths_count_columns_per_grapheme() {
        assert_eq!(width(""), 0);
        assert_eq!(width("abc"), 3);
        assert_eq!(width("漢字"), 4);
        assert_eq!(width("e\u{301}"), 1);
        assert_eq!(width(WOMAN_TECHNOLOGIST), 2);
        assert_eq!(width("🇯🇵"), 2);
        assert_eq!(width(ELLIPSIS), 1);
    }

    #[test]
    fn text_that_fits_is_borrowed() {
        assert!(matches!(ellipsize_end("Rush", 4), Cow::Borrowed("Rush")));
        assert!(matches!(ellipsize_middle("Rush", 9), Cow::Borrowed("Rush")));
        assert!(matches!(ellipsize_path("/a/b", 4), Cow::Borrowed("/a/b")));
    }

    #[test]
    fn the_end_is_cut() {
        assert_eq!(ellipsize_end("Hello world", 8), "Hello w…");
        // The space before the ellipsis is dropped.
        assert_eq!(ellipsize_end("Hello world", 7), "Hello…");
        assert_eq!(ellipsize_end("Hello", 1), "…");
        assert_eq!(ellipsize_end("Hello", 0), "");
    }

    #[test]
    fn wide_and_combined_characters_are_never_split() {
        assert_eq!(ellipsize_end("漢字かな", 5), "漢字…");
        // 漢字 would need 4 columns plus the ellipsis: one column is left empty instead.
        assert_eq!(ellipsize_end("漢字かな", 4), "漢…");
        assert_eq!(ellipsize_end("e\u{301}e\u{301}e\u{301}", 2), "e\u{301}…");
        let coders = format!("{WOMAN_TECHNOLOGIST}{WOMAN_TECHNOLOGIST}x");
        assert_eq!(ellipsize_end(&coders, 4), format!("{WOMAN_TECHNOLOGIST}…"));
        assert_eq!(ellipsize_end("🇯🇵🇯🇵", 3), "🇯🇵…");
    }

    #[test]
    fn the_middle_is_cut() {
        assert_eq!(ellipsize_middle("abcdefghij", 5), "ab…ij");
        // The end gets the odd column.
        assert_eq!(ellipsize_middle("abcdefghij", 6), "ab…hij");
        assert_eq!(ellipsize_middle("漢字かなカナ", 7), "漢…カナ");
        assert_eq!(ellipsize_middle("abc", 1), "…");
        assert_eq!(ellipsize_middle("abc", 0), "");
    }

    #[test]
    fn paths_drop_whole_components() {
        let path = "/mnt/nas/music/Classical/Karajan/Deutsche Grammophon";
        assert_eq!(
            ellipsize_path(path, 36),
            "/mnt/nas/music/…/Deutsche Grammophon"
        );
        assert_eq!(
            ellipsize_path(path, 43),
            "/mnt/nas/music/…/Deutsche Grammophon"
        );
        // Trailing components are added once no more leading ones fit.
        assert_eq!(
            ellipsize_path(path, 44),
            "/mnt/nas/music/…/Karajan/Deutsche Grammophon"
        );
        // Leading components are preferred.
        assert_eq!(
            ellipsize_path(path, 46),
            "/mnt/nas/music/Classical/…/Deutsche Grammophon"
        );
        assert_eq!(ellipsize_path(path, 26), "/mnt/…/Deutsche Grammophon");
        assert_eq!(ellipsize_path(path, 22), "/…/Deutsche Grammophon");
        assert_eq!(ellipsize_path("music/a/b/leaf", 12), "music/…/leaf");
        assert_eq!(ellipsize_path("/a/bbbbbbbb/c/", 8), "/a/…/c");
    }

    #[test]
    fn paths_fall_back_to_a_middle_ellipsis() {
        let path = "/mnt/nas/music/Classical/Karajan/Deutsche Grammophon";
        assert_eq!(ellipsize_path(path, 21), "/mnt/nas/m…Grammophon");
        assert_eq!(ellipsize_path("/a-long-name", 8), "/a-…name");
    }

    /// Strings made of awkward pieces: wide, combining, joined and flag characters.
    fn awkward() -> impl Strategy<Value = String> {
        let pieces = vec![
            "a",
            "B",
            " ",
            "/",
            "7",
            "é",
            "e\u{301}",
            "漢",
            "か",
            "👍",
            "🇯",
            "🇵",
            "\u{200d}",
            "x\u{308}",
            WOMAN_TECHNOLOGIST,
            "\t",
        ];
        prop::collection::vec(prop::sample::select(pieces), 0..24)
            .prop_map(|pieces| pieces.concat())
    }

    fn is_boundary(text: &str, index: usize) -> bool {
        index == text.len() || text.grapheme_indices(true).any(|(start, _)| start == index)
    }

    proptest! {
        #[test]
        fn end_ellipsis_keeps_a_grapheme_prefix(text in awkward(), max in 0usize..30) {
            let out = ellipsize_end(&text, max);
            prop_assert!(width(&out) <= max);
            if width(&text) <= max {
                prop_assert_eq!(out.as_ref(), text.as_str());
            } else if max > 0 {
                let head = out.strip_suffix(ELLIPSIS).unwrap();
                prop_assert!(text.starts_with(head));
                prop_assert!(is_boundary(&text, head.len()));
            }
        }

        #[test]
        fn middle_ellipsis_keeps_a_grapheme_prefix_and_suffix(text in awkward(), max in 0usize..30) {
            let out = ellipsize_middle(&text, max);
            prop_assert!(width(&out) <= max);
            if width(&text) <= max {
                prop_assert_eq!(out.as_ref(), text.as_str());
            } else if max > 0 {
                let (head, tail) = out.split_once(ELLIPSIS).unwrap();
                prop_assert!(text.starts_with(head) && text.ends_with(tail));
                prop_assert!(head.len() + tail.len() <= text.len());
                prop_assert!(is_boundary(&text, head.len()));
                prop_assert!(is_boundary(&text, text.len() - tail.len()));
            }
        }

        #[test]
        fn path_ellipsis_fits(text in awkward(), max in 0usize..30) {
            let out = ellipsize_path(&text, max);
            prop_assert!(width(&out) <= max);
            if width(&text) <= max {
                prop_assert_eq!(out.as_ref(), text.as_str());
            }
        }
    }
}
