// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The app's port to the audio engine, so tests can use a fake.

use sap_audio::engine::{PlayerCommand, PlayerHandle};
use sap_core::status::PlayerStatus;

/// The audio engine, as the app sees it.
pub trait Player: Send + Sync {
    /// Sends a command. The engine reports what happens with events.
    fn send(&self, command: PlayerCommand);

    /// What the engine is doing now.
    fn status(&self) -> PlayerStatus;
}

impl Player for PlayerHandle {
    fn send(&self, command: PlayerCommand) {
        if PlayerHandle::send(self, command).is_err() {
            tracing::error!("the audio engine has stopped");
        }
    }

    fn status(&self) -> PlayerStatus {
        PlayerHandle::status(self)
    }
}
