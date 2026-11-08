// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Mapping a track's channels to the device's.

#[cfg(test)]
mod tests;

/// −3 dB, the weight of a centre or surround channel folded into left and right.
const MINUS_3DB: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Where each channel of a track goes, for its channel count. Decoded channels come in the
/// standard WAV order (front left, front right, centre, LFE, back left, back right, side left,
/// side right), so the count says the layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Position {
    Left,
    Right,
    Centre,
    Lfe,
    /// A back or side channel on the left.
    SurroundLeft,
    /// A back or side channel on the right.
    SurroundRight,
    /// A single back channel.
    SurroundCentre,
}

/// The layout of `channels` channels, or `None` beyond 7.1.
fn layout(channels: u16) -> Option<&'static [Position]> {
    use Position::{Centre, Left, Lfe, Right, SurroundCentre, SurroundLeft, SurroundRight};
    Some(match channels {
        2 => &[Left, Right],
        3 => &[Left, Right, Centre],
        4 => &[Left, Right, SurroundLeft, SurroundRight],
        5 => &[Left, Right, Centre, SurroundLeft, SurroundRight],
        6 => &[Left, Right, Centre, Lfe, SurroundLeft, SurroundRight],
        7 => &[
            Left,
            Right,
            Centre,
            Lfe,
            SurroundCentre,
            SurroundLeft,
            SurroundRight,
        ],
        8 => &[
            Left,
            Right,
            Centre,
            Lfe,
            SurroundLeft,
            SurroundRight,
            SurroundLeft,
            SurroundRight,
        ],
        _ => return None,
    })
}

/// Converts interleaved frames from one channel count to another with a mixing matrix.
///
/// - Equal counts pass through.
/// - Mono plays on both left and right.
/// - Surround folds down to stereo: centre and surrounds at −3 dB, the LFE dropped, and each
///   side scaled so a full-scale signal on every channel doesn't clip.
/// - Stereo becomes mono as the average of left and right.
/// - A device with more channels gets the track's on its first ones (stereo on front left and
///   right), and silence on the rest.
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelMapper {
    from: usize,
    to: usize,
    /// `to` rows of `from` weights.
    matrix: Vec<f32>,
}

impl ChannelMapper {
    /// A mapper from `from` channels to `to` channels (both at least 1).
    #[must_use]
    pub fn new(from: u16, to: u16) -> Self {
        let (from, to) = (from.max(1), to.max(1));
        let (rows, columns) = (usize::from(to), usize::from(from));
        let mut matrix = vec![0.0; rows * columns];
        let mut set = |row: usize, column: usize, weight: f32| {
            matrix[row * columns + column] = weight;
        };
        if from == to {
            for channel in 0..rows {
                set(channel, channel, 1.0);
            }
        } else if from == 1 {
            // Mono on the front pair, or the only channel.
            for row in 0..rows.min(2) {
                set(row, 0, 1.0);
            }
        } else if to == 1 {
            let stereo = stereo_weights(from);
            for (column, (left, right)) in stereo.iter().enumerate() {
                set(0, column, (left + right) / 2.0);
            }
        } else if to == 2 || from > to {
            // Fold down to stereo, on the first two channels.
            for (column, (left, right)) in stereo_weights(from).iter().enumerate() {
                set(0, column, *left);
                set(1, column, *right);
            }
        } else {
            for channel in 0..columns {
                set(channel, channel, 1.0);
            }
        }
        Self {
            from: columns,
            to: rows,
            matrix,
        }
    }

    /// The track's channel count.
    #[must_use]
    pub fn from_channels(&self) -> u16 {
        u16::try_from(self.from).unwrap_or(u16::MAX)
    }

    /// The device's channel count.
    #[must_use]
    pub fn to_channels(&self) -> u16 {
        u16::try_from(self.to).unwrap_or(u16::MAX)
    }

    /// Whether frames pass through unchanged.
    #[must_use]
    pub fn is_identity(&self) -> bool {
        self.from == self.to
    }

    /// The weight of input channel `from` in output channel `to`.
    #[must_use]
    pub fn weight(&self, to: usize, from: usize) -> f32 {
        self.matrix[to * self.from + from]
    }

    /// Maps the whole frames of `input` and appends them to `output`.
    pub fn map(&self, input: &[f32], output: &mut Vec<f32>) {
        let frames = input.len() / self.from;
        if self.is_identity() {
            output.extend_from_slice(&input[..frames * self.from]);
            return;
        }
        output.reserve(frames * self.to);
        for frame in input.chunks_exact(self.from) {
            for row in self.matrix.chunks_exact(self.from) {
                output.push(row.iter().zip(frame).map(|(w, s)| w * s).sum());
            }
        }
    }
}

/// Each channel's (left, right) weights in a stereo fold-down, normalized so neither side can
/// exceed full scale. Channel counts beyond 7.1 keep their first two channels.
fn stereo_weights(channels: u16) -> Vec<(f32, f32)> {
    let Some(layout) = layout(channels) else {
        let mut weights = vec![(0.0, 0.0); usize::from(channels)];
        weights[0] = (1.0, 0.0);
        if let Some(right) = weights.get_mut(1) {
            *right = (0.0, 1.0);
        }
        return weights;
    };
    let mut weights: Vec<(f32, f32)> = layout
        .iter()
        .map(|position| match position {
            Position::Left => (1.0, 0.0),
            Position::Right => (0.0, 1.0),
            Position::Centre | Position::SurroundCentre => (MINUS_3DB, MINUS_3DB),
            Position::Lfe => (0.0, 0.0),
            Position::SurroundLeft => (MINUS_3DB, 0.0),
            Position::SurroundRight => (0.0, MINUS_3DB),
        })
        .collect();
    let left: f32 = weights.iter().map(|(left, _)| left).sum();
    let right: f32 = weights.iter().map(|(_, right)| right).sum();
    let scale = 1.0 / left.max(right).max(1.0);
    for (left, right) in &mut weights {
        *left *= scale;
        *right *= scale;
    }
    weights
}
