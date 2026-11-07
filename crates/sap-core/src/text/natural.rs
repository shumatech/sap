// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Natural sort order: `Track 2` before `Track 10`.

use std::cmp::Ordering;

use unicode_normalization::UnicodeNormalization as _;
use unicode_normalization::char::is_combining_mark;

/// Compares strings so that runs of ASCII digits compare by numeric value and other text compares
/// case-insensitively: `2 - Intro.flac` < `10 - Outro.flac`, `apple` < `Banana`.
///
/// At the same position, a number sorts before text. Strings that are equal under these rules
/// (`01` and `1`, or `a` and `A`) are ordered by their plain `str` order, so this is a total order
/// and sorting with it is deterministic.
#[must_use]
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut left = Chunks(a);
    let mut right = Chunks(b);
    loop {
        let order = match (left.next(), right.next()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => Ordering::Less,
            (Some(_), None) => Ordering::Greater,
            (Some(x), Some(y)) => compare(x, y),
        };
        if order != Ordering::Equal {
            return order;
        }
    }
}

/// A precomputed key for sorting many strings: comparing keys is a plain byte comparison, much
/// faster than [`natural_cmp`] on each pair.
///
/// Keys follow [`natural_cmp`]'s order, except that accents are dropped first, so `Émilie`
/// sorts with `Emilie` and not after `Z`. Accents are removed by decomposing (NFD) and dropping
/// the combining marks; letters that aren't an accented base letter, such as `ø` or `ß`, stay as
/// they are. Control characters are dropped. Strings with equal keys (`Émile` and `emile`,
/// `01` and `1`) need a tie-breaker, such as the strings themselves.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SortKey(Box<[u8]>);

/// Starts a run of digits in a [`SortKey`]. Below [`TEXT`], so numbers sort before text.
const NUMBER: u8 = 0x01;
/// Starts a run of text in a [`SortKey`]. Below every character kept in the key.
const TEXT: u8 = 0x02;
/// In a [`SortKey`], a digit count this big or bigger is written as this byte and eight more.
const LONG: u8 = 0xFF;

impl SortKey {
    /// The key for `text`.
    #[must_use]
    pub fn new(text: &str) -> Self {
        let mut key = Vec::with_capacity(text.len() + 4);
        for chunk in Chunks(text) {
            match chunk {
                Chunk::Number(digits) => {
                    // The digit count, then the digits: a longer number is bigger, and numbers
                    // of the same length compare digit by digit.
                    let digits = digits.trim_start_matches('0');
                    key.push(NUMBER);
                    if let Some(count) = u8::try_from(digits.len()).ok().filter(|&n| n < LONG) {
                        key.push(count);
                    } else {
                        key.push(LONG);
                        let count = u64::try_from(digits.len()).unwrap_or(u64::MAX);
                        key.extend_from_slice(&count.to_be_bytes());
                    }
                    key.extend_from_slice(digits.as_bytes());
                }
                Chunk::Text(text) => {
                    key.push(TEXT);
                    let mut buffer = [0; 4];
                    for c in folded(text) {
                        key.extend_from_slice(c.encode_utf8(&mut buffer).as_bytes());
                    }
                }
            }
        }
        Self(key.into_boxed_slice())
    }
}

/// `text` with case and accents folded, for matching: decomposed (NFD), combining marks and
/// control characters dropped, and lowercased. `Björk` and `bjork` fold the same; `ø` and `ß`,
/// which aren't accented base letters, stay as they are. [`SortKey`] folds text the same way.
#[must_use]
pub fn fold(text: &str) -> String {
    folded(text).collect()
}

/// The characters of [`fold`].
fn folded(text: &str) -> impl Iterator<Item = char> + '_ {
    text.nfd()
        .filter(|&c| !is_combining_mark(c) && !c.is_control())
        .flat_map(char::to_lowercase)
}

/// `name` without a leading article from `articles`, compared case-insensitively and followed by
/// a space: `The Who` sorts as `Who` (`library.ignore_articles`). A name that is only the article
/// is left alone.
#[must_use]
pub fn without_article<'a>(name: &'a str, articles: &[String]) -> &'a str {
    for article in articles {
        let Some(prefix) = name.get(..article.len()) else {
            continue;
        };
        if prefix.eq_ignore_ascii_case(article)
            && let Some(rest) = name[article.len()..].strip_prefix(' ')
        {
            let rest = rest.trim_start();
            if !rest.is_empty() {
                return rest;
            }
        }
    }
    name
}

#[derive(Debug, Clone, Copy)]
enum Chunk<'a> {
    Number(&'a str),
    Text(&'a str),
}

/// Splits a string into alternating runs of ASCII digits and other characters.
struct Chunks<'a>(&'a str);

impl<'a> Iterator for Chunks<'a> {
    type Item = Chunk<'a>;

    fn next(&mut self) -> Option<Chunk<'a>> {
        let first = self.0.chars().next()?;
        let digits = first.is_ascii_digit();
        let end = self
            .0
            .find(|c: char| c.is_ascii_digit() != digits)
            .unwrap_or(self.0.len());
        let (chunk, rest) = self.0.split_at(end);
        self.0 = rest;
        Some(if digits {
            Chunk::Number(chunk)
        } else {
            Chunk::Text(chunk)
        })
    }
}

fn compare(a: Chunk<'_>, b: Chunk<'_>) -> Ordering {
    match (a, b) {
        (Chunk::Number(x), Chunk::Number(y)) => {
            // Without leading zeros, a longer run is a bigger number, and runs of the same length
            // compare digit by digit. This works for numbers of any size.
            let x = x.trim_start_matches('0');
            let y = y.trim_start_matches('0');
            x.len().cmp(&y.len()).then_with(|| x.cmp(y))
        }
        (Chunk::Number(_), Chunk::Text(_)) => Ordering::Less,
        (Chunk::Text(_), Chunk::Number(_)) => Ordering::Greater,
        (Chunk::Text(x), Chunk::Text(y)) => x
            .chars()
            .flat_map(char::to_lowercase)
            .cmp(y.chars().flat_map(char::to_lowercase)),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn sorted(names: &[&str]) -> Vec<String> {
        let mut names: Vec<String> = names.iter().map(|&name| name.to_owned()).collect();
        names.sort_by(|a, b| natural_cmp(a, b));
        names
    }

    #[test]
    fn numbers_compare_by_value() {
        assert_eq!(
            sorted(&["Track 10", "Track 2", "Track 1"]),
            ["Track 1", "Track 2", "Track 10"]
        );
        assert_eq!(
            sorted(&["10 - Outro.flac", "9 - Middle.flac", "01 - Intro.flac"]),
            ["01 - Intro.flac", "9 - Middle.flac", "10 - Outro.flac"]
        );
        assert_eq!(
            natural_cmp("x99999999999999999999999", "x100000000000000000000000"),
            Ordering::Less
        );
    }

    #[test]
    fn text_ignores_case() {
        assert_eq!(natural_cmp("apple", "Banana"), Ordering::Less);
        assert_eq!(natural_cmp("Émile", "émilf"), Ordering::Less);
        assert_eq!(sorted(&["b", "A", "a", "B"]), ["A", "a", "B", "b"]);
    }

    #[test]
    fn ties_fall_back_to_plain_order() {
        assert_eq!(natural_cmp("01", "1"), Ordering::Less);
        assert_eq!(natural_cmp("1", "01"), Ordering::Greater);
        assert_eq!(natural_cmp("same", "same"), Ordering::Equal);
    }

    #[test]
    fn shorter_and_numbers_first() {
        assert_eq!(natural_cmp("a", "a1"), Ordering::Less);
        assert_eq!(natural_cmp("1a", "a"), Ordering::Less);
        assert_eq!(natural_cmp("", "a"), Ordering::Less);
        assert_eq!(natural_cmp("CD1/02.flac", "CD2/01.flac"), Ordering::Less);
    }

    #[test]
    fn leading_articles_are_skipped() {
        let articles = vec!["The".to_owned(), "A".to_owned()];
        assert_eq!(without_article("The Who", &articles), "Who");
        assert_eq!(without_article("the  Band", &articles), "Band");
        assert_eq!(
            without_article("A Perfect Circle", &articles),
            "Perfect Circle"
        );
        assert_eq!(without_article("Theatre", &articles), "Theatre");
        assert_eq!(without_article("The", &articles), "The");
        assert_eq!(without_article("The ", &articles), "The ");
        assert_eq!(without_article("Ünder", &articles), "Ünder");
        assert_eq!(without_article("The Who", &[]), "The Who");
    }

    fn keyed(names: &[&str]) -> Vec<String> {
        let mut names: Vec<String> = names.iter().map(|&name| name.to_owned()).collect();
        names.sort_by_cached_key(|name| (SortKey::new(name), name.clone()));
        names
    }

    #[test]
    fn sort_keys_fold_accents() {
        assert_eq!(
            keyed(&["Zappa", "Émilie Simon", "Elbow", "émile", "Emile"]),
            ["Elbow", "Emile", "émile", "Émilie Simon", "Zappa"]
        );
        assert_eq!(
            keyed(&["Sigur Rós", "Sigur Ros 2", "Sigur Rot"]),
            ["Sigur Rós", "Sigur Ros 2", "Sigur Rot"]
        );
        assert_eq!(SortKey::new("Björk"), SortKey::new("bjork"));
        assert_ne!(
            SortKey::new("Røyksopp"),
            SortKey::new("Royksopp"),
            "ø isn't an o plus a mark"
        );
        assert_eq!(SortKey::new("a\u{7}b"), SortKey::new("ab"));
    }

    #[test]
    fn folding_drops_case_and_accents() {
        assert_eq!(fold("Björk & Sigur Rós"), "bjork & sigur ros");
        assert_eq!(fold("ÉMILIE"), "emilie");
        assert_eq!(fold("Røyksopp"), "røyksopp");
        assert_eq!(fold("a\u{7}b"), "ab");
        assert_eq!(fold(""), "");
    }

    #[test]
    fn sort_keys_order_numbers_by_value() {
        assert_eq!(
            keyed(&["Track 10", "Track 2", "Track 1", "Track", "Track 01"]),
            ["Track", "Track 01", "Track 1", "Track 2", "Track 10"]
        );
        let long = format!("x{}", "9".repeat(300));
        let longer = format!("x1{}", "0".repeat(300));
        assert!(SortKey::new(&long) < SortKey::new(&longer));
        assert!(SortKey::new("x254") < SortKey::new(&format!("x{}", "1".repeat(254))));
        assert!(SortKey::new("1a") < SortKey::new("a"));
    }

    fn name() -> impl Strategy<Value = String> {
        "[a-cA-C0-2 é/]{0,6}"
    }

    proptest! {
        #[test]
        fn is_a_total_order(a in name(), b in name(), c in name()) {
            prop_assert_eq!(natural_cmp(&a, &b), natural_cmp(&b, &a).reverse());
            prop_assert_eq!(natural_cmp(&a, &b) == Ordering::Equal, a == b);
            if natural_cmp(&a, &b).is_le() && natural_cmp(&b, &c).is_le() {
                prop_assert!(natural_cmp(&a, &c).is_le());
            }
        }

        /// Without accents or control characters, keys (with the strings as the tie-breaker)
        /// give exactly `natural_cmp`'s order.
        #[test]
        fn sort_keys_agree_with_natural_cmp(
            a in "[a-cA-C0-2 /ßøΩω日]{0,8}",
            b in "[a-cA-C0-2 /ßøΩω日]{0,8}",
        ) {
            let by_key = SortKey::new(&a).cmp(&SortKey::new(&b)).then_with(|| a.cmp(&b));
            prop_assert_eq!(by_key, natural_cmp(&a, &b));
        }
    }
}
