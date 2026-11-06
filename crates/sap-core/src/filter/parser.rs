// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Turning terms into the AST.

use std::ops::Range;
use std::time::Duration;

use super::lexer::{self, Piece, Token};
use super::{FIELDS, Field, FieldKind, Op, ParseError, Pattern, Query, Term, TermKind, Value};

/// Parses a filter. An empty or all-space filter is an empty query, which matches everything.
///
/// # Errors
///
/// The first problem found, with its span and, for an unknown field, the closest field name.
pub fn parse(input: &str) -> Result<Query, ParseError> {
    let mut query = Query::default();
    for token in lexer::tokens(input)? {
        query.terms.push(term(&token)?);
        query.spans.push(token.span);
    }
    Ok(query)
}

fn error(span: Range<usize>, message: impl Into<String>) -> ParseError {
    ParseError {
        span,
        message: message.into(),
        suggestion: None,
    }
}

/// The span of some pieces, or `fallback` if there are none.
fn span_of(pieces: &[Piece], fallback: Range<usize>) -> Range<usize> {
    match (pieces.first(), pieces.last()) {
        (Some(first), Some(last)) => first.at..last.at + last.c.len_utf8(),
        _ => fallback,
    }
}

fn term(token: &Token) -> Result<Term, ParseError> {
    let mut pieces = token.pieces.as_slice();
    let negated = pieces
        .first()
        .is_some_and(|piece| piece.c == '-' && !piece.quoted)
        && (pieces.len() > 1 || token.has_quotes);
    if negated {
        pieces = &pieces[1..];
    } else if pieces.len() == 1 && pieces[0].c == '-' && !pieces[0].quoted {
        return Err(error(token.span.clone(), "'-' needs a term after it"));
    }
    let Some(op_at) = operator_position(pieces) else {
        if pieces.is_empty() {
            return Err(error(token.span.clone(), "empty quotes"));
        }
        return Ok(Term {
            negated,
            kind: TermKind::Word(lexer::text(pieces)),
        });
    };
    let (name, rest) = pieces.split_at(op_at);
    if name.is_empty() {
        let op = rest[0];
        return Err(error(
            op.at..op.at + 1,
            format!("missing a field before '{}'", op.c),
        ));
    }
    // Something like `c++=x` isn't a comparison: field names are letters.
    if !name
        .iter()
        .all(|piece| !piece.quoted && piece.c.is_ascii_alphabetic())
    {
        return Ok(Term {
            negated,
            kind: TermKind::Word(lexer::text(pieces)),
        });
    }
    let name_text = lexer::text(name);
    let name_span = span_of(name, token.span.clone());
    let field = Field::from_name(&name_text).ok_or_else(|| ParseError {
        span: name_span.clone(),
        message: format!("unknown field '{name_text}'"),
        suggestion: suggest(&name_text),
    })?;
    let (op_text, value) = operator(rest);
    let op_span = rest[0].at..rest[0].at + op_text.len();
    if value.is_empty() && !token.has_quotes {
        return Err(error(op_span, format!("missing a value after '{op_text}'")));
    }
    let op = match (field.kind(), op_text) {
        (FieldKind::Text, "=") => Op::Contains,
        (FieldKind::Text, "==") | (_, "=" | "==") => Op::Equals,
        (FieldKind::Text, "!=") => Op::NotContains,
        (_, "!=") => Op::NotEquals,
        (FieldKind::Text, _) => {
            return Err(error(
                op_span,
                format!(
                    "'{op_text}' only works with numbers and durations: year, track, disc, bitrate, duration"
                ),
            ));
        }
        (_, "<") => Op::Less,
        (_, "<=") => Op::AtMost,
        (_, ">") => Op::Greater,
        _ => Op::AtLeast,
    };
    let patterns = patterns(field, value, span_of(value, op_span.clone()))?;
    let single = patterns.len() == 1 && matches!(patterns[0], Pattern::Value(_));
    if matches!(op, Op::Less | Op::AtMost | Op::Greater | Op::AtLeast) && !single {
        return Err(error(
            span_of(value, op_span),
            format!("'{op_text}' takes a single value, not a range or a list"),
        ));
    }
    Ok(Term {
        negated,
        kind: TermKind::Compare {
            field,
            op,
            patterns,
        },
    })
}

/// Where the first unquoted operator starts: `=`, `<`, `>`, or `!` followed by `=`.
fn operator_position(pieces: &[Piece]) -> Option<usize> {
    (0..pieces.len()).find(|&index| {
        let piece = pieces[index];
        let next_is_equals = pieces
            .get(index + 1)
            .is_some_and(|next| next.c == '=' && !next.quoted);
        !piece.quoted && (matches!(piece.c, '=' | '<' | '>') || (piece.c == '!' && next_is_equals))
    })
}

/// The operator at the start of `pieces`, and what follows it.
fn operator(pieces: &[Piece]) -> (&'static str, &[Piece]) {
    let second_is_equals = pieces
        .get(1)
        .is_some_and(|next| next.c == '=' && !next.quoted);
    match (pieces[0].c, second_is_equals) {
        ('=', true) => ("==", &pieces[2..]),
        ('!', _) => ("!=", &pieces[2..]),
        ('<', true) => ("<=", &pieces[2..]),
        ('>', true) => (">=", &pieces[2..]),
        ('<', false) => ("<", &pieces[1..]),
        ('>', false) => (">", &pieces[1..]),
        _ => ("=", &pieces[1..]),
    }
}

/// Splits a value at unquoted `|` into alternatives, and number and duration alternatives at
/// `..` into ranges.
fn patterns(field: Field, value: &[Piece], span: Range<usize>) -> Result<Vec<Pattern>, ParseError> {
    let bars: Vec<&Piece> = value.iter().filter(|piece| is_bar(piece)).collect();
    let mut patterns = Vec::new();
    for (index, alternative) in value.split(is_bar).enumerate() {
        let alternative_span = span_of(alternative, span.clone());
        if alternative.is_empty() && !value.is_empty() {
            // Point at the `|` after the empty alternative, or before it at the end.
            let bar = bars
                .get(index)
                .or_else(|| bars.last())
                .map_or(alternative_span, |bar| bar.at..bar.at + 1);
            return Err(error(bar, "empty value"));
        }
        let pattern = match field.kind() {
            FieldKind::Text => Pattern::Value(Value::Text(lexer::text(alternative))),
            kind => match range_split(alternative) {
                Some((low, high)) => {
                    let low_value = scalar(kind, low, span_of(low, alternative_span.clone()))?;
                    let high_value = scalar(kind, high, span_of(high, alternative_span.clone()))?;
                    if low_value > high_value {
                        return Err(error(alternative_span, "the range starts after it ends"));
                    }
                    Pattern::Range(low_value, high_value)
                }
                None => Pattern::Value(scalar(kind, alternative, alternative_span)?),
            },
        };
        patterns.push(pattern);
    }
    Ok(patterns)
}

fn is_bar(piece: &Piece) -> bool {
    piece.c == '|' && !piece.quoted
}

/// The two sides of an unquoted `..`.
fn range_split(pieces: &[Piece]) -> Option<(&[Piece], &[Piece])> {
    let at = pieces
        .windows(2)
        .position(|pair| pair.iter().all(|piece| piece.c == '.' && !piece.quoted))?;
    Some((&pieces[..at], &pieces[at + 2..]))
}

fn scalar(kind: FieldKind, pieces: &[Piece], span: Range<usize>) -> Result<Value, ParseError> {
    let text = lexer::text(pieces);
    match kind {
        FieldKind::Text => Ok(Value::Text(text)),
        FieldKind::Number => text
            .parse()
            .ok()
            .filter(|_| text.bytes().all(|byte| byte.is_ascii_digit()))
            .map(Value::Number)
            .ok_or_else(|| error(span, format!("'{text}' isn't a whole number"))),
        FieldKind::Duration => clock(&text).map(Value::Duration).ok_or_else(|| {
            error(
                span,
                format!("'{text}' isn't a duration like 4:30 or 1:02:03"),
            )
        }),
    }
}

/// `m:ss` or `h:mm:ss`.
fn clock(text: &str) -> Option<Duration> {
    let parts: Vec<&str> = text.split(':').collect();
    let number = |part: &str| -> Option<u64> {
        (!part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| part.parse().ok())
            .flatten()
    };
    let seconds = match parts.as_slice() {
        [minutes, seconds] => {
            let seconds = number(seconds).filter(|&s| s < 60)?;
            number(minutes)?.checked_mul(60)?.checked_add(seconds)?
        }
        [hours, minutes, seconds] => {
            let seconds = number(seconds).filter(|&s| s < 60)?;
            let minutes = number(minutes).filter(|&m| m < 60)?;
            number(hours)?
                .checked_mul(3600)?
                .checked_add(minutes * 60 + seconds)?
        }
        _ => return None,
    };
    Some(Duration::from_secs(seconds))
}

/// The field name closest to `name`, if it's close enough to be a likely typo.
fn suggest(name: &str) -> Option<String> {
    let lowered = name.to_ascii_lowercase();
    let name = lowered.as_str();
    FIELDS
        .iter()
        .flat_map(|(field, full, aliases)| {
            std::iter::once(*full)
                .chain(aliases.iter().copied())
                .map(move |candidate| (field.name(), edit_distance(name, candidate)))
        })
        .filter(|&(_, distance)| distance <= 2 && distance < name.chars().count())
        .min_by_key(|&(_, distance)| distance)
        .map(|(full, _)| full.to_owned())
}

/// Levenshtein distance.
fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut row = vec![i + 1];
        for (j, &cb) in b.iter().enumerate() {
            let substitute = previous[j] + usize::from(ca != cb);
            row.push(substitute.min(previous[j + 1] + 1).min(row[j] + 1));
        }
        previous = row;
    }
    previous[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_distances() {
        assert_eq!(edit_distance("yeer", "year"), 1);
        assert_eq!(edit_distance("", "abc"), 3);
        assert_eq!(edit_distance("kitten", "sitting"), 3);
        assert_eq!(edit_distance("same", "same"), 0);
    }

    #[test]
    fn clocks() {
        assert_eq!(clock("4:30"), Some(Duration::from_secs(270)));
        assert_eq!(clock("10:00"), Some(Duration::from_secs(600)));
        assert_eq!(clock("1:02:03"), Some(Duration::from_secs(3723)));
        assert_eq!(clock("90:00"), Some(Duration::from_mins(90)));
        for bad in [
            "", "4", "4:", ":30", "4:60", "1:60:00", "a:bc", "1:2:3:4", "-1:00",
        ] {
            assert_eq!(clock(bad), None, "{bad}");
        }
    }
}
