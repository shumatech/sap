// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The filter parser on arbitrary text: it never panics, its spans can slice the input, and a
//! query that parses prints to text that parses back to the same query.

#![no_main]

use std::ops::Range;

use libfuzzer_sys::fuzz_target;
use sap_core::filter::parse;

fuzz_target!(|data: &[u8]| {
    // The filter is typed text, so only UTF-8 reaches the parser.
    let Ok(input) = std::str::from_utf8(data) else {
        return;
    };
    match parse(input) {
        Ok(query) => {
            assert_eq!(query.spans.len(), query.terms.len(), "a span per term");
            for span in &query.spans {
                assert_slices(input, span);
            }
            let printed = query.to_string();
            assert_eq!(
                parse(&printed).ok().as_ref(),
                Some(&query),
                "{input:?} printed as {printed:?}"
            );
        }
        Err(error) => assert_slices(input, &error.span),
    }
});

/// The UI highlights spans by slicing the input, which panics on a bad span.
fn assert_slices(input: &str, span: &Range<usize>) {
    assert!(
        input.get(span.clone()).is_some(),
        "span {span:?} can't slice {input:?}"
    );
}
