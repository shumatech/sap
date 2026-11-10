// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The app's port to the library service, so tests can use a fake.

use sap_library::{LibraryCommand, LibraryHandle};

/// The library service, as the app sees it.
pub trait LibraryControl: Send + Sync {
    /// Sends a command. The service reports what happens with events.
    fn send(&self, command: LibraryCommand);
}

impl LibraryControl for LibraryHandle {
    fn send(&self, command: LibraryCommand) {
        if LibraryHandle::send(self, command).is_err() {
            tracing::error!("the library service has stopped");
        }
    }
}
