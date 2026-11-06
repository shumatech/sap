// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The Queue view's cursor and block selection, as positions in the queue.

use std::ops::RangeInclusive;

/// A cursor and a contiguous block of selected entries, from the anchor to the cursor. With no
/// block selected, the anchor is the cursor and the block is that one row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Selection {
    /// Where the block selection started.
    pub anchor: usize,
    /// The row with the cursor.
    pub cursor: usize,
}

impl Selection {
    /// Just the cursor, at `index`.
    #[must_use]
    pub fn at(index: usize) -> Self {
        Self {
            anchor: index,
            cursor: index,
        }
    }

    /// The selected positions, in order.
    #[must_use]
    pub fn range(self) -> RangeInclusive<usize> {
        self.anchor.min(self.cursor)..=self.anchor.max(self.cursor)
    }

    /// How many entries are selected.
    #[must_use]
    pub fn count(self) -> usize {
        self.anchor.abs_diff(self.cursor) + 1
    }

    /// The same selection with `delta` added to both ends.
    pub(crate) fn shifted(self, delta: isize) -> Self {
        Self {
            anchor: self.anchor.saturating_add_signed(delta),
            cursor: self.cursor.saturating_add_signed(delta),
        }
    }

    /// The same selection, adjusted for `count` entries inserted at `index`.
    pub(crate) fn after_insert(self, index: usize, count: usize) -> Self {
        let shift = |position: usize| {
            if position >= index {
                position + count
            } else {
                position
            }
        };
        Self {
            anchor: shift(self.anchor),
            cursor: shift(self.cursor),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_run_either_way() {
        assert_eq!(Selection::at(3).range(), 3..=3);
        assert_eq!(
            Selection {
                anchor: 5,
                cursor: 2
            }
            .range(),
            2..=5
        );
        assert_eq!(
            Selection {
                anchor: 2,
                cursor: 5
            }
            .count(),
            4
        );
        assert_eq!(Selection::at(0).count(), 1);
    }

    #[test]
    fn inserts_shift_what_follows() {
        let selection = Selection {
            anchor: 2,
            cursor: 4,
        };
        assert_eq!(
            selection.after_insert(3, 2),
            Selection {
                anchor: 2,
                cursor: 6
            }
        );
        assert_eq!(
            selection.after_insert(0, 1),
            Selection {
                anchor: 3,
                cursor: 5
            }
        );
        assert_eq!(selection.after_insert(5, 1), selection);
        assert_eq!(
            selection.shifted(-2),
            Selection {
                anchor: 0,
                cursor: 2
            }
        );
    }
}
