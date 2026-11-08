// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! [`ThumbCache`]: artwork shrunk once and kept on disk.

use std::fmt::Write as _;
use std::fs;
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageReader};
use sap_core::ports::ArtError;
use sha2::{Digest as _, Sha256};

/// Thumbnails are at most this many pixels on a side: what sap-ui shrinks every cover to before
/// encoding it for the terminal.
pub const THUMB_MAX_SIDE: u32 = 640;

/// JPEG quality for thumbnails: indistinguishable at terminal sizes, and about 50–100 KB each.
const QUALITY: u8 = 85;

/// Artwork shrunk to [`THUMB_MAX_SIDE`] and stored as JPEG, keyed by the source file's path,
/// mtime and size, so a changed file gets a new thumbnail. The source is an image file, or an
/// audio file whose embedded cover was extracted. After the first view, a cover is never read or
/// decoded at full size again, which matters most on a network share. Safe to delete.
#[derive(Debug, Clone)]
pub struct ThumbCache {
    dir: PathBuf,
}

impl ThumbCache {
    /// A cache in `dir`, created when the first thumbnail is written.
    #[must_use]
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// The thumbnail for `source`. On a miss, `load` supplies the full-size image (the file's
    /// bytes, or the audio file's embedded cover), which is decoded, shrunk and stored.
    ///
    /// # Errors
    ///
    /// `source` can't be read, or the image doesn't decode. `Ok(None)` means `load` found no image.
    pub fn get(
        &self,
        source: &Path,
        load: impl FnOnce() -> Result<Option<Vec<u8>>, ArtError>,
    ) -> Result<Option<Vec<u8>>, ArtError> {
        let path = self.path_for(source)?;
        match fs::read(&path) {
            Ok(bytes) => return Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let Some(original) = load()? else {
            return Ok(None);
        };
        let thumbnail = shrink(&original)?;
        if let Err(error) = self.store(&path, &thumbnail) {
            // Still usable; it's made again next time.
            tracing::warn!(path = %path.display(), %error, "couldn't cache a thumbnail");
        }
        Ok(Some(thumbnail))
    }

    /// Where the thumbnail of `source` is stored.
    fn path_for(&self, source: &Path) -> Result<PathBuf, ArtError> {
        let metadata = fs::metadata(source)?;
        let modified = metadata
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let mut hash = Sha256::new();
        hash.update(source.as_os_str().as_encoded_bytes());
        hash.update(modified.to_le_bytes());
        hash.update(metadata.len().to_le_bytes());
        let mut name = String::with_capacity(36);
        for byte in hash.finalize().iter().take(16) {
            // Writing to a String can't fail.
            let _ = write!(name, "{byte:02x}");
        }
        name.push_str(".jpg");
        Ok(self.dir.join(name))
    }

    /// Writes a thumbnail through a temporary file, so a reader never sees half of one.
    fn store(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let mut temporary = tempfile_in(&self.dir)?;
        io::Write::write_all(&mut temporary.1, bytes)?;
        temporary.1.sync_all()?;
        drop(temporary.1);
        fs::rename(&temporary.0, path)
    }
}

/// A new file in `dir` with a unique name.
fn tempfile_in(dir: &Path) -> io::Result<(PathBuf, fs::File)> {
    for attempt in 0..100_u32 {
        let path = dir.join(format!(".tmp-{}-{attempt}", std::process::id()));
        match fs::File::options().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::from(io::ErrorKind::AlreadyExists))
}

/// The image decoded, shrunk to [`THUMB_MAX_SIDE`] and encoded as JPEG.
fn shrink(original: &[u8]) -> Result<Vec<u8>, ArtError> {
    let unreadable = |error: image::ImageError| ArtError::Unreadable(error.to_string());
    let image = ImageReader::new(Cursor::new(original))
        .with_guessed_format()?
        .decode()
        .map_err(unreadable)?;
    let image = if image.width().max(image.height()) > THUMB_MAX_SIDE {
        image.resize(THUMB_MAX_SIDE, THUMB_MAX_SIDE, FilterType::Triangle)
    } else {
        image
    };
    // JPEG has no alpha; transparent covers are rare.
    let rgb = DynamicImage::ImageRgb8(image.to_rgb8());
    let mut jpeg = Vec::new();
    rgb.write_with_encoder(JpegEncoder::new_with_quality(&mut jpeg, QUALITY))
        .map_err(unreadable)?;
    Ok(jpeg)
}
