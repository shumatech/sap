// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Reading what a file holds for File info (DESIGN.md §3.6c), off the UI thread: a file on a
//! network mount can take a moment, and the library's own thread may be busy with a scan.

use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::thread;

use sap_core::model::{FileInfo, Locator};
use sap_core::ports::{ChangeToken, InspectError, Inspector};

use super::AppEvent;

/// The app's port to the reading: each request is answered with [`AppEvent::Inspected`].
pub trait Inspections {
    /// Reads `locator`, in the background.
    fn inspect(&self, locator: Locator);
}

/// Reads each file on a thread of its own and sends what it holds on the app's bus.
pub struct BackgroundInspections {
    inspector: Arc<dyn Inspector>,
    events: Sender<AppEvent>,
}

impl BackgroundInspections {
    /// Reads with `inspector`, answering on `events`.
    #[must_use]
    pub fn new(inspector: Arc<dyn Inspector>, events: Sender<AppEvent>) -> Self {
        Self { inspector, events }
    }
}

impl Inspections for BackgroundInspections {
    fn inspect(&self, locator: Locator) {
        let inspector = Arc::clone(&self.inspector);
        let events = self.events.clone();
        let spawned = thread::Builder::new()
            .name("sap-inspect".to_owned())
            .spawn(move || {
                let read = inspector.inspect(&locator).map(Box::new);
                let _ = events.send(AppEvent::Inspected { locator, read });
            });
        if let Err(error) = spawned {
            tracing::warn!(%error, "couldn't start reading a file's info");
        }
    }
}

/// Whether a file read as `read` changed since the library recorded it as `recorded`: its size
/// or modified time differs. A file the library doesn't have, or that couldn't be read, hasn't.
#[must_use]
pub(super) fn changed(
    read: &Result<Box<FileInfo>, InspectError>,
    recorded: Option<ChangeToken>,
) -> bool {
    match (read, recorded) {
        (Ok(info), Some(token)) => info.size != token.size || info.modified != Some(token.modified),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::{Duration, SystemTime};

    use sap_core::model::{AudioProperties, Codec, Container, Track};

    use super::*;

    fn info(size: u64, modified: SystemTime) -> FileInfo {
        FileInfo {
            track: Track::untagged(
                Locator::File("/music/a.flac".into()),
                AudioProperties::new(Codec::Flac),
            ),
            container: Container::Flac,
            brand: None,
            size,
            modified: Some(modified),
            tag_formats: Vec::new(),
            fields: Vec::new(),
            pictures: Vec::new(),
            other: Vec::new(),
        }
    }

    #[test]
    fn a_file_changed_when_its_size_or_time_did() {
        let then = SystemTime::UNIX_EPOCH + Duration::from_hours(1);
        let token = ChangeToken {
            size: 100,
            modified: then,
        };
        assert!(!changed(&Ok(Box::new(info(100, then))), Some(token)));
        assert!(changed(&Ok(Box::new(info(101, then))), Some(token)));
        assert!(changed(
            &Ok(Box::new(info(100, then + Duration::from_secs(1)))),
            Some(token)
        ));
        assert!(
            !changed(&Ok(Box::new(info(101, then))), None),
            "a file outside the library"
        );
        assert!(!changed(&Err(InspectError("gone".to_owned())), Some(token)));
    }

    /// Reads nothing: every file is gone.
    struct Gone;

    impl Inspector for Gone {
        fn inspect(&self, locator: &Locator) -> Result<FileInfo, InspectError> {
            Err(InspectError(format!("{locator} is gone")))
        }
    }

    #[test]
    fn the_answer_comes_on_the_bus() {
        let (sender, receiver) = mpsc::channel();
        let inspections = BackgroundInspections::new(Arc::new(Gone), sender);
        let locator = Locator::File("/music/a.flac".into());
        inspections.inspect(locator.clone());
        match receiver.recv_timeout(Duration::from_secs(5)) {
            Ok(AppEvent::Inspected {
                locator: answered,
                read,
            }) => {
                assert_eq!(answered, locator);
                assert_eq!(read, Err(InspectError("/music/a.flac is gone".to_owned())));
            }
            other => panic!("{other:?}"),
        }
    }
}
