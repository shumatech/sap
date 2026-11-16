// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Turning tag values as written into `Track` fields: trimmed text, `3/12` number pairs, years
//! from dates, gains and flags.

/// The value without surrounding whitespace or NUL padding, or `None` when nothing is left.
pub(super) fn clean(value: &str) -> Option<String> {
    let value = value.trim_matches(|c: char| c.is_whitespace() || c == '\0');
    (!value.is_empty()).then(|| value.to_owned())
}

/// Several values shown as one: `Rock; Blues`. `None` when there are none.
pub(super) fn joined(values: &[String]) -> Option<String> {
    (!values.is_empty()).then(|| values.join("; "))
}

/// A track or disc number, with the total when it's written as `3/12`. Zero counts as missing.
pub(super) fn number_pair(value: &str) -> (Option<u32>, Option<u32>) {
    let (number, total) = value.split_once('/').unwrap_or((value, ""));
    (number_of(number), number_of(total))
}

/// A positive number, ignoring surrounding whitespace and leading zeros: `03` is 3.
pub(super) fn number_of(value: &str) -> Option<u32> {
    value.trim().parse().ok().filter(|&n| n > 0)
}

/// The year in a date: the first four digits of the first run of at least four, so `2001`,
/// `2001-08-27`, `20010827`, `27.08.2001` and `1983-05-25T07:00:00Z` all work.
pub(super) fn year_of(value: &str) -> Option<i32> {
    value
        .split(|c: char| !c.is_ascii_digit())
        .find(|run| run.len() >= 4)
        .and_then(|run| run[..4].parse().ok())
        .filter(|&year| year > 0)
}

/// A flag such as the compilation tag: `1`, any other non-zero number, `true` or `yes`.
pub(super) fn flag(value: &str) -> bool {
    let value = value.trim();
    value.parse::<i64>().map_or_else(
        |_| value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("yes"),
        |n| n != 0,
    )
}

/// A ReplayGain adjustment such as `-6.50 dB`, in dB.
pub(super) fn gain(value: &str) -> Option<f32> {
    let value = value.trim();
    let number = value
        .len()
        .checked_sub(2)
        .and_then(|end| value.get(end..))
        .filter(|unit| unit.eq_ignore_ascii_case("db"))
        .map_or(value, |_| &value[..value.len() - 2]);
    number
        .trim()
        .parse()
        .ok()
        .filter(|gain: &f32| gain.is_finite())
}

/// A ReplayGain peak such as `0.988525`: the loudest sample, linear. Anything but a positive
/// number is dropped.
pub(super) fn peak(value: &str) -> Option<f32> {
    value
        .trim()
        .parse()
        .ok()
        .filter(|peak: &f32| peak.is_finite() && *peak > 0.0)
}

/// An Opus `R128_*_GAIN` (RFC 7845): a Q7.8 integer gain to -23 LUFS, converted to a ReplayGain
/// adjustment, whose reference is 5 dB louder (-18 LUFS).
pub(super) fn r128_gain(value: &str) -> Option<f32> {
    value
        .trim()
        .parse::<i16>()
        .ok()
        .map(|q78| f32::from(q78) / 256.0 + 5.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_trimmed() {
        assert_eq!(clean("  Title \0").as_deref(), Some("Title"));
        assert_eq!(clean(" \0 "), None);
        assert_eq!(clean(""), None);
        assert_eq!(joined(&[]), None);
        assert_eq!(
            joined(&["Rock".to_owned(), "Blues".to_owned()]).as_deref(),
            Some("Rock; Blues")
        );
    }

    #[test]
    fn number_pairs() {
        assert_eq!(number_pair("3/12"), (Some(3), Some(12)));
        assert_eq!(number_pair(" 03 / 12 "), (Some(3), Some(12)));
        assert_eq!(number_pair("7"), (Some(7), None));
        assert_eq!(number_pair("/12"), (None, Some(12)));
        assert_eq!(number_pair("0/0"), (None, None));
        assert_eq!(number_pair("A1"), (None, None));
        assert_eq!(number_pair(""), (None, None));
    }

    #[test]
    fn years_from_dates() {
        assert_eq!(year_of("2001"), Some(2001));
        assert_eq!(year_of("2001-08-27"), Some(2001));
        assert_eq!(year_of("20010827"), Some(2001));
        assert_eq!(year_of("27.08.2001"), Some(2001));
        assert_eq!(year_of("1983-05-25T07:00:00Z"), Some(1983));
        assert_eq!(year_of("'99"), None);
        assert_eq!(year_of("0000"), None);
        assert_eq!(year_of(""), None);
    }

    #[test]
    fn flags() {
        assert!(flag("1"));
        assert!(flag(" 1 "));
        assert!(flag("TRUE"));
        assert!(flag("yes"));
        assert!(!flag("0"));
        assert!(!flag("false"));
        assert!(!flag(""));
    }

    #[test]
    fn gains() {
        assert_eq!(gain("-6.50 dB"), Some(-6.5));
        assert_eq!(gain("+2.25 DB"), Some(2.25));
        assert_eq!(gain("-7.25"), Some(-7.25));
        assert_eq!(gain("dB"), None);
        assert_eq!(gain("NaN dB"), None);
        assert_eq!(gain(""), None);
        assert_eq!(r128_gain("0"), Some(5.0));
        assert_eq!(r128_gain("-2560"), Some(-5.0));
        assert_eq!(r128_gain("x"), None);
    }

    #[test]
    fn peaks_are_positive_numbers() {
        assert_eq!(peak("0.988525"), Some(0.988_525));
        assert_eq!(peak(" 1.2 "), Some(1.2));
        for bad in ["", "0", "-0.5", "loud", "NaN", "inf"] {
            assert_eq!(peak(bad), None, "{bad:?}");
        }
    }
}
