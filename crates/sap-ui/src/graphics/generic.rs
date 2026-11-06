// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The built-in images, drawn at whatever size is needed so they stay sharp: a record for albums
//! without art, a silhouette for artists, and a stack for the *All* entries.

use image::{DynamicImage, Rgb, RgbImage};
use sap_core::model::GenericArt;

const BACKGROUND: [f32; 3] = [42.0, 42.0, 48.0];
const SHAPE: [f32; 3] = [78.0, 78.0, 88.0];
const DETAIL: [f32; 3] = [112.0, 112.0, 124.0];

/// Subsamples per pixel side, for smooth edges.
const SUBSAMPLES: u32 = 4;

/// The built-in image for `kind`, `width` × `height` pixels. The picture is drawn in the largest
/// centered square, on a background that fills the rest.
#[must_use]
pub fn generic_image(kind: GenericArt, width: u32, height: u32) -> DynamicImage {
    let side = width.min(height).max(1);
    let left = (width - width.min(side)) / 2;
    let top = (height - height.min(side)) / 2;
    let shade = |x: f32, y: f32| match kind {
        GenericArt::Album => record(x, y),
        GenericArt::Artist => silhouette(x, y),
        GenericArt::Stack => stack(x, y),
    };
    let image = RgbImage::from_fn(width, height, |px, py| {
        let mut sum = [0.0_f32; 3];
        for sy in 0..SUBSAMPLES {
            for sx in 0..SUBSAMPLES {
                // The subsample's position in the square, from 0 to 1 on each side.
                let x = to_unit(px, sx, left, side);
                let y = to_unit(py, sy, top, side);
                let color = shade(x, y);
                for (sum, channel) in sum.iter_mut().zip(color) {
                    *sum += channel;
                }
            }
        }
        let samples = f32::from(u8::try_from(SUBSAMPLES * SUBSAMPLES).unwrap_or(u8::MAX));
        Rgb(sum.map(|channel| to_byte(channel / samples)))
    });
    DynamicImage::ImageRgb8(image)
}

#[expect(
    clippy::cast_precision_loss,
    reason = "image coordinates are far below f32's exact range"
)]
fn to_unit(pixel: u32, subsample: u32, offset: u32, side: u32) -> f32 {
    let position = (pixel as f32 - offset as f32) + (subsample as f32 + 0.5) / SUBSAMPLES as f32;
    position / side as f32
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 0–255 first"
)]
fn to_byte(channel: f32) -> u8 {
    channel.round().clamp(0.0, 255.0) as u8
}

fn distance(x: f32, y: f32, cx: f32, cy: f32) -> f32 {
    ((x - cx).powi(2) + (y - cy).powi(2)).sqrt()
}

/// A record: a disc with a label and a hole.
fn record(x: f32, y: f32) -> [f32; 3] {
    match distance(x, y, 0.5, 0.5) {
        r if r < 0.03 => BACKGROUND,
        r if r < 0.13 => DETAIL,
        // Grooves.
        r if r < 0.40 && (r * 60.0).fract() < 0.15 => [70.0, 70.0, 80.0],
        r if r < 0.40 => SHAPE,
        _ => BACKGROUND,
    }
}

/// A head and shoulders.
fn silhouette(x: f32, y: f32) -> [f32; 3] {
    let head = distance(x, y, 0.5, 0.36) < 0.16;
    let shoulders = y > 0.58 && distance(x, y / 1.3, 0.5, 1.0 / 1.3 + 0.02) < 0.34;
    if head || shoulders { SHAPE } else { BACKGROUND }
}

/// Three squares, stacked with an offset.
fn stack(x: f32, y: f32) -> [f32; 3] {
    let square =
        |left: f32, top: f32| (left..left + 0.5).contains(&x) && (top..top + 0.5).contains(&y);
    let border = |left: f32, top: f32| {
        square(left, top)
            && !((left + 0.04..left + 0.46).contains(&x) && (top + 0.04..top + 0.46).contains(&y))
    };
    // From front to back: the front square hides the ones behind it.
    for (index, offset) in [0.33_f32, 0.25, 0.17].into_iter().enumerate() {
        let corner = offset - 0.08;
        if square(corner, corner) {
            if border(corner, corner) {
                return DETAIL;
            }
            return if index == 0 { SHAPE } else { BACKGROUND };
        }
    }
    BACKGROUND
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(image: &DynamicImage, x: u32, y: u32) -> [u8; 3] {
        image.to_rgb8().get_pixel(x, y).0
    }

    #[test]
    fn images_have_the_requested_size() {
        for kind in [GenericArt::Album, GenericArt::Artist, GenericArt::Stack] {
            for (width, height) in [(1, 1), (80, 80), (90, 72), (60, 120)] {
                let image = generic_image(kind, width, height);
                assert_eq!((image.width(), image.height()), (width, height), "{kind:?}");
            }
        }
    }

    #[test]
    fn pictures_are_centered_on_the_background() {
        let background = BACKGROUND.map(to_byte);
        let album = generic_image(GenericArt::Album, 100, 100);
        assert_eq!(pixel(&album, 0, 0), background);
        assert_eq!(pixel(&album, 50, 50), background, "the hole");
        assert_eq!(pixel(&album, 50, 40), DETAIL.map(to_byte), "the label");
        let artist = generic_image(GenericArt::Artist, 100, 100);
        assert_eq!(pixel(&artist, 50, 36), SHAPE.map(to_byte), "the head");
        assert_eq!(pixel(&artist, 50, 95), SHAPE.map(to_byte), "the shoulders");
        assert_eq!(pixel(&artist, 5, 5), background);
        let stack = generic_image(GenericArt::Stack, 100, 100);
        assert_eq!(
            pixel(&stack, 50, 50),
            SHAPE.map(to_byte),
            "the front square"
        );
        assert_eq!(pixel(&stack, 1, 1), background);
    }

    #[test]
    fn drawing_is_deterministic() {
        let a = generic_image(GenericArt::Album, 64, 64);
        let b = generic_image(GenericArt::Album, 64, 64);
        assert_eq!(a.as_bytes(), b.as_bytes());
    }
}
