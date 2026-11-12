// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! [`ThumbCache`]: artwork shrunk once and kept on disk, least recently used first out.

use std::fmt::Write as _;
use std::fs;
use std::io::{self, Cursor, Read as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageReader};
use sap_core::ports::ArtError;
use sha2::{Digest as _, Sha256};

/// Thumbnails are at most this many pixels on a side: what sap-ui shrinks every cover to before
/// encoding it for the terminal.
pub const THUMB_MAX_SIDE: u32 = 640;

/// The default size limit of the cache (`library.art_cache_size`): about 2,000–4,000 covers.
pub const DEFAULT_CACHE_LIMIT: u64 = 200_000_000;

/// JPEG quality for thumbnails: indistinguishable at terminal sizes, and about 50–100 KB each.
const QUALITY: u8 = 85;

/// The extension of thumbnails. Other files in the directory are left alone.
const EXTENSION: &str = "jpg";

/// The prefix of a thumbnail being written.
const TEMPORARY: &str = ".tmp-";

/// A thumbnail used again is marked as recently used when it was last marked longer ago than
/// this, so that showing the same covers over and over doesn't write to the disk each time.
const TOUCH_AFTER: Duration = Duration::from_hours(1);

/// A temporary file older than this was left by a crash, and is deleted.
const STALE_TEMPORARY: Duration = Duration::from_hours(1);

/// Artwork shrunk to [`THUMB_MAX_SIDE`] and stored as JPEG, keyed by the source file's path,
/// mtime and size, so a changed file gets a new thumbnail. The source is an image file, or an
/// audio file whose embedded cover was extracted. After the first view, a cover is never read or
/// decoded at full size again, which matters most on a network share. Safe to delete.
///
/// The cache keeps to a size limit. A thumbnail's mtime records when it was last used; when a new
/// thumbnail takes the total over the limit, the least recently used are deleted until it's at
/// 90% of the limit, so eviction runs once per several new thumbnails rather than for each one.
/// The total is counted from the directory on the first write and kept up to date after that.
#[derive(Debug)]
pub struct ThumbCache {
    dir: PathBuf,
    limit: u64,
    /// The bytes of thumbnails on disk, once counted.
    used: Mutex<Option<u64>>,
}

/// A thumbnail on disk, as eviction sees it.
struct Entry {
    path: PathBuf,
    used: SystemTime,
    len: u64,
}

impl ThumbCache {
    /// A cache in `dir`, created when the first thumbnail is written, holding at most `limit`
    /// bytes. A limit of 0 keeps nothing.
    #[must_use]
    pub fn new(dir: impl Into<PathBuf>, limit: u64) -> Self {
        Self {
            dir: dir.into(),
            limit,
            used: Mutex::new(None),
        }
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
        match read_and_touch(&path) {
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

    /// Where the thumbnail of `source` is stored (whether it is yet or not).
    pub(crate) fn path_for(&self, source: &Path) -> Result<PathBuf, ArtError> {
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
        name.push('.');
        name.push_str(EXTENSION);
        Ok(self.dir.join(name))
    }

    /// Writes a thumbnail through a temporary file, so a reader never sees half of one, then
    /// evicts if the cache is over its limit.
    fn store(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        if self.limit == 0 {
            return Ok(());
        }
        fs::create_dir_all(&self.dir)?;
        let (temporary, mut file) = tempfile_in(&self.dir)?;
        io::Write::write_all(&mut file, bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)?;

        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        let total = match *used {
            Some(total) => total + bytes.len() as u64,
            // Counting the directory includes the new thumbnail.
            None => self.entries()?.iter().map(|entry| entry.len).sum(),
        };
        *used = Some(if total > self.limit {
            self.evict()?
        } else {
            total
        });
        Ok(())
    }

    /// Deletes the least recently used thumbnails until the cache is at 90% of its limit, and
    /// returns what's left.
    fn evict(&self) -> io::Result<u64> {
        let mut entries = self.entries()?;
        entries.sort_by_key(|entry| entry.used);
        let target = self.limit / 10 * 9;
        let mut total: u64 = entries.iter().map(|entry| entry.len).sum();
        let mut evicted = 0_usize;
        for entry in entries {
            if total <= target {
                break;
            }
            match fs::remove_file(&entry.path) {
                Ok(()) => {
                    total -= entry.len;
                    evicted += 1;
                }
                // Another sap evicted it.
                Err(error) if error.kind() == io::ErrorKind::NotFound => total -= entry.len,
                Err(error) => return Err(error),
            }
        }
        tracing::debug!(evicted, total, "trimmed the artwork cache");
        Ok(total)
    }

    /// The thumbnails on disk. Temporary files left by a crash are deleted on the way.
    fn entries(&self) -> io::Result<Vec<Entry>> {
        let now = SystemTime::now();
        let mut entries = Vec::new();
        for entry in fs::read_dir(&self.dir)? {
            let entry = entry?;
            let path = entry.path();
            let Ok(metadata) = entry.metadata() else {
                // Deleted meanwhile.
                continue;
            };
            if !metadata.is_file() {
                continue;
            }
            let used = metadata.modified().unwrap_or(UNIX_EPOCH);
            if entry.file_name().to_string_lossy().starts_with(TEMPORARY) {
                if now
                    .duration_since(used)
                    .is_ok_and(|age| age > STALE_TEMPORARY)
                {
                    let _ = fs::remove_file(&path);
                }
            } else if path.extension().is_some_and(|ext| ext == EXTENSION) {
                entries.push(Entry {
                    path,
                    used,
                    len: metadata.len(),
                });
            }
        }
        Ok(entries)
    }
}

/// A cached thumbnail's bytes, marking it as recently used.
fn read_and_touch(path: &Path) -> io::Result<Vec<u8>> {
    let mut file = fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let now = SystemTime::now();
    let stale = file
        .metadata()
        .and_then(|metadata| metadata.modified())
        .is_ok_and(|used| now.duration_since(used).is_ok_and(|age| age > TOUCH_AFTER));
    if stale && let Err(error) = file.set_modified(now) {
        // Only the eviction order suffers.
        tracing::debug!(path = %path.display(), %error, "couldn't mark a thumbnail as used");
    }
    Ok(bytes)
}

/// A new file in `dir` with a unique name.
fn tempfile_in(dir: &Path) -> io::Result<(PathBuf, fs::File)> {
    for attempt in 0..100_u32 {
        let path = dir.join(format!("{TEMPORARY}{}-{attempt}", std::process::id()));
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

#[cfg(test)]
mod tests;
