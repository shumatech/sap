// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Where music comes from (DESIGN.md §4.10): listing and reading a source's items, and opening
//! them for playback. v1 has folders; the rest of the app only sees these traits.

use std::error::Error;
use std::fmt;
use std::io::{self, Read, Seek};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use crate::model::{Locator, Track};

/// What the UI may offer for a source's tracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent capabilities, as DESIGN.md §4.10 lists them"
)]
pub struct Capabilities {
    /// Files can be deleted.
    pub can_delete: bool,
    /// Changes can be watched for, instead of only found by rescanning.
    pub can_watch: bool,
    /// Streams can seek.
    pub seekable: bool,
    /// Durations are known before playing.
    pub known_durations: bool,
    /// Tracks stay playable without a network.
    pub offline_ok: bool,
}

/// What a source is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceInfo {
    /// The kind, such as `folder`, as stored in the database.
    pub kind: &'static str,
    /// The path or URI.
    pub location: String,
    /// What the UI may offer.
    pub capabilities: Capabilities,
}

/// How a rescan tells that an item changed: a different token means the tags are read again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChangeToken {
    /// The size in bytes.
    pub size: u64,
    /// When it was last modified.
    pub modified: SystemTime,
}

/// One item in a source's listing.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourceItem {
    /// Where it lives.
    pub locator: Locator,
    /// Its change token.
    pub token: ChangeToken,
}

/// Why a listing skipped something.
#[derive(Debug)]
pub enum SkipReason {
    /// It couldn't be read: no permission, a dangling link, or an I/O error.
    Unreadable(io::Error),
    /// A link leads to a directory already listed, such as a loop back to a parent.
    AlreadyListed,
    /// The path isn't valid UTF-8, so it can't be stored.
    NotUtf8,
}

impl fmt::Display for SkipReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable(error) => write!(f, "unreadable: {error}"),
            Self::AlreadyListed => f.write_str("a link to a directory already listed"),
            Self::NotUtf8 => f.write_str("the path isn't UTF-8"),
        }
    }
}

/// Something a listing skipped: logged, and counted in the scan summary.
#[derive(Debug)]
pub struct Skipped {
    /// The path or URI, for the log. Lossy when it isn't UTF-8.
    pub location: String,
    /// Why.
    pub reason: SkipReason,
}

/// Everything a source holds.
#[derive(Debug, Default)]
pub struct Listing {
    /// The items, in a stable order.
    pub items: Vec<SourceItem>,
    /// What couldn't be listed.
    pub skipped: Vec<Skipped>,
}

/// Why a source operation failed.
#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    /// The source itself can't be reached: an unmounted drive, a deleted folder, a server down.
    #[error("{location} isn't available")]
    Unavailable {
        /// The path or URI.
        location: String,
        /// The underlying error.
        source: io::Error,
    },
    /// The operation was cancelled through its [`CancelToken`].
    #[error("cancelled")]
    Cancelled,
    /// One item couldn't be read or opened.
    #[error("couldn't read {location}")]
    Item {
        /// The item's path or URI.
        location: String,
        /// The underlying error.
        source: Box<dyn Error + Send + Sync>,
    },
}

/// Lists and reads a source's items. Implemented by each source kind (`FolderSource` in v1),
/// and faked in tests.
pub trait SourceProvider: Send + Sync {
    /// What the source is.
    fn info(&self) -> SourceInfo;

    /// Every item, with its change token. Items that can't be listed are skipped and reported,
    /// not fatal.
    ///
    /// # Errors
    ///
    /// [`SourceError::Unavailable`] when the source can't be reached at all, and
    /// [`SourceError::Cancelled`] when `cancel` fires.
    fn list(&self, cancel: &CancelToken) -> Result<Listing, SourceError>;

    /// An item's tags and audio properties.
    ///
    /// # Errors
    ///
    /// [`SourceError::Item`] when the item can't be read or isn't audio.
    fn read(&self, item: &Locator) -> Result<Track, SourceError>;
}

/// A track's bytes for the decoder: shaped like symphonia's `MediaSource`, so adapting it is
/// trivial. A stream that can't seek returns an error from `seek`, and says so in
/// [`MediaStream::is_seekable`].
pub trait MediaStream: Read + Seek + Send + Sync {
    /// Whether `seek` works. When it doesn't, seeking is disabled for the track.
    fn is_seekable(&self) -> bool;

    /// The length in bytes, if known.
    fn byte_len(&self) -> Option<u64>;
}

/// Opens tracks for playback. The audio engine never opens files itself, so it works unchanged
/// for sources that aren't folders.
pub trait StreamOpener: Send + Sync {
    /// Opens `locator`.
    ///
    /// # Errors
    ///
    /// [`SourceError::Item`] when it can't be opened.
    fn open(&self, locator: &Locator) -> Result<Box<dyn MediaStream>, SourceError>;
}

/// Asks a long operation, such as a scan, to stop. Clones share the flag.
#[derive(Debug, Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// A token that hasn't been cancelled.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks every holder to stop.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Whether [`CancelToken::cancel`] was called.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// `Err(SourceError::Cancelled)` once cancelled, for `?` in loops.
    ///
    /// # Errors
    ///
    /// When cancelled.
    pub fn check(&self) -> Result<(), SourceError> {
        if self.is_cancelled() {
            Err(SourceError::Cancelled)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::path::PathBuf;

    use super::*;
    use crate::model::{AudioProperties, Codec};

    #[test]
    fn cancel_tokens_share_their_flag() {
        let token = CancelToken::new();
        let clone = token.clone();
        assert!(!clone.is_cancelled());
        assert!(clone.check().is_ok());
        token.cancel();
        assert!(clone.is_cancelled());
        assert!(matches!(clone.check(), Err(SourceError::Cancelled)));
    }

    /// A source holding one in-memory track.
    struct Memory(Vec<u8>);

    struct Bytes(Cursor<Vec<u8>>);

    impl Read for Bytes {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.0.read(buf)
        }
    }

    impl Seek for Bytes {
        fn seek(&mut self, pos: io::SeekFrom) -> io::Result<u64> {
            self.0.seek(pos)
        }
    }

    impl MediaStream for Bytes {
        fn is_seekable(&self) -> bool {
            true
        }

        fn byte_len(&self) -> Option<u64> {
            u64::try_from(self.0.get_ref().len()).ok()
        }
    }

    fn locator() -> Locator {
        Locator::File(PathBuf::from("/memory/a.flac"))
    }

    impl SourceProvider for Memory {
        fn info(&self) -> SourceInfo {
            SourceInfo {
                kind: "memory",
                location: "memory:".to_owned(),
                capabilities: Capabilities {
                    can_delete: false,
                    can_watch: false,
                    seekable: true,
                    known_durations: true,
                    offline_ok: true,
                },
            }
        }

        fn list(&self, cancel: &CancelToken) -> Result<Listing, SourceError> {
            cancel.check()?;
            Ok(Listing {
                items: vec![SourceItem {
                    locator: locator(),
                    token: ChangeToken {
                        size: u64::try_from(self.0.len()).unwrap_or_default(),
                        modified: SystemTime::UNIX_EPOCH,
                    },
                }],
                skipped: Vec::new(),
            })
        }

        fn read(&self, item: &Locator) -> Result<Track, SourceError> {
            Ok(Track::untagged(
                item.clone(),
                AudioProperties::new(Codec::Flac),
            ))
        }
    }

    impl StreamOpener for Memory {
        fn open(&self, item: &Locator) -> Result<Box<dyn MediaStream>, SourceError> {
            if *item == locator() {
                Ok(Box::new(Bytes(Cursor::new(self.0.clone()))))
            } else {
                Err(SourceError::Item {
                    location: item.to_string(),
                    source: "no such item".into(),
                })
            }
        }
    }

    #[test]
    fn sources_work_as_trait_objects() {
        let memory = Memory(b"fLaC".to_vec());
        let provider: &dyn SourceProvider = &memory;
        assert_eq!(provider.info().kind, "memory");
        let listing = provider.list(&CancelToken::new()).unwrap();
        assert_eq!(listing.items.len(), 1);
        assert_eq!(listing.items[0].token.size, 4);
        let track = provider.read(&listing.items[0].locator).unwrap();
        assert_eq!(track.locator, locator());

        let cancelled = CancelToken::new();
        cancelled.cancel();
        assert!(matches!(
            provider.list(&cancelled),
            Err(SourceError::Cancelled)
        ));

        let opener: &dyn StreamOpener = &memory;
        let mut stream = opener.open(&locator()).unwrap();
        assert!(stream.is_seekable());
        assert_eq!(stream.byte_len(), Some(4));
        let mut bytes = String::new();
        stream.read_to_string(&mut bytes).unwrap();
        assert_eq!(bytes, "fLaC");
        let missing = Locator::File(PathBuf::from("/memory/b.flac"));
        let error = opener.open(&missing).err().unwrap();
        assert_eq!(error.to_string(), "couldn't read /memory/b.flac");
    }

    #[test]
    fn skip_reasons_explain_themselves() {
        let unreadable = SkipReason::Unreadable(io::Error::from(io::ErrorKind::PermissionDenied));
        assert!(unreadable.to_string().starts_with("unreadable: "));
        assert_eq!(
            SkipReason::AlreadyListed.to_string(),
            "a link to a directory already listed"
        );
        assert_eq!(SkipReason::NotUtf8.to_string(), "the path isn't UTF-8");
    }
}
