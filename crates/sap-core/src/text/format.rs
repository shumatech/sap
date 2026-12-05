// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Durations, counts, sizes and relative times, formatted as the mockups in DESIGN.md show them.

use std::time::{Duration, SystemTime};

const MINUTE: u64 = 60;
const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;
const YEAR: u64 = 365 * DAY;

/// A track length or position as a clock time: `2:41`, `46:46`, `1:02:03`.
///
/// Partial seconds are dropped, so an elapsed time and a total agree on the last second.
#[must_use]
pub fn fmt_duration(duration: Duration) -> String {
    let seconds = duration.as_secs();
    let (hours, minutes, seconds) = (seconds / HOUR, seconds / MINUTE % 60, seconds % MINUTE);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// The total length of an album, playlist or queue: a clock time under an hour (`46:46`), then
/// hours and minutes (`1h 42m`, `11h 52m`).
#[must_use]
pub fn fmt_total(duration: Duration) -> String {
    let seconds = duration.as_secs();
    if seconds < HOUR {
        fmt_duration(duration)
    } else {
        format!("{}h {:02}m", seconds / HOUR, seconds / MINUTE % 60)
    }
}

/// A count with thousands separators: `4,102`.
#[must_use]
pub fn fmt_count(count: u64) -> String {
    let digits = count.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// A count and a noun in the right number: `1 track`, `4,102 tracks`.
#[must_use]
pub fn count_noun(count: u64, singular: &str, plural: &str) -> String {
    let noun = if count == 1 { singular } else { plural };
    format!("{} {noun}", fmt_count(count))
}

/// A size in decimal units, to two or three significant figures: `512 B`, `4.2 GB`, `182 GB`.
#[must_use]
pub fn fmt_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["KB", "MB", "GB", "TB", "PB", "EB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let bytes = u128::from(bytes);
    let mut divisor = 1u128;
    for unit in UNITS {
        divisor *= 1000;
        let tenths = (bytes * 10 + divisor / 2) / divisor;
        if tenths < 100 {
            return format!("{}.{} {unit}", tenths / 10, tenths % 10);
        }
        let whole = (bytes + divisor / 2) / divisor;
        if whole < 1000 || unit == "EB" {
            return format!("{whole} {unit}");
        }
    }
    unreachable!("the last unit always returns")
}

/// A size in binary units to three significant figures, as `mediainfo` gives it: `812 B`,
/// `9.93 MiB`, `16.9 KiB`, `157 KiB`.
#[must_use]
pub fn fmt_binary_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let bytes = u128::from(bytes);
    let mut divisor = 1u128;
    for unit in UNITS {
        divisor *= 1024;
        let hundredths = (bytes * 100 + divisor / 2) / divisor;
        if hundredths < 1000 {
            return format!("{}.{:02} {unit}", hundredths / 100, hundredths % 100);
        }
        let tenths = (bytes * 10 + divisor / 2) / divisor;
        if tenths < 1000 {
            return format!("{}.{} {unit}", tenths / 10, tenths % 10);
        }
        let whole = (bytes + divisor / 2) / divisor;
        if whole < 1024 || unit == "EiB" {
            return format!("{whole} {unit}");
        }
    }
    unreachable!("the last unit always returns")
}

/// How long ago `then` was, as of `now`: `just now`, `5 minutes ago`, `yesterday`, `3 days ago`,
/// `2 weeks ago`, `4 months ago`, `2 years ago`.
///
/// It goes by elapsed time, not calendar days: `yesterday` means 24 to 48 hours ago. A time after
/// `now` (a clock that moved backwards) is `just now`.
#[must_use]
pub fn fmt_relative_time(then: SystemTime, now: SystemTime) -> String {
    let seconds = now
        .duration_since(then)
        .map_or(0, |elapsed| elapsed.as_secs());
    match seconds {
        s if s < MINUTE => "just now".to_owned(),
        s if s < HOUR => ago(s / MINUTE, "minute"),
        s if s < DAY => ago(s / HOUR, "hour"),
        s if s < 2 * DAY => "yesterday".to_owned(),
        s if s < 7 * DAY => ago(s / DAY, "day"),
        // Up to "4 weeks ago", so a month is never shown as "0 months".
        s if s < 31 * DAY => ago(s / (7 * DAY), "week"),
        s if s < YEAR => ago(s * 12 / YEAR, "month"),
        s => ago(s / YEAR, "year"),
    }
}

/// A gain in dB to one decimal, signed, with a real minus sign: `−6.5 dB`, `+1.2 dB`, `0.0 dB`.
#[must_use]
pub fn fmt_gain(db: f32) -> String {
    let tenths = (db * 10.0).round();
    let sign = if tenths < 0.0 {
        "\u{2212}"
    } else if tenths > 0.0 {
        "+"
    } else {
        ""
    };
    format!("{sign}{:.1} dB", tenths.abs() / 10.0)
}

fn ago(count: u64, unit: &str) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {unit}{plural} ago")
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn secs(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    proptest! {
        /// The Queue view sizes its time column from the longest length alone.
        #[test]
        fn a_longer_duration_is_never_narrower(a in 0u64..400_000, b in 0u64..400_000) {
            let (shorter, longer) = (a.min(b), a.max(b));
            prop_assert!(
                fmt_duration(secs(shorter)).len() <= fmt_duration(secs(longer)).len()
            );
        }
    }

    #[test]
    fn binary_sizes_have_three_figures() {
        assert_eq!(fmt_binary_bytes(0), "0 B");
        assert_eq!(fmt_binary_bytes(1023), "1023 B");
        assert_eq!(fmt_binary_bytes(1024), "1.00 KiB");
        assert_eq!(fmt_binary_bytes(17_306), "16.9 KiB");
        assert_eq!(fmt_binary_bytes(10_234), "9.99 KiB");
        assert_eq!(fmt_binary_bytes(10_235), "10.0 KiB");
        assert_eq!(fmt_binary_bytes(160_768), "157 KiB");
        assert_eq!(
            fmt_binary_bytes(1_048_064),
            "1.00 MiB",
            "1023.5 KiB rounds up a unit"
        );
        assert_eq!(fmt_binary_bytes(10_412_359), "9.93 MiB");
        assert_eq!(fmt_binary_bytes(u64::MAX), "16.0 EiB");
    }

    #[test]
    fn gains() {
        assert_eq!(fmt_gain(-6.5), "\u{2212}6.5 dB");
        assert_eq!(fmt_gain(1.24), "+1.2 dB");
        assert_eq!(fmt_gain(-0.04), "0.0 dB");
        assert_eq!(fmt_gain(0.0), "0.0 dB");
        assert_eq!(fmt_gain(-12.06), "\u{2212}12.1 dB");
    }

    #[test]
    fn clock_times() {
        assert_eq!(fmt_duration(Duration::ZERO), "0:00");
        assert_eq!(fmt_duration(Duration::from_millis(161_999)), "2:41");
        assert_eq!(fmt_duration(secs(59 * 60 + 59)), "59:59");
        assert_eq!(fmt_duration(secs(HOUR)), "1:00:00");
        assert_eq!(fmt_duration(secs(HOUR + 2 * 60 + 3)), "1:02:03");
        assert_eq!(fmt_duration(secs(100 * HOUR)), "100:00:00");
    }

    #[test]
    fn totals() {
        assert_eq!(fmt_total(secs(46 * 60 + 46)), "46:46");
        assert_eq!(fmt_total(secs(HOUR - 1)), "59:59");
        assert_eq!(fmt_total(secs(HOUR)), "1h 00m");
        assert_eq!(fmt_total(secs(HOUR + 42 * 60 + 59)), "1h 42m");
        assert_eq!(fmt_total(secs(4 * HOUR + 5 * 60)), "4h 05m");
        assert_eq!(fmt_total(secs(11 * HOUR + 52 * 60)), "11h 52m");
    }

    #[test]
    fn counts() {
        assert_eq!(fmt_count(0), "0");
        assert_eq!(fmt_count(999), "999");
        assert_eq!(fmt_count(1000), "1,000");
        assert_eq!(fmt_count(4102), "4,102");
        assert_eq!(fmt_count(1_234_567), "1,234,567");
        assert_eq!(fmt_count(u64::MAX), "18,446,744,073,709,551,615");
        assert_eq!(count_noun(0, "track", "tracks"), "0 tracks");
        assert_eq!(count_noun(1, "track", "tracks"), "1 track");
        assert_eq!(count_noun(6321, "track", "tracks"), "6,321 tracks");
    }

    #[test]
    fn sizes() {
        assert_eq!(fmt_bytes(0), "0 B");
        assert_eq!(fmt_bytes(999), "999 B");
        assert_eq!(fmt_bytes(1000), "1.0 KB");
        assert_eq!(fmt_bytes(9_949), "9.9 KB");
        assert_eq!(fmt_bytes(9_950), "10 KB");
        assert_eq!(fmt_bytes(999_499), "999 KB");
        assert_eq!(fmt_bytes(999_600), "1.0 MB");
        assert_eq!(fmt_bytes(4_200_000_000), "4.2 GB");
        assert_eq!(fmt_bytes(182_000_000_000), "182 GB");
        assert_eq!(fmt_bytes(u64::MAX), "18 EB");
    }

    #[test]
    fn relative_times() {
        let now = SystemTime::UNIX_EPOCH + secs(100 * YEAR);
        let at = |seconds_ago: u64| fmt_relative_time(now - secs(seconds_ago), now);
        assert_eq!(at(0), "just now");
        assert_eq!(at(59), "just now");
        assert_eq!(at(60), "1 minute ago");
        assert_eq!(at(HOUR - 1), "59 minutes ago");
        assert_eq!(at(HOUR), "1 hour ago");
        assert_eq!(at(DAY - 1), "23 hours ago");
        assert_eq!(at(DAY), "yesterday");
        assert_eq!(at(2 * DAY - 1), "yesterday");
        assert_eq!(at(2 * DAY), "2 days ago");
        assert_eq!(at(3 * DAY), "3 days ago");
        assert_eq!(at(7 * DAY), "1 week ago");
        assert_eq!(at(14 * DAY), "2 weeks ago");
        assert_eq!(at(30 * DAY), "4 weeks ago");
        assert_eq!(at(31 * DAY), "1 month ago");
        assert_eq!(at(YEAR - 1), "11 months ago");
        assert_eq!(at(YEAR), "1 year ago");
        assert_eq!(at(3 * YEAR), "3 years ago");
        // A time in the future.
        assert_eq!(fmt_relative_time(now + secs(10), now), "just now");
    }
}
