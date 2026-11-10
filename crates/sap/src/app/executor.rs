// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Carries out intents (DESIGN.md §4.4 `executor`): state changes, service commands, and effects
//! on the terminal for the run loop. The only place that knows every service.

use std::sync::Arc;
use std::time::Duration;

use sap_audio::engine::{PlayerCommand, PlayerEvent};
use sap_core::queue::{EntryId, QueueOp};
use sap_core::status::PlayerStatus;
use sap_ui::intent::{Intent, QueueEdit, QueueSelect, Transport};
use sap_ui::screen::Arrangement;
use sap_ui::terminal::DisplayMode;
use sap_ui::widgets::PlayerLayout;

use super::playback::PlaybackController;
use super::player::Player;
use super::{AppState, Effect};

/// How much the volume keys change the volume, in percent.
const VOLUME_STEP: u8 = 5;

/// How playback keys behave (`[playback]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaybackOptions {
    /// How far `]` and `[` seek (`playback.seek_small`).
    pub seek_small: Duration,
    /// How far `}` and `{` seek (`playback.seek_large`).
    pub seek_large: Duration,
    /// Whether tracks follow each other without a gap (`playback.gapless`).
    pub gapless: bool,
}

/// Intents to state changes and service commands.
pub struct IntentExecutor {
    player: Arc<dyn Player>,
    playback: PlaybackController,
    options: PlaybackOptions,
}

impl IntentExecutor {
    /// An executor driving `player`.
    #[must_use]
    pub fn new(player: Arc<dyn Player>, options: PlaybackOptions) -> Self {
        Self {
            playback: PlaybackController::new(Arc::clone(&player), options.gapless),
            player,
            options,
        }
    }

    /// Plays `entry` from its start.
    pub fn play(&mut self, entry: EntryId, state: &mut AppState) {
        self.playback.play(&mut state.queue, entry, false);
    }

    /// Follows what the engine reports. Returns a message worth showing, if any.
    pub fn on_player_event(&mut self, event: PlayerEvent, state: &mut AppState) -> Option<String> {
        self.playback
            .on_event(event, &mut state.queue, state.ui.repeat)
    }

    /// Carries out `intent`, returning what the terminal has to do.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "intents to come carry tracks the executor moves into commands"
    )]
    pub fn execute(&mut self, intent: Intent, state: &mut AppState) -> Vec<Effect> {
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
            Intent::QueueSelect(select) => {
                let queue = &mut state.queue;
                match select {
                    QueueSelect::To(index) => queue.set_cursor(index),
                    QueueSelect::Extend(delta) => queue.extend_selection(delta),
                    QueueSelect::All => queue.select_all(),
                    QueueSelect::Clear => queue.clear_selection(),
                }
                Vec::new()
            }
            Intent::QueueEdit(edit) => {
                let queue = &mut state.queue;
                match edit {
                    QueueEdit::Move(to) => {
                        queue.apply(QueueOp::Move(to));
                    }
                    QueueEdit::Remove => {
                        queue.apply(QueueOp::RemoveSelected);
                    }
                    QueueEdit::Clear => {
                        queue.apply(QueueOp::Clear);
                    }
                    QueueEdit::Undo => {
                        queue.undo();
                    }
                }
                self.playback.refresh_next(&state.queue, state.ui.repeat);
                Vec::new()
            }
            Intent::PlayEntry(entry) => {
                self.play(entry, state);
                Vec::new()
            }
        }
    }

    fn transport(&mut self, transport: Transport, state: &mut AppState) {
        let status = &state.status;
        let loaded = status.entry.is_some();
        let (small, large) = (self.options.seek_small, self.options.seek_large);
        let command = match transport {
            Transport::PlayPause => {
                self.playback
                    .play_pause(&mut state.queue, state.ui.repeat, status);
                return;
            }
            Transport::Next => {
                self.playback
                    .next(&mut state.queue, state.ui.repeat, status);
                return;
            }
            Transport::Previous => {
                self.playback
                    .previous(&mut state.queue, state.ui.repeat, status);
                return;
            }
            Transport::Stop if loaded => {
                self.playback.stop();
                return;
            }
            Transport::SeekForward if loaded => seek_by(status, small, true),
            Transport::SeekBack if loaded => seek_by(status, small, false),
            Transport::SeekForwardLarge if loaded => seek_by(status, large, true),
            Transport::SeekBackLarge if loaded => seek_by(status, large, false),
            Transport::VolumeUp => {
                PlayerCommand::SetVolume(status.volume.saturating_add(VOLUME_STEP).min(100))
            }
            Transport::VolumeDown => {
                PlayerCommand::SetVolume(status.volume.saturating_sub(VOLUME_STEP))
            }
            Transport::Mute => PlayerCommand::SetMute(!status.muted),
            Transport::CycleRepeat => {
                state.ui.repeat = state.ui.repeat.cycle();
                self.playback.refresh_next(&state.queue, state.ui.repeat);
                return;
            }
            // Nothing loaded: nothing to stop or seek.
            Transport::Stop
            | Transport::SeekForward
            | Transport::SeekBack
            | Transport::SeekForwardLarge
            | Transport::SeekBackLarge => return,
        };
        self.player.send(command);
    }
}

/// The display mode the state asks for: full screen, or the inline player and its help bar, as
/// they're arranged for the terminal's width.
#[must_use]
pub fn display_mode(state: &AppState) -> DisplayMode {
    if state.ui.inline {
        DisplayMode::Inline {
            height: Arrangement::new(&state.ui, state.terminal).inline_height(),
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
