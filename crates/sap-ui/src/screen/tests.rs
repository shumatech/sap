// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use sap_core::model::{
    AlbumRow, ArtistRow, AudioProperties, Codec, Locator, SourceRow, Track, TrackRow,
};
use sap_core::ports::{
    ArtistScope, ArtistView, Browse, LibraryError, LibraryRead, Totals, TrackSet,
};
use sap_core::queue::{PlayQueue, QueueOp};
use sap_core::status::{PlayState, PlayerStatus};

use super::*;
use crate::component::UiState;
use crate::graphics::testing::{FakeArt, blocks_cache};
use crate::graphics::{ArtPainter, ArtworkCache};
use crate::keymap::{Keymap, Preset, parse_sequence};
use crate::snapshot;
use crate::theme::{Icons, Theme};
use crate::widgets::{Borders, PlayerLayout};

/// A library with nothing in it.
struct NoLibrary;

impl LibraryRead for NoLibrary {
    fn sources(&self) -> Result<Vec<SourceRow>, LibraryError> {
        Ok(Vec::new())
    }

    fn artists(&self, _: ArtistView, _: &Browse) -> Result<Vec<ArtistRow>, LibraryError> {
        Ok(Vec::new())
    }

    fn albums(&self, _: ArtistScope, _: &Browse) -> Result<Vec<AlbumRow>, LibraryError> {
        Ok(Vec::new())
    }

    fn track_rows(&self, _: &TrackSet, _: &Browse) -> Result<Vec<TrackRow>, LibraryError> {
        Ok(Vec::new())
    }

    fn tracks(&self, _: &TrackSet, _: &Browse) -> Result<Vec<Track>, LibraryError> {
        Ok(Vec::new())
    }

    fn totals(&self, _: ArtistView, _: ArtistScope, _: &Browse) -> Result<Totals, LibraryError> {
        Ok(Totals::default())
    }
}

/// Everything a [`ViewCtx`] borrows.
struct World {
    queue: PlayQueue,
    status: PlayerStatus,
    theme: Theme,
    icons: Icons,
    keymap: Keymap,
    ui: UiState,
}

impl World {
    fn new() -> Self {
        Self {
            queue: PlayQueue::new(),
            status: PlayerStatus::default(),
            theme: Theme::default(),
            icons: Icons::default(),
            keymap: Keymap::defaults(),
            ui: UiState::default(),
        }
    }

    /// With a track playing.
    fn playing() -> Self {
        let mut world = Self::new();
        let mut track = Track::untagged(
            Locator::File("/music/Rush/Moving Pictures/01 Tom Sawyer.flac".into()),
            AudioProperties::new(Codec::Flac),
        );
        track.title = Some("Tom Sawyer".into());
        track.artist = Some("Rush".into());
        track.album = Some("Moving Pictures".into());
        track.year = Some(1981);
        track.track_no = Some(1);
        let other = Track {
            title: Some("Red Barchetta".into()),
            ..track.clone()
        };
        let ids = world
            .queue
            .apply(QueueOp::Append(vec![Arc::new(track), Arc::new(other)]));
        world.status = PlayerStatus {
            state: PlayState::Playing,
            entry: Some(ids[0]),
            position: Duration::from_secs(62),
            duration: Some(Duration::from_secs(276)),
            volume: 80,
            muted: false,
        };
        world
    }

    fn ctx(&self) -> ViewCtx<'_> {
        ViewCtx {
            queue: &self.queue,
            status: &self.status,
            library: &NoLibrary,
            theme: &self.theme,
            icons: &self.icons,
            keymap: &self.keymap,
            ui: &self.ui,
            art: None,
        }
    }
}

/// Presses `keys` (config text), collecting the intents.
fn press(screen: &mut Screen, world: &World, keys: &str) -> Vec<Intent> {
    parse_sequence(keys)
        .unwrap()
        .into_iter()
        .filter_map(|chord| screen.key(chord, &world.ctx()))
        .collect()
}

#[test]
fn global_keys_become_intents_in_both_display_modes() {
    let cases = [
        ("space", Intent::Transport(Transport::PlayPause)),
        (".", Intent::Transport(Transport::Next)),
        (">", Intent::Transport(Transport::Next)),
        (",", Intent::Transport(Transport::Previous)),
        ("<", Intent::Transport(Transport::Previous)),
        ("]", Intent::Transport(Transport::SeekForward)),
        ("[", Intent::Transport(Transport::SeekBack)),
        ("}", Intent::Transport(Transport::SeekForwardLarge)),
        ("{", Intent::Transport(Transport::SeekBackLarge)),
        ("+", Intent::Transport(Transport::VolumeUp)),
        ("=", Intent::Transport(Transport::VolumeUp)),
        ("-", Intent::Transport(Transport::VolumeDown)),
        ("*", Intent::Transport(Transport::Mute)),
        ("ctrl-r", Intent::Transport(Transport::CycleRepeat)),
        ("ctrl-x", Intent::Transport(Transport::Stop)),
        ("1", Intent::Show(ManagerMode::Library)),
        ("2", Intent::Show(ManagerMode::Queue)),
        ("3", Intent::Show(ManagerMode::Playlists)),
        ("4", Intent::Show(ManagerMode::Sources)),
        ("ctrl-f", Intent::ToggleDisplay),
        ("ctrl-p", Intent::ToggleLayout),
        ("ctrl-l", Intent::Redraw),
        ("ctrl-z", Intent::Suspend),
        ("q", Intent::Quit),
        ("ctrl-c", Intent::Quit),
    ];
    for inline in [false, true] {
        for mode in ManagerMode::ALL {
            let mut world = World::new();
            world.ui.inline = inline;
            world.ui.mode = mode;
            let mut screen = Screen::new();
            for (key, intent) in &cases {
                assert_eq!(
                    press(&mut screen, &world, key),
                    std::slice::from_ref(intent),
                    "{key} in {mode:?}, inline {inline}"
                );
            }
            assert_eq!(press(&mut screen, &world, "? x f5"), [], "not global");
        }
    }
}

/// A view that records what it's given, and handles `claims`.
struct Recorder {
    context: KeyContext,
    claims: Vec<(Action, Handled)>,
    actions: Vec<Action>,
    typed: Vec<KeyChord>,
}

impl Recorder {
    fn new(context: KeyContext) -> Self {
        Self {
            context,
            claims: Vec::new(),
            actions: Vec::new(),
            typed: Vec::new(),
        }
    }
}

impl Component for Recorder {
    fn context(&self) -> KeyContext {
        self.context
    }

    fn handle(&mut self, action: Action, _ctx: &ViewCtx<'_>) -> Handled {
        self.actions.push(action);
        self.claims
            .iter()
            .find(|(claimed, _)| *claimed == action)
            .map_or(Handled::Ignored, |(_, handled)| handled.clone())
    }

    fn key(&mut self, chord: KeyChord, _ctx: &ViewCtx<'_>) -> Handled {
        self.typed.push(chord);
        Handled::Consumed
    }

    fn render(&mut self, _frame: &mut Frame<'_>, _area: Rect, _ctx: &ViewCtx<'_>) {}
}

/// A recorder the test keeps a hold of while the screen owns the view.
struct Shared(Rc<RefCell<Recorder>>);

impl Component for Shared {
    fn context(&self) -> KeyContext {
        self.0.borrow().context()
    }

    fn handle(&mut self, action: Action, ctx: &ViewCtx<'_>) -> Handled {
        self.0.borrow_mut().handle(action, ctx)
    }

    fn key(&mut self, chord: KeyChord, ctx: &ViewCtx<'_>) -> Handled {
        self.0.borrow_mut().key(chord, ctx)
    }

    fn render(&mut self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        self.0.borrow_mut().render(frame, area, ctx);
    }
}

/// Runs `test` with a recorder as the focused mode's view, then returns what it saw.
fn with_recorder(
    recorder: Recorder,
    world: &World,
    test: impl FnOnce(&mut Screen),
) -> (Vec<Action>, Vec<KeyChord>) {
    let shared = Rc::new(RefCell::new(recorder));
    let mut screen = Screen::new();
    screen.set_view(world.ui.mode, Box::new(Shared(Rc::clone(&shared))));
    test(&mut screen);
    let recorder = shared.borrow();
    (recorder.actions.clone(), recorder.typed.clone())
}

#[test]
fn the_focused_view_gets_keys_first() {
    let mut world = World::new();
    world.ui.mode = ManagerMode::Queue;
    let mut recorder = Recorder::new(KeyContext::Queue);
    recorder.claims = vec![
        (Action::PlayPause, Handled::Consumed),
        (
            Action::Activate,
            Handled::Intent(Intent::Transport(Transport::Next)),
        ),
    ];
    let (actions, _) = with_recorder(recorder, &world, |screen| {
        assert_eq!(press(screen, &world, "space"), [], "consumed by the view");
        assert_eq!(
            press(screen, &world, "enter"),
            [Intent::Transport(Transport::Next)],
            "the view's own intent"
        );
        assert_eq!(
            press(screen, &world, "q"),
            [Intent::Quit],
            "ignored, so global"
        );
        assert_eq!(
            press(screen, &world, "K"),
            [],
            "a queue key the view ignored"
        );
    });
    assert_eq!(
        actions,
        [
            Action::PlayPause,
            Action::Activate,
            Action::Quit,
            Action::MoveUp
        ]
    );

    // Inline, no view sees keys.
    world.ui.inline = true;
    let (actions, typed) = with_recorder(Recorder::new(KeyContext::Queue), &world, |screen| {
        assert_eq!(press(screen, &world, "enter K x"), []);
    });
    assert!(actions.is_empty() && typed.is_empty());
}

#[test]
fn text_fields_get_typing_and_ctrl_chords_stay_global() {
    let mut world = World::new();
    world.ui.mode = ManagerMode::Library;
    let (actions, typed) = with_recorder(Recorder::new(KeyContext::Filter), &world, |screen| {
        assert_eq!(
            press(screen, &world, "q space 1 a"),
            [],
            "typed, not global"
        );
        assert_eq!(
            press(screen, &world, "ctrl-r"),
            [Intent::Transport(Transport::CycleRepeat)]
        );
    });
    assert_eq!(typed, parse_sequence("q space 1 a").unwrap());
    assert_eq!(actions, [Action::CycleRepeat]);
}

#[test]
fn sequences_wait_for_their_second_key() {
    let mut world = World::new();
    world.ui.mode = ManagerMode::Queue;
    world.keymap = Keymap::build(Preset::Vim, std::iter::empty::<(&str, Vec<String>)>()).0;
    let (actions, _) = with_recorder(Recorder::new(KeyContext::Queue), &world, |screen| {
        assert_eq!(press(screen, &world, "g"), []);
        assert!(screen.is_pending());
        assert_eq!(press(screen, &world, "g"), []);
        assert!(!screen.is_pending());
        assert_eq!(press(screen, &world, "g q"), [Intent::Quit], "q on its own");
    });
    assert_eq!(actions, [Action::Top, Action::Quit]);
}

/// Draws with block artwork, once to ask for it and again when it's ready.
fn render_with_art(
    screen: &mut Screen,
    world: &World,
    cache: &mut ArtworkCache,
    width: u16,
    height: u16,
) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    for _ in 0..2 {
        let painter = ArtPainter::new(cache);
        let ctx = ViewCtx {
            art: Some(&painter),
            ..world.ctx()
        };
        terminal.draw(|frame| screen.render(frame, &ctx)).unwrap();
        let used = painter.into_used();
        cache.update(used);
        cache.poll();
    }
    snapshot::describe(terminal.backend().buffer())
}

fn render(screen: &mut Screen, world: &World, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| screen.render(frame, &world.ctx()))
        .unwrap();
    snapshot::describe(terminal.backend().buffer())
}

#[test]
fn screens() {
    let mut out = String::new();
    let mut screen = Screen::new();
    let idle = World::new();
    let _ = writeln!(out, "full screen, nothing playing");
    out.push_str(&render(&mut screen, &idle, 80, 16));

    let mut playing = World::playing();
    playing.ui.mode = ManagerMode::Queue;
    let _ = writeln!(out, "full screen, queue, playing");
    out.push_str(&render(&mut screen, &playing, 80, 16));

    playing.ui.layout = PlayerLayout::Expanded;
    playing.ui.mode = ManagerMode::Sources;
    let _ = writeln!(out, "full screen, sources, expanded");
    out.push_str(&render(&mut screen, &playing, 80, 16));

    playing.ui.borders = Borders::Minimal;
    let _ = writeln!(out, "full screen, minimal borders");
    out.push_str(&render(&mut screen, &playing, 80, 16));
    playing.ui.borders = Borders::Full;

    playing.ui.layout = PlayerLayout::Compact;
    playing.ui.inline = true;
    let _ = writeln!(out, "inline");
    out.push_str(&render(&mut screen, &playing, 80, 5));

    let _ = writeln!(out, "too small for the manager");
    playing.ui.inline = false;
    out.push_str(&render(&mut screen, &playing, 40, 6));
    insta::assert_snapshot!(out);
}

#[test]
fn the_screen_is_arranged_for_its_size() {
    let arrange = |inline, layout, width, height| {
        let ui = UiState {
            inline,
            layout,
            ..UiState::default()
        };
        let Arrangement {
            layout,
            manager,
            help,
        } = Arrangement::new(&ui, Size::new(width, height));
        (layout == PlayerLayout::Expanded, manager, help)
    };
    let (compact, expanded) = (PlayerLayout::Compact, PlayerLayout::Expanded);
    // Full screen: the manager's 6 rows, the player, the tab bar and the help bar.
    assert_eq!(arrange(false, expanded, 80, 16), (true, true, true));
    assert_eq!(
        arrange(false, expanded, 80, 15),
        (false, true, true),
        "compact first"
    );
    assert_eq!(arrange(false, compact, 80, 12), (false, true, true));
    assert_eq!(
        arrange(false, compact, 80, 11),
        (false, false, true),
        "then no manager"
    );
    assert_eq!(
        arrange(false, expanded, 59, 40),
        (false, true, true),
        "narrow"
    );
    assert_eq!(
        arrange(false, compact, 29, 11),
        (false, true, false),
        "no help bar"
    );
    // Inline: only the width counts.
    assert_eq!(arrange(true, expanded, 60, 3), (true, false, true));
    assert_eq!(arrange(true, expanded, 59, 3), (false, false, true));
    assert_eq!(arrange(true, compact, 30, 3), (false, false, true));
    assert_eq!(arrange(true, compact, 29, 3), (false, false, false));

    let inline = |layout, width| {
        let ui = UiState {
            inline: true,
            layout,
            ..UiState::default()
        };
        Arrangement::new(&ui, Size::new(width, 24)).inline_height()
    };
    assert_eq!(
        [
            inline(expanded, 80),
            inline(expanded, 50),
            inline(compact, 20)
        ],
        [9, 5, 4]
    );
}

#[test]
fn a_screen_too_short_for_the_manager_takes_only_global_keys() {
    let mut world = World::new();
    world.ui.mode = ManagerMode::Queue;
    let (actions, typed) = with_recorder(Recorder::new(KeyContext::Queue), &world, |screen| {
        let _ = render(screen, &world, 80, 11);
        assert_eq!(screen.context(&world.ctx()), KeyContext::Global);
        assert_eq!(press(screen, &world, "enter K x q"), [Intent::Quit]);
        // Taller again, the view has them.
        let _ = render(screen, &world, 80, 12);
        assert_eq!(screen.context(&world.ctx()), KeyContext::Queue);
    });
    assert!(actions.is_empty() && typed.is_empty());
}

/// The §7.3 sizes, in each layout, full screen and inline.
#[test]
fn snapshot_sizes() {
    for (width, height) in [(40, 12), (80, 24), (120, 40), (200, 60)] {
        let mut out = String::new();
        let mut screen = Screen::new();
        let mut world = World::playing();
        world.ui.mode = ManagerMode::Queue;
        for layout in [PlayerLayout::Compact, PlayerLayout::Expanded] {
            world.ui.layout = layout;
            world.ui.inline = false;
            let _ = writeln!(out, "full screen, {layout:?}");
            out.push_str(&render(&mut screen, &world, width, height));
            world.ui.inline = true;
            let rows = Arrangement::new(&world.ui, Size::new(width, height)).inline_height();
            let _ = writeln!(out, "inline, {layout:?}");
            out.push_str(&render(&mut screen, &world, width, rows));
        }
        insta::assert_snapshot!(format!("{width}x{height}"), out);
    }
}

/// Each side of each rule in §3.13 and §3.5.
#[test]
fn snapshot_boundaries() {
    let mut out = String::new();
    let mut screen = Screen::new();
    let mut cache = blocks_cache(Arc::new(FakeArt::default()));
    let mut world = World::playing();
    world.ui.mode = ManagerMode::Queue;
    world.ui.layout = PlayerLayout::Expanded;
    for (inline, width, height, note) in [
        (false, 80, 16, "expanded fits"),
        (false, 80, 15, "expanded drops to compact"),
        (false, 80, 12, "the manager fits"),
        (false, 80, 11, "too short for the manager"),
        (false, 59, 24, "narrow"),
        (true, 60, 9, "inline, expanded fits"),
        (true, 59, 5, "inline, compact"),
        (true, 40, 5, "inline, with artwork room"),
        (true, 39, 5, "inline, no artwork"),
        (true, 29, 4, "inline, no help bar"),
    ] {
        world.ui.inline = inline;
        let _ = writeln!(out, "{note} ({width}×{height})");
        out.push_str(&render_with_art(
            &mut screen,
            &world,
            &mut cache,
            width,
            height,
        ));
    }
    insta::assert_snapshot!(out);
}
