// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Terminal user interface for sap, the Simple Audio Player.
//!
//! The terminal session, components, widgets, themes, keymap and image protocols. Data arrives
//! only through `sap-core` types and ports.

pub mod component;
pub mod graphics;
pub mod intent;
pub mod keymap;
pub mod memory;
pub mod mouse;
pub mod screen;
pub mod terminal;
pub mod theme;
pub mod toast;
pub mod views;
pub mod widgets;

#[cfg(test)]
mod testing;

#[cfg(any(test, feature = "test-support"))]
pub mod snapshot;
