// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! [`SqlQuery`]: the filter language (DESIGN.md §3.6) as a SQL condition on a track.

use rusqlite::Connection;
use rusqlite::functions::FunctionFlags;
use rusqlite::types::Value as Sql;
use sap_core::filter::{Field, FieldKind, Op, Pattern, Query, Term, TermKind, Value};
use sap_core::text::fold;

/// The SQL function that folds case and accents (`sap_core::text::fold`), so `björk` matches
/// `Björk`. SQLite's own `LIKE` only folds ASCII case.
pub(crate) const FOLD: &str = "sap_fold";

/// Registers [`FOLD`] on a connection.
pub(crate) fn register(conn: &Connection) -> rusqlite::Result<()> {
    conn.create_scalar_function(
        FOLD,
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |context| Ok(context.get::<Option<String>>(0)?.map(|text| fold(&text))),
    )
}

/// A filter as a condition on `tracks t`, with its parameters in order. Values are always bound,
/// never written into the SQL.
#[derive(Debug, Clone, PartialEq)]
pub struct SqlQuery {
    /// The condition, true for every track when the filter is empty.
    pub condition: String,
    /// The `?` parameters, in order.
    pub params: Vec<Sql>,
}

/// Where a text field's value can be: a column of `tracks t`, or a column of a related table
/// matched in an uncorrelated subquery, which SQLite evaluates once per query instead of once per
/// track.
enum Place {
    /// A column of `tracks t`.
    Column(&'static str),
    /// `{key} IN ({select} WHERE <match on column>)`.
    Related {
        key: &'static str,
        select: &'static str,
        column: &'static str,
    },
}

/// The places a text field matches.
fn places(field: Field) -> &'static [Place] {
    match field {
        Field::Artist => &[
            Place::Column("t.artist"),
            Place::Related {
                key: "t.id",
                select: "SELECT fta.track_id FROM track_artists fta \
                         JOIN artists fa ON fa.id = fta.artist_id",
                column: "fa.name",
            },
        ],
        Field::AlbumArtist => &[
            Place::Column("t.album_artist"),
            // The resolved album artist, *Various Artists* included.
            Place::Related {
                key: "t.album_id",
                select: "SELECT fal.id FROM albums fal JOIN artists far ON far.id = fal.artist_id",
                column: "far.name",
            },
        ],
        Field::Album => &[
            Place::Column("t.album"),
            // For untagged files, the directory name.
            Place::Related {
                key: "t.album_id",
                select: "SELECT fal.id FROM albums fal",
                column: "fal.title",
            },
        ],
        Field::Title => &[Place::Column("t.title")],
        // Each genre on its own (DESIGN.md §3.6, *Genres*).
        Field::Genre => &[Place::Related {
            key: "t.id",
            select: "SELECT ftg.track_id FROM track_genres ftg",
            column: "ftg.name",
        }],
        Field::Edition => &[Place::Column("t.edition")],
        Field::Format => &[Place::Column("t.codec")],
        Field::Path => &[Place::Column("t.locator")],
        Field::Source => &[
            Place::Related {
                key: "t.source_id",
                select: "SELECT s.id FROM sources s",
                column: "s.name",
            },
            Place::Related {
                key: "t.source_id",
                select: "SELECT s.id FROM sources s",
                column: "s.location",
            },
        ],
        Field::Year | Field::Track | Field::Disc | Field::Bitrate | Field::Duration => &[],
    }
}

/// The number column a field compares, as a SQL expression on `tracks t`.
fn number_column(field: Field) -> &'static str {
    match field {
        Field::Year => "t.year",
        Field::Track => "t.track_no",
        Field::Disc => "t.disc_no",
        Field::Bitrate => "t.bitrate_kbps",
        // In whole seconds, as durations are typed.
        Field::Duration => "(t.duration_ms / 1000)",
        _ => "NULL",
    }
}

impl SqlQuery {
    /// The condition for `query`. Terms must all match; a term's alternatives (`a|b`) any. A
    /// negated term (`-term`) or a negative comparison (`!=`) also matches tracks where the field
    /// is empty.
    #[must_use]
    pub fn new(query: &Query) -> Self {
        let mut sql = Self {
            condition: String::new(),
            params: Vec::new(),
        };
        let terms: Vec<String> = query.terms.iter().map(|term| sql.term(term)).collect();
        sql.condition = if terms.is_empty() {
            "1".to_owned()
        } else {
            terms.join(" AND ")
        };
        sql
    }

    fn term(&mut self, term: &Term) -> String {
        let expression = match &term.kind {
            TermKind::Word(word) => {
                // Folded when the track was written (`tracks.search`).
                self.params.push(Sql::Text(fold(word)));
                "instr(t.search, ?) > 0".to_owned()
            }
            TermKind::Compare {
                field,
                op,
                patterns,
            } => {
                // `!=` is the negation of `=` (or `==` for numbers): it matches when none do.
                let (op, inverted) = match op {
                    Op::NotContains => (Op::Contains, true),
                    Op::NotEquals => (Op::Equals, true),
                    other => (*other, false),
                };
                let alternatives: Vec<String> = patterns
                    .iter()
                    .map(|pattern| self.pattern(*field, op, pattern))
                    .collect();
                let any = format!("coalesce(({}), 0)", alternatives.join(" OR "));
                if inverted { format!("NOT {any}") } else { any }
            }
        };
        // Empty fields make comparisons NULL; count those as not matching, so negation works.
        let expression = format!("coalesce(({expression}), 0)");
        if term.negated {
            format!("NOT {expression}")
        } else {
            expression
        }
    }

    fn pattern(&mut self, field: Field, op: Op, pattern: &Pattern) -> String {
        match (field.kind(), pattern) {
            (FieldKind::Text, Pattern::Value(Value::Text(text))) => {
                self.text(places(field), op, text)
            }
            (FieldKind::Number | FieldKind::Duration, Pattern::Value(value)) => {
                let Some(number) = number(value) else {
                    return "0".to_owned();
                };
                let comparison = match op {
                    Op::Less => "<",
                    Op::AtMost => "<=",
                    Op::Greater => ">",
                    Op::AtLeast => ">=",
                    Op::Equals | Op::Contains | Op::NotEquals | Op::NotContains => "=",
                };
                self.params.push(Sql::Integer(number));
                format!("{} {comparison} ?", number_column(field))
            }
            (FieldKind::Number | FieldKind::Duration, Pattern::Range(from, to)) => {
                let (Some(from), Some(to)) = (number(from), number(to)) else {
                    return "0".to_owned();
                };
                self.params.push(Sql::Integer(from.min(to)));
                self.params.push(Sql::Integer(from.max(to)));
                format!("{} BETWEEN ? AND ?", number_column(field))
            }
            // The parser doesn't produce these: text ranges, or numbers for text fields.
            _ => "0".to_owned(),
        }
    }

    /// `text` is in any of `places`: contained, or for [`Op::Equals`] equal, after folding.
    fn text(&mut self, places: &[Place], op: Op, text: &str) -> String {
        let folded = fold(text);
        let matches = |column: &str| match op {
            Op::Equals => format!("{FOLD}({column}) = ?"),
            _ => format!("instr({FOLD}({column}), ?) > 0"),
        };
        let alternatives: Vec<String> = places
            .iter()
            .map(|place| match place {
                Place::Column(column) => matches(column),
                Place::Related {
                    key,
                    select,
                    column,
                } => format!("{key} IN ({select} WHERE {})", matches(column)),
            })
            .collect();
        for _ in &alternatives {
            self.params.push(Sql::Text(folded.clone()));
        }
        alternatives.join(" OR ")
    }
}

/// A number or duration as the integer its column holds.
fn number(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => Some(i64::from(*number)),
        Value::Duration(duration) => i64::try_from(duration.as_secs()).ok(),
        Value::Text(_) => None,
    }
}

#[cfg(test)]
mod tests;
