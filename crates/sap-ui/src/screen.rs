// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The whole screen (DESIGN.md §3.2, §3.5): the tab bar, the manager area, the player and the
//! help bar in full screen; the player and the help bar inline.
//!
//! Keys go to the focused view first, looked up in its context; what it doesn't handle is
//! looked up as a global key and becomes an [`Intent`]. Inline, there's no view: only global keys.

#[cfg(test)]
mod tests;

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::widgets::{Block, Borders};
use sap_core::model::ArtKey;

use crate::component::{Component, Handled, ViewCtx};
use crate::intent::{Intent, ManagerMode, Transport};
use crate::keymap::{Action, HelpItem, KeyChord, KeyContext, Lookup};
use crate::theme::StyleKey;
use crate::widgets::{HelpBar, NowPlaying, PlayerPanel, Tab, TabBar};

/// A mode's place-holder until its view exists: an empty pane with the mode's name.
#[derive(Debug, Clone, Copy)]
pub struct EmptyView {
    mode: ManagerMode,
}

impl EmptyView {
    /// The empty pane for `mode`.
    #[must_use]
    pub const fn new(mode: ManagerMode) -> Self {
        Self { mode }
    }
}

impl Component for EmptyView {
    fn context(&self) -> KeyContext {
        match self.mode {
            ManagerMode::Library => KeyContext::LibraryArtists,
            ManagerMode::Queue => KeyContext::Queue,
            ManagerMode::Playlists => KeyContext::Playlists,
            ManagerMode::Sources => KeyContext::Sources,
        }
    }

    fn handle(&mut self, _action: Action, _ctx: &ViewCtx<'_>) -> Handled {
        Handled::Ignored
    }

    fn render(&mut self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        let block = Block::new()
            .borders(Borders::ALL)
            .border_style(ctx.theme.style(StyleKey::BorderFocused))
            .title(format!(" {} ", self.mode.name()))
            .title_style(ctx.theme.style(StyleKey::PaneTitle));
        frame.render_widget(block, area);
    }
}

/// The screen: one view per mode, and the keys of a sequence so far.
pub struct Screen {
    views: [Box<dyn Component>; 4],
    pending: Vec<KeyChord>,
}

impl Default for Screen {
    fn default() -> Self {
        Self::new()
    }
}

impl Screen {
    /// A screen with empty views.
    #[must_use]
    pub fn new() -> Self {
        Self {
            views: ManagerMode::ALL
                .map(|mode| Box::new(EmptyView::new(mode)) as Box<dyn Component>),
            pending: Vec::new(),
        }
    }

    /// Puts `view` in `mode`'s place.
    pub fn set_view(&mut self, mode: ManagerMode, view: Box<dyn Component>) {
        self.views[mode.index()] = view;
    }

    /// Where keys are looked up now: the focused view's context, or Global inline.
    #[must_use]
    pub fn context(&self, ctx: &ViewCtx<'_>) -> KeyContext {
        if ctx.ui.inline {
            KeyContext::Global
        } else {
            self.views[ctx.ui.mode.index()].context()
        }
    }

    /// Whether a key sequence is under way (`g` of `g g`).
    #[must_use]
    pub fn is_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// A key press: the focused view gets it first, then it's a global key.
    pub fn key(&mut self, chord: KeyChord, ctx: &ViewCtx<'_>) -> Option<Intent> {
        let context = self.context(ctx);
        let lookup = ctx.keymap.lookup(context, &mut self.pending, chord);
        let view = (!ctx.ui.inline).then(|| &mut self.views[ctx.ui.mode.index()]);
        let handled = match (lookup, view) {
            (Lookup::Pending, _) => return None,
            (Lookup::Action(action), Some(view)) => match view.handle(action, ctx) {
                Handled::Ignored => return global(action),
                handled => handled,
            },
            (Lookup::Action(action), None) => return global(action),
            (Lookup::Unbound, Some(view)) => view.key(chord, ctx),
            (Lookup::Unbound, None) => Handled::Ignored,
        };
        match handled {
            Handled::Intent(intent) => Some(intent),
            Handled::Consumed | Handled::Ignored => None,
        }
    }

    /// Draws the screen for the display mode in `ctx`.
    pub fn render(&mut self, frame: &mut Frame<'_>, ctx: &ViewCtx<'_>) {
        let area = frame.area();
        if area.is_empty() {
            return;
        }
        let player_rows = ctx.ui.layout.rows();
        if ctx.ui.inline {
            let player = Rect {
                height: area.height.saturating_sub(1).min(player_rows),
                ..area
            };
            render_player(frame, player, ctx);
            let help = global_help(ctx);
            render_help(frame, row(area, area.bottom() - 1), &help, ctx);
            return;
        }
        let tabs = row(area, area.y);
        let help_row = row(area, area.bottom() - 1);
        let player_height = player_rows.min(area.height.saturating_sub(2));
        let player = Rect {
            y: help_row.y.saturating_sub(player_height),
            height: player_height,
            ..area
        };
        let manager = Rect {
            y: area.y + 1,
            height: player.y.saturating_sub(area.y + 1),
            ..area
        };
        render_tabs(frame, tabs, ctx);
        if !manager.is_empty() {
            self.views[ctx.ui.mode.index()].render(frame, manager, ctx);
        }
        render_player(frame, player, ctx);
        let help = self.views[ctx.ui.mode.index()].help(ctx);
        render_help(frame, help_row, &help, ctx);
    }
}

/// The intent for a global action, if it's one.
fn global(action: Action) -> Option<Intent> {
    let transport = |transport| Some(Intent::Transport(transport));
    match action {
        Action::PlayPause => transport(Transport::PlayPause),
        Action::Next => transport(Transport::Next),
        Action::Previous => transport(Transport::Previous),
        Action::SeekForward => transport(Transport::SeekForward),
        Action::SeekBack => transport(Transport::SeekBack),
        Action::SeekForwardLarge => transport(Transport::SeekForwardLarge),
        Action::SeekBackLarge => transport(Transport::SeekBackLarge),
        Action::VolumeUp => transport(Transport::VolumeUp),
        Action::VolumeDown => transport(Transport::VolumeDown),
        Action::Mute => transport(Transport::Mute),
        Action::CycleRepeat => transport(Transport::CycleRepeat),
        Action::Stop => transport(Transport::Stop),
        Action::ShowLibrary => Some(Intent::Show(ManagerMode::Library)),
        Action::ShowQueue => Some(Intent::Show(ManagerMode::Queue)),
        Action::ShowPlaylists => Some(Intent::Show(ManagerMode::Playlists)),
        Action::ShowSources => Some(Intent::Show(ManagerMode::Sources)),
        Action::ToggleDisplay => Some(Intent::ToggleDisplay),
        Action::ToggleLayout => Some(Intent::ToggleLayout),
        Action::Redraw => Some(Intent::Redraw),
        Action::Suspend => Some(Intent::Suspend),
        Action::Quit => Some(Intent::Quit),
        // The help overlay arrives with step 39; the rest belong to views.
        _ => None,
    }
}

/// One row of `area`, at `y`.
const fn row(area: Rect, y: u16) -> Rect {
    Rect {
        y,
        height: 1,
        ..area
    }
}

/// The first key bound to a global action, as the help bar shows it.
fn key_label(ctx: &ViewCtx<'_>, action: Action) -> String {
    ctx.keymap
        .binding(KeyContext::Global, action)
        .and_then(|binding| binding.keys.iter().find(|keys| keys.len() == 1))
        .map(|keys| keys[0].label(ctx.ui.keys))
        .unwrap_or_default()
}

fn render_tabs(frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
    let keys = [
        Action::ShowLibrary,
        Action::ShowQueue,
        Action::ShowPlaylists,
        Action::ShowSources,
    ]
    .map(|action| key_label(ctx, action));
    let tabs: Vec<Tab<'_>> = ManagerMode::ALL
        .iter()
        .zip(&keys)
        .map(|(mode, key)| Tab {
            key,
            name: mode.name(),
        })
        .collect();
    let bar = TabBar::new(&tabs, ctx.ui.mode.index(), ctx.theme, ctx.icons)
        .progress_style(ctx.ui.progress);
    frame.render_widget(bar, area);
}

fn render_player(frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
    if area.is_empty() {
        return;
    }
    let entry = ctx.status.entry.and_then(|id| ctx.queue.get(id));
    let art = entry.map(|entry| ArtKey::File(entry.track.locator.clone()));
    let now = entry.zip(art.as_ref()).map(|(entry, art)| NowPlaying {
        track: &entry.track,
        art,
        position: ctx
            .queue
            .index_of(entry.id)
            .map(|index| (index + 1, ctx.queue.len())),
    });
    let library = key_label(ctx, Action::ShowLibrary);
    let queue = key_label(ctx, Action::ShowQueue);
    let mut panel = PlayerPanel::new(now, ctx.status, ctx.theme, ctx.icons)
        .repeat(ctx.ui.repeat)
        .layout(ctx.ui.layout)
        .time_right(ctx.ui.time_right)
        .progress_style(ctx.ui.progress)
        .idle_keys(&library, &queue);
    if let Some(painter) = ctx.art {
        panel = panel.artwork(painter);
    }
    frame.render_widget(panel, area);
}

fn global_help(ctx: &ViewCtx<'_>) -> Vec<HelpItem> {
    ctx.keymap.help_bar(KeyContext::Global, ctx.ui.keys)
}

fn render_help(frame: &mut Frame<'_>, area: Rect, items: &[HelpItem], ctx: &ViewCtx<'_>) {
    frame.render_widget(HelpBar::new(items, ctx.theme), area);
}
