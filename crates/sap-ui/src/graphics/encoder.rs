// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Turning a decoded image into something to draw: a ratatui-image protocol, or [`TextArt`].

use image::DynamicImage;
use image::imageops::FilterType;
use ratatui::layout::Size;
use ratatui_image::picker::{Picker, ProtocolType};
use ratatui_image::protocol::Protocol;
use ratatui_image::{FontSize, Resize};

use super::caps::{Artwork, CellSize, ImageProtocol};
use super::text_art::{SymbolSet, TextArt};

/// Encoded artwork, ready to draw.
#[derive(Clone)]
pub enum EncodedArt {
    /// A real image.
    Image(Protocol),
    /// Block and sextant symbols.
    Text(TextArt),
}

/// Wraps ratatui-image's `Picker` for one image protocol and cell size.
///
/// Creating it inside tmux has a side effect: ratatui-image runs `tmux set -p allow-passthrough
/// on` for the current pane, and the setting stays on after sap exits. It can't be avoided with
/// ratatui-image 11.
#[derive(Clone)]
pub struct ImageRenderer {
    picker: Picker,
}

impl ImageRenderer {
    /// A renderer for `protocol` with cells of `cell` pixels.
    #[must_use]
    pub fn new(protocol: ImageProtocol, cell: CellSize) -> Self {
        #[expect(
            deprecated,
            reason = "ratatui-image's only constructor that takes a cell size without querying"
        )]
        let mut picker = Picker::from_fontsize(FontSize::new(cell.width, cell.height));
        picker.set_protocol_type(match protocol {
            ImageProtocol::Kitty => ProtocolType::Kitty,
            ImageProtocol::Iterm2 => ProtocolType::Iterm2,
            ImageProtocol::Sixel => ProtocolType::Sixel,
        });
        Self { picker }
    }

    /// Encodes `image`, already resized to the exact pixel box of `cols` × `rows` cells.
    ///
    /// # Errors
    ///
    /// When ratatui-image can't encode it.
    pub fn encode(&self, image: DynamicImage, cols: u16, rows: u16) -> Result<Protocol, String> {
        self.picker
            .new_protocol(image, Size::new(cols, rows), Resize::Fit(None))
            .map_err(|error| error.to_string())
    }
}

/// Everything the worker needs to encode for one artwork mode and cell size.
#[derive(Clone)]
pub(crate) enum Encoder {
    Image {
        renderer: ImageRenderer,
        cell: CellSize,
    },
    Text(SymbolSet),
}

impl Encoder {
    /// The encoder for a mode, or `None` for ASCII, which isn't encoded.
    pub(crate) fn new(artwork: Artwork, cell: CellSize) -> Option<Self> {
        match artwork {
            Artwork::Image(protocol) => Some(Self::Image {
                renderer: ImageRenderer::new(protocol, cell),
                cell,
            }),
            Artwork::Blocks => Some(Self::Text(SymbolSet::default())),
            Artwork::Ascii => None,
        }
    }

    /// The pixel size to draw `cols` × `rows` cells at.
    pub(crate) fn pixels(&self, cols: u16, rows: u16) -> (u32, u32) {
        match self {
            Self::Image { cell, .. } => (
                u32::from(cols) * u32::from(cell.width),
                u32::from(rows) * u32::from(cell.height),
            ),
            Self::Text(_) => (
                u32::from(cols) * super::text_art::SAMPLE_WIDTH,
                u32::from(rows) * super::text_art::SAMPLE_HEIGHT,
            ),
        }
    }

    /// Encodes `image`, which must already be [`Encoder::pixels`] in size.
    pub(crate) fn encode(
        &self,
        image: DynamicImage,
        cols: u16,
        rows: u16,
    ) -> Result<EncodedArt, String> {
        match self {
            Self::Image { renderer, .. } => {
                renderer.encode(image, cols, rows).map(EncodedArt::Image)
            }
            Self::Text(symbols) => Ok(EncodedArt::Text(TextArt::render(
                &image.to_rgb8(),
                *symbols,
            ))),
        }
    }
}

/// Crops `image` to its centered square, then resizes it to `width` × `height`. Covers that
/// aren't square lose their edges instead of being stretched.
pub(crate) fn fit(image: &DynamicImage, width: u32, height: u32) -> DynamicImage {
    let side = image.width().min(image.height());
    let square = image.crop_imm(
        (image.width() - side) / 2,
        (image.height() - side) / 2,
        side,
        side,
    );
    square.resize_exact(width, height, FilterType::Triangle)
}

#[cfg(test)]
mod tests {
    use image::{ImageBuffer, Rgb};

    use super::*;

    #[test]
    fn covers_are_cropped_to_a_square() {
        // Red on the left and right edges, blue in the middle square.
        let wide = DynamicImage::ImageRgb8(ImageBuffer::from_fn(300, 100, |x, _| {
            Rgb(if (100..200).contains(&x) {
                [0, 0, 255]
            } else {
                [255, 0, 0]
            })
        }));
        let fitted = fit(&wide, 20, 40).to_rgb8();
        assert_eq!(fitted.dimensions(), (20, 40));
        assert!(fitted.pixels().all(|pixel| pixel.0 == [0, 0, 255]));
    }

    #[test]
    fn pixel_boxes_follow_the_mode() {
        let cell = CellSize {
            width: 8,
            height: 18,
        };
        let image = Encoder::new(Artwork::Image(ImageProtocol::Sixel), cell).unwrap();
        assert_eq!(image.pixels(9, 4), (72, 72));
        let text = Encoder::new(Artwork::Blocks, cell).unwrap();
        assert_eq!(text.pixels(9, 4), (72, 96));
        assert!(Encoder::new(Artwork::Ascii, cell).is_none());
    }

    #[test]
    fn every_mode_encodes() {
        let cell = CellSize::ASSUMED;
        let image = DynamicImage::ImageRgb8(ImageBuffer::from_pixel(64, 64, Rgb([10, 200, 30])));
        for artwork in [
            Artwork::Image(ImageProtocol::Kitty),
            Artwork::Image(ImageProtocol::Sixel),
            Artwork::Image(ImageProtocol::Iterm2),
            Artwork::Blocks,
        ] {
            let encoder = Encoder::new(artwork, cell).unwrap();
            let (width, height) = encoder.pixels(8, 4);
            let result = encoder.encode(fit(&image, width, height), 8, 4);
            match (artwork, result) {
                (Artwork::Blocks, Ok(EncodedArt::Text(art))) => {
                    assert_eq!((art.cols(), art.rows()), (8, 4));
                }
                (Artwork::Image(_), Ok(EncodedArt::Image(_))) => {}
                (artwork, _) => panic!("{artwork:?} didn't encode"),
            }
        }
    }
}
