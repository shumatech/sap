// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Loading artwork for an [`ArtKey`].

use std::path::PathBuf;

use crate::model::ArtKey;

/// Why artwork couldn't be loaded. The UI shows the generic image either way; the error is
/// logged.
#[derive(Debug, thiserror::Error)]
pub enum ArtError {
    /// Reading a cover file or audio file failed.
    #[error("couldn't read artwork: {0}")]
    Io(#[from] std::io::Error),
    /// The file was read, but its artwork couldn't be extracted.
    #[error("couldn't read artwork: {0}")]
    Unreadable(String),
}

/// Loads artwork. Implemented by the library's art resolver (cover files, embedded art and a
/// thumbnail cache), and faked in tests. Called from the artwork worker, never the UI thread.
pub trait ArtProvider: Send + Sync {
    /// The encoded image (JPEG, PNG or WebP) for `key`, or `None` when there's no artwork, in
    /// which case the UI shows a built-in image. [`ArtKey::Generic`] keys are always `None`.
    ///
    /// # Errors
    ///
    /// When the artwork exists but can't be read.
    fn load(&self, key: &ArtKey) -> Result<Option<Vec<u8>>, ArtError>;

    /// The artwork for `key` as an image file, for what shows a file rather than bytes (a
    /// desktop's media controls), or `None` when there's none or no file of it. Called off the
    /// UI thread. None by default.
    ///
    /// # Errors
    ///
    /// When the artwork exists but can't be read.
    fn file(&self, key: &ArtKey) -> Result<Option<PathBuf>, ArtError> {
        let _ = key;
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AlbumId, GenericArt};

    /// A provider with one cover.
    struct OneCover;

    impl ArtProvider for OneCover {
        fn load(&self, key: &ArtKey) -> Result<Option<Vec<u8>>, ArtError> {
            match key {
                ArtKey::Album(AlbumId(1)) => Ok(Some(vec![0xFF, 0xD8])),
                ArtKey::Album(_) => Err(ArtError::Unreadable("truncated".to_owned())),
                _ => Ok(None),
            }
        }
    }

    #[test]
    fn providers_work_as_trait_objects() {
        let provider: &dyn ArtProvider = &OneCover;
        assert_eq!(
            provider.load(&ArtKey::Album(AlbumId(1))).unwrap(),
            Some(vec![0xFF, 0xD8])
        );
        assert!(
            provider
                .load(&ArtKey::Generic(GenericArt::Album))
                .unwrap()
                .is_none()
        );
        let error = provider.load(&ArtKey::Album(AlbumId(2))).unwrap_err();
        assert_eq!(error.to_string(), "couldn't read artwork: truncated");
    }
}
