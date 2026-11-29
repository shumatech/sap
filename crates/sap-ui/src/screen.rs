// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The whole screen (DESIGN.md §3.2, §3.5): the tab bar, the manager area, the player and the
//! help bar in full screen; the player and the help bar inline.
//!
//! Keys go to the focused view first, looked up in its context; what it doesn't handle is
//! looked up as a global key and becomes an [`Intent`]. Inline, there's no view: only global keys.
//!
//! [`Arrangement`] fits the screen to the terminal (§3.13): the expanded player drops to compact
//! when it doesn't fit, then a full screen too short for the manager looks like inline mode, and
//! a terminal too narrow for the help bar goes without it, as the inline player does when
//! `ui.inline_help` is off. With no help bar, a toast borrows the player's details line.

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ratatui::Frame;
use ratatui::layout::{Position, Rect, Size};
use ratatui::text::{Line, Span};
use sap_core::model::ArtKey;
use sap_core::text::ellipsize_end;

use crate::component::{Component, Handled, UiState, ViewCommand, ViewCtx};
use crate::intent::{Intent, ManagerMode, PickerPurpose, PickerRequest, Transport};
use crate::keymap::{Action, HelpItem, KeyChord, KeyContext, Lookup};
use crate::memory::ViewMemory;
use crate::mouse::{DOUBLE_CLICK, Mouse, MouseKind};
use crate::theme::StyleKey;
use crate::toast::Toast;
use crate::views::tilde;
use crate::views::{
    ErrorsView, FilePickerView, HelpOutcome, HelpOverlay, LibraryView, PickerOutcome, Places,
    QueueView, SettingsView, SourcesView,
};
use crate::widgets::{
    HelpBar, NowPlaying, Pane, PaneFrame, PlayerLayout, PlayerPanel, Tab, TabBar, TabStatus,
};

/// The fewest rows the manager area is shown with (§3.13).
pub const MANAGER_MIN_ROWS: u16 = 6;

/// Below this width the expanded player drops to compact (§3.13's narrow width).
pub const EXPANDED_MIN_WIDTH: u16 = 60;

/// Below this width the help bar is left out: the player's artwork has already gone (§3.5).
pub const HELP_MIN_WIDTH: u16 = 30;

/// How the screen fits a terminal of some size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrangement {
    /// The player's layout: the one chosen, or compact when the expanded one doesn't fit.
    pub layout: PlayerLayout,
    /// Whether the tab bar and the manager are shown: full screen, with room for them.
    pub manager: bool,
    /// Whether the help bar is shown.
    pub help: bool,
}

impl Arrangement {
    /// How the screen in `ui`'s display mode fits a terminal of `size`.
    #[must_use]
    pub fn new(ui: &UiState, size: Size) -> Self {
        let help = size.width >= HELP_MIN_WIDTH && !(ui.inline && ui.hide_inline_help);
        // The tab bar and the help bar.
        let bars = 1 + u16::from(help);
        let fits = |layout: PlayerLayout| {
            ui.inline || size.height >= MANAGER_MIN_ROWS + layout.rows() + bars
        };
        let layout = match ui.layout {
            PlayerLayout::Expanded
                if size.width < EXPANDED_MIN_WIDTH || !fits(PlayerLayout::Expanded) =>
            {
                PlayerLayout::Compact
            }
            layout => layout,
        };
        Self {
            layout,
            manager: !ui.inline && fits(layout),
            help,
        }
    }

    /// The height of an inline viewport: the player, and the help bar if it's shown.
    #[must_use]
    pub fn inline_height(self) -> u16 {
        self.layout.rows() + u16::from(self.help)
    }
}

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
            ManagerMode::Settings => KeyContext::Settings,
        }
    }

    fn handle(&mut self, _action: Action, _ctx: &ViewCtx<'_>) -> Handled {
        Handled::Ignored
    }

    fn render(&mut self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        let panes = vec![Pane::new(self.mode.name()).focused(true)];
        frame.render_widget(&PaneFrame::new(panes, ctx.ui.borders, ctx.theme), area);
    }
}

/// The screen: one view per mode, the file picker open over one of them, and the keys of a
/// sequence so far.
pub struct Screen {
    views: [Box<dyn Component>; 5],
    /// The file picker and the mode that opened it, which it covers while that mode is shown.
    picker: Option<(ManagerMode, FilePickerView)>,
    /// Where the picker starts.
    places: Places,
    /// Where the picker was last, opening a playlist: where it opens next time.
    playlist_dir: Option<PathBuf>,
    /// The error view, open over whatever mode is shown.
    errors: Option<ErrorsView>,
    /// The help overlay, over everything else.
    help: Option<HelpOverlay>,
    pending: Vec<KeyChord>,
    /// Whether the last frame showed the manager: keys go to the view only when it's seen.
    manager_shown: bool,
    /// Where the last frame drew what a click can hit.
    hits: Hits,
    /// The column a drag along the position bar last sought, while one is under way.
    seeking: Option<u16>,
    /// Where and when the left button last went down, to tell a double click.
    last_press: Option<(Position, Instant)>,
}

/// Where the last frame drew the screen's own clickable parts.
#[derive(Debug, Clone, Default)]
struct Hits {
    /// Each mode's tab.
    tabs: Vec<(Rect, ManagerMode)>,
    /// The player.
    player: Rect,
    /// Its position bar.
    bar: Option<Rect>,
    /// The manager area, when it's shown.
    manager: Rect,
}

impl Default for Screen {
    fn default() -> Self {
        Self::new()
    }
}

impl Screen {
    /// A screen with each mode's view, or an empty pane for modes still to come.
    #[must_use]
    pub fn new() -> Self {
        Self {
            views: ManagerMode::ALL.map(|mode| -> Box<dyn Component> {
                match mode {
                    ManagerMode::Library => Box::new(LibraryView::default()),
                    ManagerMode::Queue => Box::new(QueueView::new()),
                    ManagerMode::Sources => Box::new(SourcesView::new(Places::default())),
                    ManagerMode::Playlists => Box::new(EmptyView::new(mode)),
                    ManagerMode::Settings => Box::new(SettingsView::new(String::new())),
                }
            }),
            picker: None,
            places: Places::default(),
            playlist_dir: None,
            errors: None,
            help: None,
            pending: Vec::new(),
            manager_shown: true,
            hits: Hits::default(),
            seeking: None,
            last_press: None,
        }
    }

    /// Where the file picker's usual places are.
    pub fn set_places(&mut self, places: Places) {
        self.places = places;
    }

    /// Opens the file picker over `mode`, replacing one already open. Opening a playlist
    /// starts where the picker was left last time, unless `request` says where.
    pub fn open_picker(&mut self, mode: ManagerMode, mut request: PickerRequest) {
        if request.purpose == PickerPurpose::OpenPlaylist && request.start.is_none() {
            request.start.clone_from(&self.playlist_dir);
        }
        self.picker = Some((mode, FilePickerView::new(request, &self.places)));
    }

    /// Where the picker opens a playlist from: where it was left last time.
    #[must_use]
    pub fn playlist_dir(&self) -> Option<&Path> {
        self.playlist_dir.as_deref()
    }

    /// Sets where the picker opens a playlist from (from the saved session).
    pub fn set_playlist_dir(&mut self, dir: Option<PathBuf>) {
        self.playlist_dir = dir;
    }

    /// The file picker open over `mode`, if there is one.
    #[must_use]
    pub fn picker(&self, mode: ManagerMode) -> Option<&FilePickerView> {
        self.picker
            .as_ref()
            .filter(|(over, _)| *over == mode)
            .map(|(_, picker)| picker)
    }

    /// The help overlay, if it's open.
    #[must_use]
    pub const fn help_overlay(&self) -> Option<&HelpOverlay> {
        self.help.as_ref()
    }

    /// Whether the error view is open.
    #[must_use]
    pub const fn shows_errors(&self) -> bool {
        self.errors.is_some()
    }

    /// What `mode` shows: the picker opened over it, else its view.
    fn shown(&mut self, mode: ManagerMode) -> &mut dyn Component {
        match &mut self.picker {
            Some((over, picker)) if *over == mode => picker,
            _ => self.views[mode.index()].as_mut(),
        }
    }

    /// What has the keys in `mode`: the error view, else what the mode shows.
    fn focused(&mut self, mode: ManagerMode) -> &mut dyn Component {
        match (&mut self.errors, &mut self.picker) {
            (Some(errors), _) => errors,
            (None, Some((over, picker))) if *over == mode => picker,
            _ => self.views[mode.index()].as_mut(),
        }
    }

    /// Closes the picker over `mode` if it's finished: picking gives the app the path.
    fn finish_picker(&mut self, mode: ManagerMode) -> Option<Intent> {
        let (over, picker) = self.picker.as_mut()?;
        if *over != mode {
            return None;
        }
        let outcome = picker.take_outcome()?;
        let purpose = picker.purpose();
        if purpose == PickerPurpose::OpenPlaylist {
            self.playlist_dir = Some(picker.dir().to_owned());
        }
        self.picker = None;
        match outcome {
            PickerOutcome::Cancelled => None,
            PickerOutcome::Picked(path) => Some(Intent::Picked { purpose, path }),
        }
    }

    /// Puts `view` in `mode`'s place.
    pub fn set_view(&mut self, mode: ManagerMode, view: Box<dyn Component>) {
        self.views[mode.index()] = view;
    }

    /// Where keys are looked up now: the focused view's context, or Global when no view is
    /// shown (inline, or a full screen too short for the manager).
    #[must_use]
    pub fn context(&self, ctx: &ViewCtx<'_>) -> KeyContext {
        match &self.help {
            _ if !self.shows_view(ctx) => KeyContext::Global,
            Some(help) => help.context(),
            None => self.view_context(ctx.ui.mode),
        }
    }

    /// Where keys go in `mode` with no help overlay, once the view is shown: the error view, the
    /// picker, or the mode's view.
    fn view_context(&self, mode: ManagerMode) -> KeyContext {
        match (&self.errors, self.picker(mode)) {
            (Some(errors), _) => errors.context(),
            (None, Some(picker)) => picker.context(),
            (None, None) => self.views[mode.index()].context(),
        }
    }

    fn shows_view(&self, ctx: &ViewCtx<'_>) -> bool {
        !ctx.ui.inline && self.manager_shown
    }

    /// The soonest moment a view has something to do on its own.
    #[must_use]
    pub fn wake_at(&self) -> Option<Instant> {
        self.views.iter().filter_map(|view| view.wake_at()).min()
    }

    /// What every view remembers between runs.
    #[must_use]
    pub fn remember(&self) -> ViewMemory {
        let mut memory = ViewMemory::default();
        for view in &self.views {
            view.remember(&mut memory);
        }
        memory
    }

    /// Hands every view what it remembered, at startup.
    pub fn recall(&mut self, memory: &ViewMemory) {
        for view in &mut self.views {
            view.recall(memory);
        }
    }

    /// Gives `mode`'s view `command`.
    pub fn command(&mut self, mode: ManagerMode, command: ViewCommand) {
        self.views[mode.index()].command(command);
    }

    /// Lets every view do what's due by `ctx.now`.
    pub fn wake(&mut self, ctx: &ViewCtx<'_>) {
        for view in &mut self.views {
            view.wake(ctx);
        }
    }

    /// Whether a key sequence is under way (`g` of `g g`).
    #[must_use]
    pub fn is_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// A key press: the help overlay gets it if it's open; else the focused view gets it first,
    /// then it's a global key.
    pub fn key(&mut self, chord: KeyChord, ctx: &ViewCtx<'_>) -> Option<Intent> {
        let context = self.context(ctx);
        let lookup = ctx.keymap.lookup(context, &mut self.pending, chord);
        if self.shows_view(ctx)
            && let Some(help) = &mut self.help
        {
            let handled = match lookup {
                Lookup::Pending => return None,
                Lookup::Action(action) => help.handle(action, ctx),
                Lookup::Unbound => help.key(chord, ctx),
            };
            match help.take_outcome() {
                Some(HelpOutcome::Closed) => self.help = None,
                Some(HelpOutcome::Run(action)) => {
                    self.help = None;
                    return self.act(action, ctx);
                }
                None => {}
            }
            // What the overlay doesn't use is a global key (`Ctrl-R`, say).
            return match (handled, lookup) {
                (Handled::Ignored, Lookup::Action(action)) => self.global(action, ctx),
                _ => None,
            };
        }
        match lookup {
            Lookup::Action(action) => self.act(action, ctx),
            Lookup::Unbound if self.shows_view(ctx) => {
                let mode = ctx.ui.mode;
                let handled = self.focused(mode).key(chord, ctx);
                self.finish(handled, mode)
            }
            Lookup::Pending | Lookup::Unbound => None,
        }
    }

    /// Runs `action` on what has focus, as if its key were pressed: a global action when it
    /// doesn't take it, or when no view is shown.
    fn act(&mut self, action: Action, ctx: &ViewCtx<'_>) -> Option<Intent> {
        if !self.shows_view(ctx) {
            return self.global(action, ctx);
        }
        let mode = ctx.ui.mode;
        match self.focused(mode).handle(action, ctx) {
            Handled::Ignored => self.global(action, ctx),
            handled => self.finish(handled, mode),
        }
    }

    /// After what has focus took a key: closes what it closed, and passes on its intent.
    fn finish(&mut self, handled: Handled, mode: ManagerMode) -> Option<Intent> {
        if self.errors.as_ref().is_some_and(ErrorsView::is_closed) {
            self.errors = None;
        }
        if let Some(intent) = self.finish_picker(mode) {
            return Some(intent);
        }
        match handled {
            Handled::Intent(Intent::OpenPicker(request)) => {
                self.open_picker(mode, request);
                None
            }
            Handled::Intent(Intent::Browse(filter)) => {
                self.views[ManagerMode::Library.index()].command(ViewCommand::Filter(filter));
                Some(Intent::Show(ManagerMode::Library))
            }
            Handled::Intent(Intent::EditFilterLine(line)) => {
                self.views[ManagerMode::Library.index()].command(ViewCommand::EditLine(line));
                Some(Intent::Show(ManagerMode::Library))
            }
            Handled::Intent(intent) => Some(intent),
            Handled::Consumed | Handled::Ignored => None,
        }
    }

    /// A global action, or the screen's own: `?` opens the help overlay and `!` the error view,
    /// in full screen.
    fn global(&mut self, action: Action, ctx: &ViewCtx<'_>) -> Option<Intent> {
        match action {
            Action::Help => {
                let under = self.view_context(ctx.ui.mode);
                self.help = Some(HelpOverlay::new(under, ctx));
            }
            Action::ShowErrors => self.errors = Some(ErrorsView::new()),
            _ => return global(action),
        }
        // Inline, it's seen once the screen is full.
        (!self.shows_view(ctx)).then_some(Intent::Show(ctx.ui.mode))
    }

    /// What the mouse did, in full screen. A click on a tab shows its mode, a click on the
    /// position bar seeks there, as does dragging along it, and a click anywhere else on the
    /// player plays or pauses. The rest goes to what has focus
    /// in the manager area; the help overlay only scrolls.
    pub fn mouse(&mut self, mouse: Mouse, ctx: &ViewCtx<'_>) -> Option<Intent> {
        if ctx.ui.inline {
            return None;
        }
        let at = mouse.at;
        let mouse = if mouse.kind == MouseKind::Press {
            self.double_click(mouse, ctx.now)
        } else {
            mouse
        };
        match mouse.kind {
            MouseKind::Press | MouseKind::DoubleClick => {
                self.seeking = None;
                if let Some(bar) = self.hits.bar.filter(|bar| bar.contains(at)) {
                    self.seeking = Some(at.x);
                    return seek_to(bar, at, ctx);
                }
                // The help overlay lists the keys of what's under it, so that stays put.
                if let Some(&(_, mode)) = self.hits.tabs.iter().find(|(tab, _)| tab.contains(at)) {
                    return self.help.is_none().then_some(Intent::Show(mode));
                }
                // The rest of the player plays and pauses. A double click's second press
                // doesn't take it back.
                if self.hits.player.contains(at) {
                    return (mouse.kind == MouseKind::Press)
                        .then_some(Intent::Transport(Transport::PlayPause));
                }
            }
            // Off the bar too: the seek stays at its nearest end.
            MouseKind::Drag => {
                let bar = self.hits.bar?;
                let last = self.seeking?;
                let x = at.x.clamp(bar.x, bar.right() - 1);
                if x == last {
                    return None;
                }
                self.seeking = Some(x);
                return seek_to(bar, at, ctx);
            }
            MouseKind::Release => {
                self.seeking = None;
                return None;
            }
            MouseKind::ScrollUp | MouseKind::ScrollDown => {}
        }
        if !self.shows_view(ctx) || !self.hits.manager.contains(at) {
            return None;
        }
        if let Some(help) = &mut self.help {
            let action = match mouse.kind {
                MouseKind::ScrollUp => Action::Up,
                MouseKind::ScrollDown => Action::Down,
                _ => return None,
            };
            help.handle(action, ctx);
            return None;
        }
        let mode = ctx.ui.mode;
        let handled = self.focused(mode).mouse(mouse, ctx);
        self.finish(handled, mode)
    }

    /// `mouse`, a press, as a double click when it's on the cell of the last press and soon
    /// enough after it.
    fn double_click(&mut self, mouse: Mouse, now: Instant) -> Mouse {
        let double = self.last_press.is_some_and(|(at, when)| {
            at == mouse.at && now.saturating_duration_since(when) <= DOUBLE_CLICK
        });
        if double {
            self.last_press = None;
            mouse.with_kind(MouseKind::DoubleClick)
        } else {
            self.last_press = Some((mouse.at, now));
            mouse
        }
    }

    /// Draws the screen for the display mode in `ctx`, arranged for the frame's size.
    pub fn render(&mut self, frame: &mut Frame<'_>, ctx: &ViewCtx<'_>) {
        let area = frame.area();
        if area.is_empty() {
            return;
        }
        // The theme's background (and text color) under everything, so what's drawn over it
        // keeps it unless its own style sets another.
        frame
            .buffer_mut()
            .set_style(area, ctx.theme.style(StyleKey::Text));
        let arranged = Arrangement::new(ctx.ui, area.as_size());
        self.manager_shown = arranged.manager;
        let help_rows = u16::from(arranged.help);
        let help_row = row(area, area.bottom() - 1);
        let player_height = arranged.layout.rows();
        if !arranged.manager {
            // The player above the help bar, as inline.
            let height = player_height.min(area.height.saturating_sub(help_rows));
            let player = Rect {
                y: area.bottom() - help_rows - height,
                height,
                ..area
            };
            let help = arranged.help.then_some(help_row);
            lay_backgrounds(frame, None, player, help, ctx);
            let (bar, details) = render_player(frame, player, arranged.layout, ctx);
            self.hits = Hits {
                tabs: Vec::new(),
                player,
                bar,
                manager: Rect::default(),
            };
            // With no tab bar, a toast takes the help bar's row, else the player's details line.
            match ctx.toasts.current(ctx.now) {
                Some(toast) if arranged.help => {
                    render_toast(frame, help_row, StyleKey::Bar, toast, true, ctx);
                }
                Some(toast) => {
                    if let Some(row) = details {
                        render_toast(frame, row, StyleKey::PlayerPanel, toast, false, ctx);
                    }
                }
                None if arranged.help => render_help(frame, help_row, &global_help(ctx), ctx),
                None => {}
            }
            return;
        }
        let tabs = row(area, area.y);
        let player = Rect {
            y: area.bottom() - help_rows - player_height,
            height: player_height,
            ..area
        };
        let manager = Rect {
            y: area.y + 1,
            height: player.y - (area.y + 1),
            ..area
        };
        lay_backgrounds(
            frame,
            Some(tabs),
            player,
            arranged.help.then_some(help_row),
            ctx,
        );
        let crumb = self
            .picker(ctx.ui.mode)
            .map(|picker| picker.purpose().label());
        let home = self.places.home.clone();
        let shown = self.shown(ctx.ui.mode);
        // The view first: drawing reads what changed, which its status then counts.
        shown.render(frame, manager, ctx);
        let status = shown.status(ctx);
        let tabs = render_tabs(frame, tabs, crumb, status.as_deref(), &home, ctx);
        if let Some(errors) = &mut self.errors {
            errors.render(frame, manager, ctx);
        }
        if let Some(overlay) = &mut self.help {
            overlay.render(frame, manager, ctx);
        }
        let help = arranged.help.then(|| match &self.help {
            Some(overlay) => overlay.help(ctx),
            None => self.focused(ctx.ui.mode).help(ctx),
        });
        let (bar, _) = render_player(frame, player, arranged.layout, ctx);
        self.hits = Hits {
            tabs,
            player,
            bar,
            manager,
        };
        if let Some(help) = help {
            render_help(frame, help_row, &help, ctx);
        }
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
        Action::ShowSettings => Some(Intent::Show(ManagerMode::Settings)),
        Action::ToggleDisplay => Some(Intent::ToggleDisplay),
        Action::ToggleLayout => Some(Intent::ToggleLayout),
        Action::Redraw => Some(Intent::Redraw),
        Action::Suspend => Some(Intent::Suspend),
        Action::Quit => Some(Intent::Quit),
        // The help overlay and the error view are the screen's own; the rest belong to views.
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
pub(crate) fn key_label(ctx: &ViewCtx<'_>, action: Action) -> String {
    key_label_in(ctx, KeyContext::Global, action)
}

/// The first single key bound to `action` in `context`, as the help bar shows it.
pub(crate) fn key_label_in(ctx: &ViewCtx<'_>, context: KeyContext, action: Action) -> String {
    ctx.keymap
        .binding(context, action)
        .and_then(|binding| binding.keys.iter().find(|keys| keys.len() == 1))
        .map(|keys| keys[0].label(ctx.ui.keys))
        .unwrap_or_default()
}

/// How far into the track a click at `at` on the position `bar` is. Each cell is the part of
/// the track that puts the knob there, and a click seeks to its middle, so the knob lands on
/// that cell even when the seek lands a little short; the first cell is the start.
fn seek_to(bar: Rect, at: Position, ctx: &ViewCtx<'_>) -> Option<Intent> {
    let duration = ctx.status.duration.filter(|duration| !duration.is_zero())?;
    let cell = u32::from(at.x.clamp(bar.x, bar.right() - 1) - bar.x);
    let to = if cell == 0 {
        Duration::ZERO
    } else {
        duration * (2 * cell + 1) / (2 * u32::from(bar.width))
    };
    Some(Intent::Transport(Transport::SeekTo(to)))
}

/// The tab bar: the modes (or the picker's breadcrumb), then a toast, else a tag write or the scan
/// under way, else the shown view's `status`. Returns where each mode's tab is.
fn render_tabs(
    frame: &mut Frame<'_>,
    area: Rect,
    crumb: Option<&str>,
    status: Option<&str>,
    home: &Path,
    ctx: &ViewCtx<'_>,
) -> Vec<(Rect, ManagerMode)> {
    let keys = [
        Action::ShowLibrary,
        Action::ShowQueue,
        Action::ShowPlaylists,
        Action::ShowSources,
        Action::ShowSettings,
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
    let scan = ctx.scans.first();
    let label = scan.map(|scan| tilde(Path::new(&scan.name), home));
    let writing = ctx.tag_write.map(|write| {
        format!(
            "{} Writing tags {}/{}",
            ctx.icons.writing, write.done, write.total
        )
    });
    let status = match (ctx.toasts.current(ctx.now), scan, &label, status) {
        (Some(toast), ..) => TabStatus::Toast {
            text: &toast.text,
            error: toast.error,
        },
        // A tag write waits for scans, so it's the one under way.
        (None, ..) if writing.is_some() => TabStatus::Text(writing.as_deref().unwrap_or_default()),
        (None, Some(scan), Some(label), _) => TabStatus::Scan {
            label,
            ratio: scan.ratio(),
        },
        (None, _, _, Some(text)) => TabStatus::Text(text),
        _ => TabStatus::None,
    };
    let bar = TabBar::new(&tabs, ctx.ui.mode.index(), ctx.theme, ctx.icons)
        .breadcrumb(crumb)
        .status(status)
        .progress_style(ctx.ui.progress);
    let areas = bar
        .tab_areas(area)
        .into_iter()
        .map(|(rect, index)| (rect, ManagerMode::ALL[index]))
        .collect();
    frame.render_widget(bar, area);
    areas
}

/// The player, returning where its position bar is.
/// Draws the player in `area`, and says where its position bar and its details line are.
fn render_player(
    frame: &mut Frame<'_>,
    area: Rect,
    layout: PlayerLayout,
    ctx: &ViewCtx<'_>,
) -> (Option<Rect>, Option<Rect>) {
    if area.is_empty() {
        return (None, None);
    }
    let entry = ctx.playing;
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
        .layout(layout)
        .time_right(ctx.ui.time_right)
        .replay_gain(ctx.ui.replay_gain)
        .progress_style(ctx.ui.progress)
        .show_editions(ctx.ui.show_editions)
        .idle_keys(&library, &queue);
    if let Some(painter) = ctx.art {
        panel = panel.artwork(painter);
    }
    let bar = panel.bar_area(area);
    let details = panel.details_row(area);
    frame.render_widget(panel, area);
    (bar, details)
}

fn global_help(ctx: &ViewCtx<'_>) -> Vec<HelpItem> {
    ctx.keymap.help_bar(KeyContext::Global, ctx.ui.keys)
}

fn render_help(frame: &mut Frame<'_>, area: Rect, items: &[HelpItem], ctx: &ViewCtx<'_>) {
    frame.render_widget(HelpBar::new(items, ctx.theme), area);
}

/// In full screen, the bars' rows and the player's on their own backgrounds (`bar` and
/// `player.panel`), over the `text` laid under everything, before anything's drawn on them.
/// Inline, they stay on `text`'s.
fn lay_backgrounds(
    frame: &mut Frame<'_>,
    tabs: Option<Rect>,
    player: Rect,
    help: Option<Rect>,
    ctx: &ViewCtx<'_>,
) {
    if ctx.ui.inline {
        return;
    }
    let buf = frame.buffer_mut();
    let bar = ctx.theme.style(StyleKey::Bar);
    for row in tabs.into_iter().chain(help) {
        buf.set_style(row, bar);
    }
    buf.set_style(player, ctx.theme.style(StyleKey::PlayerPanel));
}

/// A toast in a row of its own where the tab bar isn't shown, after a space if `pad`, over
/// what's drawn there. The row goes back to its background first: `text`'s, and in full screen
/// `under`'s over it (the help bar's or the player's).
fn render_toast(
    frame: &mut Frame<'_>,
    area: Rect,
    under: StyleKey,
    toast: &Toast,
    pad: bool,
    ctx: &ViewCtx<'_>,
) {
    let key = if toast.error {
        StyleKey::ToastError
    } else {
        StyleKey::Toast
    };
    let pad = if pad { " " } else { "" };
    let room = usize::from(area.width).saturating_sub(pad.len());
    let text = ellipsize_end(&toast.text, room);
    let buf = frame.buffer_mut();
    let text_style = ctx.theme.style(StyleKey::Text);
    let under = (!ctx.ui.inline).then(|| ctx.theme.style(under));
    for x in area.left()..area.right() {
        if let Some(cell) = buf.cell_mut(Position::new(x, area.y)) {
            cell.reset();
            cell.set_style(text_style);
            if let Some(under) = under {
                cell.set_style(under);
            }
        }
    }
    let line = Line::from(vec![
        Span::raw(pad),
        Span::styled(text, ctx.theme.style(key)),
    ]);
    frame.render_widget(line, area);
}
