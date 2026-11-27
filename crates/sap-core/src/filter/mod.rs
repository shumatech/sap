// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The Library filter language (DESIGN.md §3.6): parsing into an AST, errors with a span and a
//! suggestion, and printing back. Turning the AST into SQL happens in `sap-library`.
//!
//! ```text
//! floyd  genre=rock|metal  year=1970..1979  -genre=live  album="dark side"  d>10:00
//! ```
//!
//! Terms separated by spaces must all match. Field names and values are case-insensitive when
//! matched; the AST keeps values as they were typed.

mod lexer;
mod parser;

#[cfg(test)]
mod tests;

use std::fmt;
use std::ops::Range;
use std::time::Duration;

pub use parser::parse;

/// A parsed filter: terms that must all match.
#[derive(Debug, Clone, Default)]
pub struct Query {
    /// The terms, which must all match.
    pub terms: Vec<Term>,
    /// Where each term is in the input, in bytes. Not part of equality.
    pub spans: Vec<Range<usize>>,
}

impl PartialEq for Query {
    fn eq(&self, other: &Self) -> bool {
        self.terms == other.terms
    }
}

impl Eq for Query {}

/// One term.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Term {
    /// Whether the term is negated (`-term`).
    pub negated: bool,
    /// What it matches.
    pub kind: TermKind,
}

/// What a term matches.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TermKind {
    /// A bare word: the artist, album or title contains it.
    Word(String),
    /// A field compared with one or more patterns, any of which may match.
    Compare {
        /// The field.
        field: Field,
        /// The comparison.
        op: Op,
        /// The values or ranges (`a|b|c`), any of which may match.
        patterns: Vec<Pattern>,
    },
}

/// A field that can be filtered on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    /// The track artist.
    Artist,
    /// The album artist.
    AlbumArtist,
    /// The album title.
    Album,
    /// The track title.
    Title,
    /// The genre.
    Genre,
    /// The edition (DESIGN.md §3.6, *Editions*).
    Edition,
    /// The year.
    Year,
    /// The track number.
    Track,
    /// The disc number.
    Disc,
    /// The codec, as in `f=flac`.
    Format,
    /// The length.
    Duration,
    /// The bitrate in kbit/s.
    Bitrate,
    /// The file path.
    Path,
    /// A source's name or location.
    Source,
}

/// What kind of value a field takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FieldKind {
    /// Text, matched by substring or exactly.
    Text,
    /// A whole number.
    Number,
    /// A length of time.
    Duration,
}

/// Every field, with its name and short aliases (DESIGN.md §3.6).
pub const FIELDS: [(Field, &str, &[&str]); 14] = [
    (Field::Artist, "artist", &["a"]),
    (Field::AlbumArtist, "albumartist", &["aa"]),
    (Field::Album, "album", &["al"]),
    (Field::Title, "title", &["t"]),
    (Field::Genre, "genre", &["g"]),
    (Field::Edition, "edition", &["ed"]),
    (Field::Year, "year", &["y"]),
    (Field::Track, "track", &["n"]),
    (Field::Disc, "disc", &[]),
    (Field::Format, "format", &["f"]),
    (Field::Duration, "duration", &["d"]),
    (Field::Bitrate, "bitrate", &["br"]),
    (Field::Path, "path", &["p"]),
    (Field::Source, "source", &["s"]),
];

impl Field {
    /// The field's full name.
    #[must_use]
    pub fn name(self) -> &'static str {
        FIELDS
            .iter()
            .find(|(field, _, _)| *field == self)
            .map_or("?", |(_, name, _)| name)
    }

    /// The field named `name` or one of its aliases, ignoring case.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        FIELDS.iter().find_map(|(field, full, aliases)| {
            (full.eq_ignore_ascii_case(name)
                || aliases.iter().any(|alias| alias.eq_ignore_ascii_case(name)))
            .then_some(*field)
        })
    }

    /// What kind of value the field takes.
    #[must_use]
    pub fn kind(self) -> FieldKind {
        match self {
            Self::Year | Self::Track | Self::Disc | Self::Bitrate => FieldKind::Number,
            Self::Duration => FieldKind::Duration,
            _ => FieldKind::Text,
        }
    }
}

/// A comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Op {
    /// Text contains (`=`).
    Contains,
    /// Equal: exact text (`==`), or a number or duration (`=` or `==`).
    Equals,
    /// Text doesn't contain (`!=`).
    NotContains,
    /// Not equal, for numbers and durations (`!=`).
    NotEquals,
    /// Less than (`<`).
    Less,
    /// At most (`<=`).
    AtMost,
    /// Greater than (`>`).
    Greater,
    /// At least (`>=`).
    AtLeast,
}

/// One alternative in a comparison.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Pattern {
    /// A single value.
    Value(Value),
    /// An inclusive range (`a..b`), for numbers and durations.
    Range(Value, Value),
}

/// A value.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Value {
    /// Text, as typed.
    Text(String),
    /// A whole number.
    Number(u32),
    /// A length, in whole seconds.
    Duration(Duration),
}

/// Why a filter didn't parse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// The part of the input at fault, in bytes.
    pub span: Range<usize>,
    /// What's wrong.
    pub message: String,
    /// A likely fix, such as the field name that was probably meant.
    pub suggestion: Option<String>,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)?;
        if let Some(suggestion) = &self.suggestion {
            write!(f, " — did you mean '{suggestion}'?")?;
        }
        Ok(())
    }
}

impl std::error::Error for ParseError {}

/// Prints the query in its canonical form: full field names, quoting where needed. Parsing the
/// output gives the same query.
impl fmt::Display for Query {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, term) in self.terms.iter().enumerate() {
            if index > 0 {
                f.write_str(" ")?;
            }
            write!(f, "{term}")?;
        }
        Ok(())
    }
}

impl fmt::Display for Term {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.negated {
            f.write_str("-")?;
        }
        match &self.kind {
            TermKind::Word(word) => f.write_str(&quote_if_needed(word, true)),
            TermKind::Compare {
                field,
                op,
                patterns,
            } => {
                let op = match (op, field.kind()) {
                    (Op::Equals, FieldKind::Text) => "==",
                    (Op::Contains | Op::Equals, _) => "=",
                    (Op::NotContains | Op::NotEquals, _) => "!=",
                    (Op::Less, _) => "<",
                    (Op::AtMost, _) => "<=",
                    (Op::Greater, _) => ">",
                    (Op::AtLeast, _) => ">=",
                };
                write!(f, "{}{op}", field.name())?;
                for (index, pattern) in patterns.iter().enumerate() {
                    if index > 0 {
                        f.write_str("|")?;
                    }
                    match pattern {
                        Pattern::Value(value) => write!(f, "{value}")?,
                        Pattern::Range(low, high) => write!(f, "{low}..{high}")?,
                    }
                }
                Ok(())
            }
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(text) => f.write_str(&quote_if_needed(text, false)),
            Self::Number(number) => write!(f, "{number}"),
            Self::Duration(duration) => f.write_str(&crate::text::fmt_duration(*duration)),
        }
    }
}

/// Quotes text that wouldn't read back as itself: with spaces, quotes, backslashes, `|`, `..` or
/// an operator, and (for a bare word) a leading `-`.
fn quote_if_needed(text: &str, word: bool) -> String {
    let plain = !text.is_empty()
        && !text.contains(|c: char| {
            c.is_whitespace() || matches!(c, '"' | '\\' | '|' | '=' | '<' | '>' | '!')
        })
        && !text.contains("..")
        && (!word || !text.starts_with('-'));
    if plain {
        return text.to_owned();
    }
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for c in text.chars() {
        if matches!(c, '"' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    quoted
}
