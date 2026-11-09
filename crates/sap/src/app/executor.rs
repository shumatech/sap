// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Carries out intents (DESIGN.md §4.4 `executor`): state changes, service commands, and effects
//! on the terminal for the run loop. The only place that knows every service.

use std::sync::Arc;
use std::time::Duration;

use sap_audio::engine::PlayerCommand;
use sap_core::status::PlayerStatus;
use sap_ui::intent::{Intent, Transport};
use sap_ui::terminal::DisplayMode;
use sap_ui::widgets::PlayerLayout;

use super::player::Player;
use super::{AppState, Effect};

/// How much the volume keys change the volume, in percent.
const VOLUME_STEP: u8 = 5;

/// How far the seek keys move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeekSteps {
    /// `]` and `[` (`playback.seek_small`).
    pub small: Duration,
    /// `}` and `{` (`playback.seek_large`).
    pub large: Duration,
}

/// Intents to state changes and service commands.
pub struct IntentExecutor {
    player: Arc<dyn Player>,
    seek: SeekSteps,
}

impl IntentExecutor {
    /// An executor driving `player`.
    #[must_use]
    pub fn new(player: Arc<dyn Player>, seek: SeekSteps) -> Self {
        Self { player, seek }
    }

    /// Carries out `intent`, returning what the terminal has to do.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "intents to come carry tracks the executor moves into commands"
    )]
    pub fn execute(&self, intent: Intent, state: &mut AppState) -> Vec<Effect> {
        match intent {
            Intent::Quit => {
                state.quit = true;
                vec![Effect::Quit]
            }
            Intent::Show(mode) => {
                state.ui.mode = mode;
                if state.ui.inline {
                    state.ui.inline = false;
                    vec![Effect::Display(display_mode(state))]
                } else {
                    Vec::new()
                }
            }
            Intent::ToggleDisplay => {
                state.ui.inline = !state.ui.inline;
                vec![Effect::Display(display_mode(state))]
            }
            Intent::ToggleLayout => {
                state.ui.layout = match state.ui.layout {
                    PlayerLayout::Compact => PlayerLayout::Expanded,
                    PlayerLayout::Expanded => PlayerLayout::Compact,
                };
                // Inline, the viewport is the player's height.
                if state.ui.inline {
                    vec![Effect::Display(display_mode(state))]
                } else {
                    Vec::new()
                }
            }
            Intent::Redraw => vec![Effect::Redraw],
            Intent::Suspend => vec![Effect::Suspend],
            Intent::Transport(transport) => {
                self.transport(transport, state);
                Vec::new()
            }
        }
    }

    fn transport(&self, transport: Transport, state: &mut AppState) {
        let status = &state.status;
        let loaded = status.entry.is_some();
        let command = match transport {
            Transport::PlayPause if loaded => PlayerCommand::Toggle,
            Transport::Stop if loaded => PlayerCommand::Stop,
            Transport::SeekForward if loaded => seek_by(status, self.seek.small, true),
            Transport::SeekBack if loaded => seek_by(status, self.seek.small, false),
            Transport::SeekForwardLarge if loaded => seek_by(status, self.seek.large, true),
            Transport::SeekBackLarge if loaded => seek_by(status, self.seek.large, false),
            Transport::VolumeUp => {
                PlayerCommand::SetVolume(status.volume.saturating_add(VOLUME_STEP).min(100))
            }
            Transport::VolumeDown => {
                PlayerCommand::SetVolume(status.volume.saturating_sub(VOLUME_STEP))
            }
            Transport::Mute => PlayerCommand::SetMute(!status.muted),
            Transport::CycleRepeat => {
                state.ui.repeat = state.ui.repeat.cycle();
                return;
            }
            // Starting playback from the queue, next and previous come with the playback
            // controller (step 30); nothing loaded means nothing to pause, stop or seek.
            Transport::PlayPause
            | Transport::Stop
            | Transport::SeekForward
            | Transport::SeekBack
            | Transport::SeekForwardLarge
            | Transport::SeekBackLarge
            | Transport::Next
            | Transport::Previous => return,
        };
        self.player.send(command);
    }
}

/// The display mode the state asks for: full screen, or the inline player and its help bar.
#[must_use]
pub fn display_mode(state: &AppState) -> DisplayMode {
    if state.ui.inline {
        DisplayMode::Inline {
            height: state.ui.layout.rows() + 1,
        }
    } else {
        DisplayMode::FullScreen
    }
}

/// A seek `step` forward or back from the position, kept inside the track.
fn seek_by(status: &PlayerStatus, step: Duration, forward: bool) -> PlayerCommand {
    let to = if forward {
        let to = status.position + step;
        status.duration.map_or(to, |duration| to.min(duration))
    } else {
        status.position.saturating_sub(step)
    };
    PlayerCommand::Seek(to)
}
