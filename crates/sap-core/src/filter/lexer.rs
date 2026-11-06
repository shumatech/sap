// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Splitting a filter into terms. Quotes protect what's inside them from being read as spaces,
//! operators, `|` or `..`, and can appear anywhere in a term: `album="dark side"`.

use std::ops::Range;

use super::ParseError;

/// One character of a term, and whether it was inside quotes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Piece {
    pub(super) c: char,
    pub(super) quoted: bool,
    /// Its byte offset in the input.
    pub(super) at: usize,
}

/// A term: its characters, and where it is in the input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Token {
    pub(super) pieces: Vec<Piece>,
    pub(super) span: Range<usize>,
    /// Whether any part was quoted, so `""` is a term and not nothing.
    pub(super) has_quotes: bool,
}

/// Splits `input` into terms at whitespace outside quotes. Inside quotes, `\"` is a quote and
/// `\\` a backslash; any other backslash is itself.
pub(super) fn tokens(input: &str) -> Result<Vec<Token>, ParseError> {
    let mut tokens = Vec::new();
    let mut chars = input.char_indices().peekable();
    let mut current: Option<Token> = None;
    let mut quote_start: Option<usize> = None;
    while let Some((at, c)) = chars.next() {
        let token = current.get_or_insert_with(|| Token {
            pieces: Vec::new(),
            span: at..at,
            has_quotes: false,
        });
        token.span.end = at + c.len_utf8();
        if quote_start.is_some() {
            match c {
                '"' => quote_start = None,
                '\\' => {
                    let escaped = chars.next_if(|&(_, next)| matches!(next, '"' | '\\'));
                    let (at, c) = escaped.unwrap_or((at, c));
                    token.span.end = at + c.len_utf8();
                    token.pieces.push(Piece {
                        c,
                        quoted: true,
                        at,
                    });
                }
                _ => token.pieces.push(Piece {
                    c,
                    quoted: true,
                    at,
                }),
            }
            continue;
        }
        if c == '"' {
            quote_start = Some(at);
            token.has_quotes = true;
        } else if c.is_whitespace() {
            // The whitespace isn't part of the term.
            token.span.end = at;
            if let Some(token) = current.take()
                && (!token.pieces.is_empty() || token.has_quotes)
            {
                tokens.push(token);
            }
        } else {
            token.pieces.push(Piece {
                c,
                quoted: false,
                at,
            });
        }
    }
    if let Some(start) = quote_start {
        return Err(ParseError {
            span: start..input.len(),
            message: "unterminated quote".to_owned(),
            suggestion: None,
        });
    }
    if let Some(token) = current
        && (!token.pieces.is_empty() || token.has_quotes)
    {
        tokens.push(token);
    }
    Ok(tokens)
}

/// The text of some pieces.
pub(super) fn text(pieces: &[Piece]) -> String {
    pieces.iter().map(|piece| piece.c).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(input: &str) -> Vec<String> {
        tokens(input)
            .unwrap()
            .iter()
            .map(|token| text(&token.pieces))
            .collect()
    }

    #[test]
    fn splits_at_spaces_outside_quotes() {
        assert_eq!(words("  floyd  genre=rock "), ["floyd", "genre=rock"]);
        assert_eq!(words(r#"album="dark side" x"#), ["album=dark side", "x"]);
        assert_eq!(words(r#""a \"b\" \\ \c""#), [r#"a "b" \ \c"#]);
        assert_eq!(words(r#""""#), [""]);
        assert_eq!(words(""), Vec::<String>::new());
    }

    #[test]
    fn quoted_pieces_are_marked() {
        let token = &tokens(r#"a="|""#).unwrap()[0];
        let quoted: Vec<bool> = token.pieces.iter().map(|piece| piece.quoted).collect();
        assert_eq!(quoted, [false, false, true]);
        assert_eq!(token.span, 0..5);
    }

    #[test]
    fn spans_are_byte_ranges() {
        let tokens = tokens("é  ab").unwrap();
        assert_eq!(tokens[0].span, 0..2);
        assert_eq!(tokens[1].span, 4..6);
        assert_eq!(tokens[1].pieces[1].at, 5);
    }

    #[test]
    fn an_unterminated_quote_is_an_error() {
        let error = tokens(r#"genre="hard rock"#).unwrap_err();
        assert_eq!(error.span, 6..16);
        assert_eq!(error.message, "unterminated quote");
    }
}
