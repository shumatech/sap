// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Ports: the traits sap-core's callers implement, so services can be faked in tests. More
//! arrive with their users (`LibraryRead`, `SourceProvider`, `StreamOpener`).

mod art;
mod clock;

pub use art::{ArtError, ArtProvider};
pub use clock::{Clock, ManualClock, SystemClock};
