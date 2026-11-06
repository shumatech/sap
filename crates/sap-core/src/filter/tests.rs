// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use proptest::prelude::*;

use super::*;

fn terms(input: &str) -> Vec<Term> {
    parse(input)
        .unwrap_or_else(|error| panic!("{input}: {error}"))
        .terms
}

fn one(input: &str) -> Term {
    let mut terms = terms(input);
    assert_eq!(terms.len(), 1, "{input}");
    terms.remove(0)
}

fn compare(field: Field, op: Op, patterns: Vec<Pattern>) -> Term {
    Term {
        negated: false,
        kind: TermKind::Compare {
            field,
            op,
            patterns,
        },
    }
}

fn text(value: &str) -> Pattern {
    Pattern::Value(Value::Text(value.to_owned()))
}

fn number(value: u32) -> Pattern {
    Pattern::Value(Value::Number(value))
}

fn word(value: &str) -> Term {
    Term {
        negated: false,
        kind: TermKind::Word(value.to_owned()),
    }
}

fn error(input: &str) -> ParseError {
    parse(input).expect_err(input)
}

/// One case per row of the syntax table in DESIGN.md §3.6.
#[test]
fn the_syntax_table() {
    assert_eq!(one("floyd"), word("floyd"));
    assert_eq!(
        one("genre=rock"),
        compare(Field::Genre, Op::Contains, vec![text("rock")])
    );
    assert_eq!(
        one(r#"artist=="Yes""#),
        compare(Field::Artist, Op::Equals, vec![text("Yes")])
    );
    assert_eq!(
        one("genre!=live"),
        compare(Field::Genre, Op::NotContains, vec![text("live")])
    );
    assert_eq!(
        one("year<1970"),
        compare(Field::Year, Op::Less, vec![number(1970)])
    );
    assert_eq!(
        one("year<=1970"),
        compare(Field::Year, Op::AtMost, vec![number(1970)])
    );
    assert_eq!(
        one("year>1970"),
        compare(Field::Year, Op::Greater, vec![number(1970)])
    );
    assert_eq!(
        one("year>=1970"),
        compare(Field::Year, Op::AtLeast, vec![number(1970)])
    );
    assert_eq!(
        one("year=1970..1979"),
        compare(
            Field::Year,
            Op::Equals,
            vec![Pattern::Range(Value::Number(1970), Value::Number(1979))]
        )
    );
    assert_eq!(
        one("genre=rock|metal"),
        compare(
            Field::Genre,
            Op::Contains,
            vec![text("rock"), text("metal")]
        )
    );
    let mut negated = compare(Field::Genre, Op::Contains, vec![text("christmas")]);
    negated.negated = true;
    assert_eq!(one("-genre=christmas"), negated);
    assert_eq!(
        one(r#"album="dark side""#),
        compare(Field::Album, Op::Contains, vec![text("dark side")])
    );
}

#[test]
fn terms_are_anded_and_spanned() {
    let query = parse("  floyd   year>=1970 ").unwrap();
    assert_eq!(query.terms.len(), 2);
    assert_eq!(query.spans, vec![2..7, 10..20]);
    assert_eq!(parse("").unwrap(), Query::default());
    assert_eq!(parse("   ").unwrap().terms, Vec::new());
}

#[test]
fn every_field_and_alias() {
    for (field, name, aliases) in FIELDS {
        let value = match field.kind() {
            FieldKind::Text => "x",
            FieldKind::Number => "1",
            FieldKind::Duration => "1:00",
        };
        for spelling in std::iter::once(name).chain(aliases.iter().copied()) {
            for spelling in [spelling.to_owned(), spelling.to_ascii_uppercase()] {
                let Term {
                    kind: TermKind::Compare { field: parsed, .. },
                    ..
                } = one(&format!("{spelling}={value}"))
                else {
                    panic!("{spelling}");
                };
                assert_eq!(parsed, field, "{spelling}");
            }
        }
        assert_eq!(Field::from_name(field.name()), Some(field));
    }
}

#[test]
fn numbers_and_durations() {
    assert_eq!(
        one("y==1975"),
        compare(Field::Year, Op::Equals, vec![number(1975)])
    );
    assert_eq!(
        one("n!=3"),
        compare(Field::Track, Op::NotEquals, vec![number(3)])
    );
    assert_eq!(
        one("br>=256"),
        compare(Field::Bitrate, Op::AtLeast, vec![number(256)])
    );
    assert_eq!(
        one("d>10:00"),
        compare(
            Field::Duration,
            Op::Greater,
            vec![Pattern::Value(Value::Duration(Duration::from_secs(600)))]
        )
    );
    assert_eq!(
        one("duration=3:00..4:30|1:00:00"),
        compare(
            Field::Duration,
            Op::Equals,
            vec![
                Pattern::Range(
                    Value::Duration(Duration::from_secs(180)),
                    Value::Duration(Duration::from_secs(270))
                ),
                Pattern::Value(Value::Duration(Duration::from_secs(3600))),
            ]
        )
    );
    assert_eq!(
        one("year=1970|1980..1985"),
        compare(
            Field::Year,
            Op::Equals,
            vec![
                number(1970),
                Pattern::Range(Value::Number(1980), Value::Number(1985)),
            ]
        )
    );
}

#[test]
fn quoting() {
    assert_eq!(one(r#""dark side""#), word("dark side"));
    assert_eq!(
        one(r#"t="a \"quoted\" title""#),
        compare(
            Field::Title,
            Op::Contains,
            vec![text(r#"a "quoted" title"#)]
        )
    );
    // Quotes keep operators, `|` and `-` as text.
    assert_eq!(one(r#""a=b""#), word("a=b"));
    assert_eq!(
        one(r#"genre="rock|pop"|jazz"#),
        compare(
            Field::Genre,
            Op::Contains,
            vec![text("rock|pop"), text("jazz")]
        )
    );
    assert_eq!(one(r#""-live""#), word("-live"));
    assert_eq!(
        one(r#"al="""#),
        compare(Field::Album, Op::Contains, vec![text("")])
    );
    // Ranges only split numbers and durations.
    assert_eq!(
        one("album=Vol..2"),
        compare(Field::Album, Op::Contains, vec![text("Vol..2")])
    );
    // A number can be quoted.
    assert_eq!(
        one(r#"year="1970""#),
        compare(Field::Year, Op::Equals, vec![number(1970)])
    );
}

#[test]
fn words_that_only_look_like_terms() {
    assert_eq!(one("wham!"), word("wham!"));
    assert_eq!(one("AC/DC"), word("AC/DC"));
    assert_eq!(one("c++=x"), word("c++=x"));
    assert_eq!(one("jay-z"), word("jay-z"));
    let mut negated = word("live");
    negated.negated = true;
    assert_eq!(one("-live"), negated);
}

#[test]
fn the_mockup_error() {
    let error = error("genre=rock yeer>1970");
    assert_eq!(error.span, 11..15);
    assert_eq!(
        error.to_string(),
        "unknown field 'yeer' — did you mean 'year'?"
    );
}

#[test]
fn errors_point_at_the_problem() {
    let cases: [(&str, std::ops::Range<usize>, &str); 14] = [
        ("genre=", 5..6, "missing a value after '='"),
        ("year>=", 4..6, "missing a value after '>='"),
        ("=rock", 0..1, "missing a field before '='"),
        ("-", 0..1, "'-' needs a term after it"),
        (r#""""#, 0..2, "empty quotes"),
        ("x genre=rock||metal", 13..14, "empty value"),
        ("genre=rock|", 10..11, "empty value"),
        ("year=19x0", 5..9, "'19x0' isn't a whole number"),
        ("year=-1", 5..7, "'-1' isn't a whole number"),
        ("d>4", 2..3, "'4' isn't a duration like 4:30 or 1:02:03"),
        ("year=1979..1970", 5..15, "the range starts after it ends"),
        (
            "year>1970|1980",
            5..14,
            "'>' takes a single value, not a range or a list",
        ),
        (
            "artist>abba",
            6..7,
            "'>' only works with numbers and durations: year, track, disc, bitrate, duration",
        ),
        (r#"title="open"#, 6..11, "unterminated quote"),
    ];
    for (input, span, message) in cases {
        let error = error(input);
        assert_eq!(
            (error.span.clone(), error.message.as_str()),
            (span, message),
            "{input}"
        );
        assert_eq!(error.suggestion, None, "{input}");
    }
}

#[test]
fn suggestions_for_unknown_fields() {
    assert_eq!(error("artst=x").suggestion.as_deref(), Some("artist"));
    assert_eq!(
        error("ALBUMARTST=x").suggestion.as_deref(),
        Some("albumartist")
    );
    assert_eq!(error("gnre=x").suggestion.as_deref(), Some("genre"));
    // A one-letter typo of an alias is too far to guess.
    assert_eq!(error("z=x").suggestion, None);
    assert_eq!(error("colour=red").suggestion, None);
}

#[test]
fn printing_is_canonical() {
    let query =
        parse(r#"FLOYD a=Rush  -g="hard rock"|metal  y==1970..1979 d<4:30 al=Vol..2 "a=b" "-x""#)
            .unwrap();
    assert_eq!(
        query.to_string(),
        r#"FLOYD artist=Rush -genre="hard rock"|metal year=1970..1979 duration<4:30 album="Vol..2" "a=b" "-x""#
    );
    assert_eq!(parse(&query.to_string()).unwrap(), query);
}

fn field() -> impl Strategy<Value = Field> {
    prop::sample::select(
        FIELDS
            .iter()
            .map(|(field, _, _)| *field)
            .collect::<Vec<_>>(),
    )
}

fn awkward_text() -> impl Strategy<Value = String> {
    "[a-zA-Z0-9 \"\\\\|=<>!.:\\-é東]{1,10}"
}

fn value(kind: FieldKind) -> BoxedStrategy<Value> {
    match kind {
        FieldKind::Text => awkward_text().prop_map(Value::Text).boxed(),
        FieldKind::Number => any::<u32>().prop_map(Value::Number).boxed(),
        FieldKind::Duration => (0..400_000_u64)
            .prop_map(|seconds| Value::Duration(Duration::from_secs(seconds)))
            .boxed(),
    }
}

fn pattern(kind: FieldKind) -> BoxedStrategy<Pattern> {
    let single = value(kind).prop_map(Pattern::Value);
    if kind == FieldKind::Text {
        return single.boxed();
    }
    prop_oneof![
        single,
        (value(kind), value(kind)).prop_map(|(a, b)| if a <= b {
            Pattern::Range(a, b)
        } else {
            Pattern::Range(b, a)
        }),
    ]
    .boxed()
}

fn term() -> impl Strategy<Value = Term> {
    let word = awkward_text().prop_map(TermKind::Word);
    let compare = field().prop_flat_map(|field| {
        let kind = field.kind();
        let ops = match kind {
            FieldKind::Text => vec![Op::Contains, Op::Equals, Op::NotContains],
            _ => vec![
                Op::Equals,
                Op::NotEquals,
                Op::Less,
                Op::AtMost,
                Op::Greater,
                Op::AtLeast,
            ],
        };
        (
            prop::sample::select(ops),
            prop::collection::vec(pattern(kind), 1..4),
        )
            .prop_map(move |(op, mut patterns)| {
                if matches!(op, Op::Less | Op::AtMost | Op::Greater | Op::AtLeast) {
                    // Comparisons take one value.
                    patterns.truncate(1);
                    if let Pattern::Range(low, _) = &patterns[0] {
                        patterns[0] = Pattern::Value(low.clone());
                    }
                }
                TermKind::Compare {
                    field,
                    op,
                    patterns,
                }
            })
    });
    (any::<bool>(), prop_oneof![word, compare]).prop_map(|(negated, kind)| Term { negated, kind })
}

proptest! {
    #[test]
    fn never_panics(input in "\\PC{0,40}") {
        let _ = parse(&input);
    }

    #[test]
    fn never_panics_on_filter_like_input(input in "[a-z =<>!|.:\"\\\\\\-0-9]{0,30}") {
        if let Err(error) = parse(&input) {
            prop_assert!(error.span.start <= error.span.end && error.span.end <= input.len());
            prop_assert!(input.is_char_boundary(error.span.start) && input.is_char_boundary(error.span.end));
        }
    }

    #[test]
    fn print_then_parse_gives_the_same_query(terms in prop::collection::vec(term(), 0..6)) {
        let query = Query { terms, spans: Vec::new() };
        let printed = query.to_string();
        let parsed = parse(&printed);
        prop_assert_eq!(parsed.as_ref().ok(), Some(&query), "{}", printed);
    }
}
