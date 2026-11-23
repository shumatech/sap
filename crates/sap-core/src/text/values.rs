// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Several values of one tag as shown outside the Edit dialogs (DESIGN.md §3.6, *Multiple
//! values*): joined with a spaced slash, `Rock / Blues`, which keeps them together in a line of
//! ` · ` fields and leaves a name with a comma (*Earth, Wind & Fire*) whole.

/// What joins several values on screen.
pub const SHOWN_JOINED: &str = " / ";

/// What joins several values in a text field read from the tags: `Track::artist` holds
/// `Daft Punk; Pharrell Williams`.
const TAG_JOINED: &str = "; ";

/// The first `limit` of `values` joined to show, and how many were left out.
#[must_use]
pub fn shown_values<S: AsRef<str>>(values: &[S], limit: usize) -> (String, usize) {
    let shown: Vec<&str> = values.iter().take(limit).map(AsRef::as_ref).collect();
    (shown.join(SHOWN_JOINED), values.len() - shown.len())
}

/// `+2` for two values left out; `None` for none.
#[must_use]
pub fn more_values(left_out: usize) -> Option<String> {
    (left_out > 0).then(|| format!("+{left_out}"))
}

/// The first `limit` of `values` as one field of a line, `+N` after them for the rest:
/// `Rock / Classic Rock +1`. `None` when there are none.
#[must_use]
pub fn values_field<S: AsRef<str>>(values: &[S], limit: usize) -> Option<String> {
    let (shown, left_out) = shown_values(values, limit);
    if shown.is_empty() {
        return None;
    }
    Some(match more_values(left_out) {
        Some(more) => format!("{shown} {more}"),
        None => shown,
    })
}

/// A text field read from the tags, its values joined to show: `Daft Punk / Pharrell
/// Williams`.
#[must_use]
pub fn shown_joined(text: &str) -> String {
    text.split(TAG_JOINED)
        .collect::<Vec<_>>()
        .join(SHOWN_JOINED)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GENRES: [&str; 5] = [
        "Rock",
        "Blues-Rock",
        "Hard Rock",
        "Classic Rock",
        "Heavy Metal",
    ];

    #[test]
    fn values_are_joined_with_a_spaced_slash_up_to_a_limit() {
        assert_eq!(
            shown_values(&GENRES, 3),
            ("Rock / Blues-Rock / Hard Rock".to_owned(), 2)
        );
        assert_eq!(shown_values(&GENRES[..1], 3), ("Rock".to_owned(), 0));
        assert_eq!(shown_values::<&str>(&[], 3), (String::new(), 0));
        assert_eq!(more_values(2).as_deref(), Some("+2"));
        assert_eq!(more_values(0), None);
    }

    #[test]
    fn a_field_says_how_many_were_left_out() {
        assert_eq!(
            values_field(&GENRES, 2).as_deref(),
            Some("Rock / Blues-Rock +3")
        );
        assert_eq!(
            values_field(&GENRES[..2], 2).as_deref(),
            Some("Rock / Blues-Rock")
        );
        assert_eq!(values_field(&GENRES, 1).as_deref(), Some("Rock +4"));
        assert_eq!(values_field::<&str>(&[], 2), None);
    }

    #[test]
    fn a_joined_tag_field_is_shown_with_slashes() {
        assert_eq!(
            shown_joined("Earth, Wind & Fire; The Emotions"),
            "Earth, Wind & Fire / The Emotions"
        );
        assert_eq!(shown_joined("AC/DC"), "AC/DC");
    }
}
