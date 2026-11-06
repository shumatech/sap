// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Natural sort order: `Track 2` before `Track 10`.

use std::cmp::Ordering;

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
    }
}
