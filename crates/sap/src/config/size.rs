// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! [`ByteSize`]: a size in the config, such as `"200 MB"`.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A number of bytes, written with a unit: `B`, `KB`, `MB` and `GB` (powers of 1000) or `KiB`,
/// `MiB` and `GiB` (powers of 1024), in any case, with or without a space. A bare number is bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ByteSize(pub u64);

/// The units, largest first within each kind, as they're written back.
const UNITS: [(&str, u64); 7] = [
    ("GB", 1_000_000_000),
    ("MB", 1_000_000),
    ("KB", 1_000),
    ("GiB", 1 << 30),
    ("MiB", 1 << 20),
    ("KiB", 1 << 10),
    ("B", 1),
];

/// Why a size didn't parse.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid size {0:?}: expected a whole number and a unit, such as \"200 MB\"")]
pub struct InvalidSize(String);

impl FromStr for ByteSize {
    type Err = InvalidSize;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || InvalidSize(text.to_owned());
        let text = text.trim();
        let digits = text
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(text.len());
        let (number, unit) = text.split_at(digits);
        let number: u64 = number.parse().map_err(|_| invalid())?;
        let unit = unit.trim_start();
        let multiplier = if unit.is_empty() {
            1
        } else {
            UNITS
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(unit))
                .map(|&(_, multiplier)| multiplier)
                .ok_or_else(invalid)?
        };
        number.checked_mul(multiplier).map(Self).ok_or_else(invalid)
    }
}

impl fmt::Display for ByteSize {
    /// The largest unit that divides the size exactly, preferring powers of 1000.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (name, multiplier) = UNITS
            .iter()
            .find(|&&(_, multiplier)| self.0 != 0 && self.0.is_multiple_of(multiplier))
            .copied()
            .unwrap_or(("B", 1));
        write!(f, "{} {name}", self.0 / multiplier)
    }
}

impl Serialize for ByteSize {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for ByteSize {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(text: &str) -> u64 {
        text.parse::<ByteSize>()
            .unwrap_or_else(|error| panic!("{error}"))
            .0
    }

    #[test]
    fn sizes_parse_with_any_unit_case_and_spacing() {
        assert_eq!(size("200 MB"), 200_000_000);
        assert_eq!(size("200mb"), 200_000_000);
        assert_eq!(size(" 1 GB "), 1_000_000_000);
        assert_eq!(size("512 KiB"), 524_288);
        assert_eq!(size("2GiB"), 2 << 30);
        assert_eq!(size("3 MiB"), 3 << 20);
        assert_eq!(size("10 kb"), 10_000);
        assert_eq!(size("100 B"), 100);
        assert_eq!(size("4096"), 4096, "bare numbers are bytes");
        assert_eq!(size("0"), 0);
    }

    #[test]
    fn bad_sizes_are_errors() {
        for bad in [
            "",
            "MB",
            "1.5 GB",
            "-1 MB",
            "200 TB",
            "200 M B",
            "99999999999 GB",
        ] {
            assert!(bad.parse::<ByteSize>().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn sizes_are_written_in_the_largest_exact_unit() {
        for (bytes, text) in [
            (200_000_000, "200 MB"),
            (1_500_000_000, "1500 MB"),
            (2 << 30, "2 GiB"),
            (3072, "3 KiB"),
            (1001, "1001 B"),
            (0, "0 B"),
        ] {
            assert_eq!(ByteSize(bytes).to_string(), text);
            assert_eq!(size(text), bytes, "{text} reads back");
        }
    }
}
