// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::cell::RefCell;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::style::Style;

use super::*;
use crate::component::UiState;
use crate::graphics::testing::{FakeArt, blocks_cache};
use crate::graphics::{ArtPainter, ArtworkCache};
use crate::keymap::{Keymap, Preset, parse_sequence};
use crate::snapshot;
use crate::testing::World;
use crate::widgets::{Borders, PlayerLayout};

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
            assert_eq!(press(&mut screen, &world, "f5 f6"), [], "not global");
            // `?` opens the help overlay, in full screen.
            let full = (inline).then_some(Intent::Show(mode));
            assert_eq!(press(&mut screen, &world, "?"), Vec::from_iter(full));
            assert!(screen.help_overlay().is_some());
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

    // `ui.inline_help = false`: the inline player alone; a full screen keeps its bar.
    let hidden = |inline, layout, width, height| {
        let ui = UiState {
            inline,
            layout,
            hide_inline_help: true,
            ..UiState::default()
        };
        let arranged = Arrangement::new(&ui, Size::new(width, height));
        (arranged.help, arranged.inline_height())
    };
    assert_eq!(hidden(true, expanded, 80, 24), (false, 8));
    assert_eq!(hidden(true, compact, 80, 24), (false, 4));
    assert!(hidden(false, compact, 80, 24).0, "full screen");
    assert!(
        hidden(false, compact, 80, 6).0,
        "full screen, too short for the manager"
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

/// A view whose `⏎` opens the file picker to add a source from `start`.
struct Opener(PathBuf);

impl Component for Opener {
    fn context(&self) -> KeyContext {
        KeyContext::Sources
    }

    fn handle(&mut self, action: Action, _ctx: &ViewCtx<'_>) -> Handled {
        if action == Action::Activate {
            Handled::Intent(Intent::OpenPicker(PickerRequest {
                purpose: crate::intent::PickerPurpose::AddSource,
                start: Some(self.0.clone()),
            }))
        } else {
            Handled::Ignored
        }
    }

    fn render(&mut self, frame: &mut Frame<'_>, area: Rect, _ctx: &ViewCtx<'_>) {
        frame
            .buffer_mut()
            .set_string(area.x, area.y, "the opener", Style::new());
    }
}

#[test]
fn the_picker_covers_the_mode_that_opened_it_until_it_closes() {
    let music = tempfile::tempdir().unwrap();
    std::fs::create_dir(music.path().join("Jazz")).unwrap();
    let mut screen = Screen::new();
    screen.set_view(
        ManagerMode::Sources,
        Box::new(Opener(music.path().to_owned())),
    );
    let mut world = World::new();
    world.ui.mode = ManagerMode::Sources;
    assert_eq!(
        press(&mut screen, &world, "enter"),
        [],
        "the screen opens it"
    );
    assert!(screen.picker(ManagerMode::Sources).is_some());
    assert_eq!(screen.context(&world.ctx()), KeyContext::Picker);
    let shown = render(&mut screen, &world, 80, 12);
    assert!(shown.contains("4 Sources › Add source"), "{shown}");
    assert!(!shown.contains("2 Queue"), "only the breadcrumb: {shown}");
    assert!(shown.contains("directories only"), "{shown}");

    // Another mode shows its own view; coming back, the picker is still there.
    world.ui.mode = ManagerMode::Queue;
    assert!(!render(&mut screen, &world, 80, 12).contains("Add source"));
    world.ui.mode = ManagerMode::Sources;
    assert!(render(&mut screen, &world, 80, 12).contains("Add source"));

    // `Esc` closes it.
    assert_eq!(press(&mut screen, &world, "esc"), []);
    assert!(screen.picker(ManagerMode::Sources).is_none());
    assert!(render(&mut screen, &world, 80, 12).contains("the opener"));

    // `⏎` on a directory picks it, and closes the picker.
    press(&mut screen, &world, "enter");
    assert_eq!(
        press(&mut screen, &world, "down down enter"),
        [Intent::Picked {
            purpose: crate::intent::PickerPurpose::AddSource,
            path: music.path().join("Jazz"),
        }]
    );
    assert!(screen.picker(ManagerMode::Sources).is_none());
}

#[test]
fn opening_a_playlist_starts_where_the_picker_was_left() {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join("Downloads/Archive")).unwrap();
    let mut screen = Screen::new();
    screen.set_places(Places {
        home: home.path().to_owned(),
        music: None,
    });
    let mut world = World::new();
    world.ui.mode = ManagerMode::Playlists;
    let open = |screen: &mut Screen| {
        screen.open_picker(
            ManagerMode::Playlists,
            PickerRequest {
                purpose: crate::intent::PickerPurpose::OpenPlaylist,
                start: None,
            },
        );
    };
    open(&mut screen);
    let dir = |screen: &Screen| {
        screen
            .picker(ManagerMode::Playlists)
            .unwrap()
            .dir()
            .to_owned()
    };
    assert_eq!(dir(&screen), home.path(), "the first time: home");
    press(&mut screen, &world, "right right esc");
    assert_eq!(
        screen.playlist_dir(),
        Some(home.path().join("Downloads/Archive").as_path())
    );
    open(&mut screen);
    assert_eq!(dir(&screen), home.path().join("Downloads/Archive"));
}

#[test]
fn enter_on_a_source_shows_the_library_filtered_to_it() {
    let mut world = World::new();
    world.library = crate::testing::FakeLibrary::mockup();
    world.library.sources = vec![sap_core::model::SourceRow {
        id: sap_core::model::SourceId(1),
        kind: "folder".to_owned(),
        name: "/music".to_owned(),
        location: "/music".to_owned(),
        artist_count: 0,
        album_count: 0,
        track_count: 0,
        hidden_count: 0,
        size: 0,
        last_scan: None,
        status: sap_core::model::SourceStatus::Ok,
    }];
    world.ui.mode = ManagerMode::Sources;
    let mut screen = Screen::new();
    assert_eq!(
        press(&mut screen, &world, "enter"),
        [Intent::Show(ManagerMode::Library)]
    );
    world.ui.mode = ManagerMode::Library;
    let shown = render(&mut screen, &world, 100, 16);
    assert!(shown.contains("Filter ▏source=\"/music\""), "{shown}");
}

#[test]
fn the_tab_bar_shows_a_scan_under_way_over_the_views_status() {
    let mut world = World::new();
    world.ui.mode = ManagerMode::Library;
    world.scans = vec![crate::component::Scan {
        source: sap_core::model::SourceId(1),
        name: "/home/u/Music".to_owned(),
        read: 21,
        total: 50,
    }];
    let mut screen = Screen::new();
    screen.set_places(Places {
        home: "/home/u".into(),
        music: None,
    });
    let shown = render(&mut screen, &world, 100, 12);
    assert!(shown.contains("↻ ~/Music"), "{shown}");
    assert!(shown.contains("42%"), "{shown}");
}

#[test]
fn a_toast_shows_over_the_scan_and_inline_in_the_help_row() {
    let mut out = String::new();
    let mut world = World::playing();
    world.scans = vec![crate::component::Scan {
        source: sap_core::model::SourceId(1),
        name: "/home/u/Music".to_owned(),
        read: 21,
        total: 50,
    }];
    world.toasts.info("Added 12 tracks to the queue");
    let mut screen = Screen::new();
    let _ = writeln!(out, "full screen, over a scan");
    out.push_str(&render(&mut screen, &world, 80, 12));

    world
        .toasts
        .error("Couldn't play Black Dog — skipped (unsupported codec)");
    world.ui.inline = true;
    let _ = writeln!(out, "inline, an error, in the help row");
    out.push_str(&render(&mut screen, &world, 80, 5));
    let _ = writeln!(out, "too narrow for the help row: on the details line");
    out.push_str(&render(&mut screen, &world, 28, 4));
    insta::assert_snapshot!(out);
}

#[test]
fn without_its_help_bar_the_inline_player_shows_toasts_on_its_details_line() {
    let mut out = String::new();
    let mut world = World::playing();
    world.ui.inline = true;
    world.ui.hide_inline_help = true;
    let mut screen = Screen::new();
    for layout in [PlayerLayout::Compact, PlayerLayout::Expanded] {
        world.ui.layout = layout;
        let rows = Arrangement::new(&world.ui, Size::new(80, 24)).inline_height();
        world.toasts = crate::toast::Toasts::default();
        let _ = writeln!(out, "{layout:?}, no help bar");
        out.push_str(&render(&mut screen, &world, 80, rows));
        world.toasts.info("Volume 85%");
        let _ = writeln!(out, "{layout:?}, a toast");
        out.push_str(&render(&mut screen, &world, 80, rows));
    }
    world.ui.layout = PlayerLayout::Compact;
    world.ui.inline = false;
    world.toasts = crate::toast::Toasts::default();
    let _ = writeln!(out, "full screen keeps its help bar");
    out.push_str(&render(&mut screen, &world, 80, 5));
    insta::assert_snapshot!(out);
}

#[test]
fn bang_opens_the_error_view_over_any_mode_until_esc() {
    let mut world = World::playing();
    world.ui.mode = ManagerMode::Queue;
    world
        .toasts
        .error("Couldn't play Black Dog — skipped (unsupported codec)");
    let mut screen = Screen::new();
    let _ = render(&mut screen, &world, 80, 16);
    assert_eq!(press(&mut screen, &world, "!"), []);
    assert!(screen.shows_errors());
    assert_eq!(screen.context(&world.ctx()), KeyContext::Errors);
    let shown = render(&mut screen, &world, 80, 16);
    insta::assert_snapshot!(shown);

    // Global keys still work under it; the queue doesn't get its keys.
    assert_eq!(
        press(&mut screen, &world, "space"),
        [Intent::Transport(Transport::PlayPause)]
    );
    assert_eq!(press(&mut screen, &world, "d"), []);
    assert_eq!(press(&mut screen, &world, "esc"), []);
    assert!(!screen.shows_errors());
    assert_eq!(screen.context(&world.ctx()), KeyContext::Queue);

    // `!` closes it too.
    press(&mut screen, &world, "! !");
    assert!(!screen.shows_errors());
}

#[test]
fn bang_inline_goes_full_screen_to_show_the_errors() {
    let mut world = World::playing();
    world.ui.inline = true;
    let mut screen = Screen::new();
    let _ = render(&mut screen, &world, 80, 5);
    assert_eq!(
        press(&mut screen, &world, "!"),
        [Intent::Show(world.ui.mode)]
    );
    assert!(screen.shows_errors());
    world.ui.inline = false;
    let shown = render(&mut screen, &world, 80, 16);
    assert!(
        shown.contains("Nothing has gone wrong since sap started."),
        "{shown}"
    );
}

#[test]
fn enter_in_the_help_overlay_runs_the_command_on_the_view_under_it() {
    let mut world = World::new();
    world.ui.mode = ManagerMode::Queue;
    let (actions, typed) = with_recorder(Recorder::new(KeyContext::Queue), &world, |screen| {
        let _ = render(screen, &world, 80, 16);
        assert_eq!(press(screen, &world, "?"), []);
        assert_eq!(screen.context(&world.ctx()), KeyContext::HelpOverlay);
        let shown = render(screen, &world, 80, 16);
        assert!(shown.contains("Keys · Queue"), "{shown}");
        assert!(shown.contains("⏎ run"), "the help bar: {shown}");
        // Typing goes to the search, not the view.
        assert_eq!(press(screen, &world, "s e l e c t space a l l enter"), []);
        assert!(screen.help_overlay().is_none(), "it closes to run it");
        assert_eq!(screen.context(&world.ctx()), KeyContext::Queue);
    });
    // The view is offered `?` first, as every key; then the command.
    assert_eq!(actions, [Action::Help, Action::SelectAll]);
    assert_eq!(typed, []);
}

#[test]
fn a_global_command_from_the_help_overlay_is_an_intent() {
    let world = World::new();
    let mut screen = Screen::new();
    let _ = render(&mut screen, &world, 80, 16);
    assert_eq!(
        press(&mut screen, &world, "? m u t e enter"),
        [Intent::Transport(Transport::Mute)]
    );
    // Esc closes it without running anything; global chords still work while it's open.
    assert_eq!(
        press(&mut screen, &world, "? ctrl-r"),
        [Intent::Transport(Transport::CycleRepeat)]
    );
    assert_eq!(press(&mut screen, &world, "esc"), []);
    assert!(screen.help_overlay().is_none());
}

/// The text of `buffer`'s row `y`, from column `x`, `len` cells.
fn cells(terminal: &Terminal<TestBackend>, x: u16, y: u16, len: u16) -> String {
    let buffer = terminal.backend().buffer();
    (x..x + len).map(|x| buffer[(x, y)].symbol()).collect()
}

fn draw(screen: &mut Screen, world: &World, width: u16, height: u16) -> Terminal<TestBackend> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| screen.render(frame, &world.ctx()))
        .unwrap();
    terminal
}

fn click(screen: &mut Screen, world: &World, kind: MouseKind, x: u16, y: u16) -> Option<Intent> {
    screen.mouse(Mouse::new(kind, x, y), &world.ctx())
}

const fn seek(to: Duration) -> Intent {
    Intent::Transport(Transport::SeekTo(to))
}

/// The middle of `cell` of a bar `width` cells wide, along a 4:36 track.
fn middle(cell: u32, width: u32) -> Intent {
    seek(Duration::from_secs(276) * (2 * cell + 1) / (2 * width))
}

#[test]
fn a_click_on_the_position_bar_seeks_where_the_knob_would_be() {
    let world = World::playing();
    let length = Duration::from_secs(276);
    for layout in [PlayerLayout::Compact, PlayerLayout::Expanded] {
        let mut world = World::playing();
        world.ui.layout = layout;
        let mut screen = Screen::new();
        let terminal = draw(&mut screen, &world, 80, 24);
        let bar = screen.hits.bar.expect("a bar");
        // `1:02 ━━━━●···· 4:36`
        assert_eq!(cells(&terminal, bar.x - 5, bar.y, 5), "1:02 ", "{layout:?}");
        assert_eq!(
            cells(&terminal, bar.right(), bar.y, 5),
            " 4:36",
            "{layout:?}"
        );
        let width = u32::from(bar.width);
        let press = |screen: &mut Screen, x| click(screen, &world, MouseKind::Press, x, bar.y);
        assert_eq!(press(&mut screen, bar.x), Some(seek(Duration::ZERO)));
        assert_eq!(
            press(&mut screen, bar.x + 10),
            Some(middle(10, width)),
            "{layout:?}"
        );
        assert_eq!(
            press(&mut screen, bar.right() - 1),
            Some(middle(width - 1, width))
        );
        // The times beside it aren't the bar: they're the rest of the player.
        let toggle = Some(Intent::Transport(Transport::PlayPause));
        assert_eq!(press(&mut screen, bar.x - 2), toggle);
        assert_eq!(press(&mut screen, bar.right() + 1), toggle);
    }
    let mut screen = Screen::new();
    draw(&mut screen, &world, 80, 24);
    let bar = screen.hits.bar.unwrap();
    let width = u32::from(bar.width);
    // The knob lands on the cell clicked, even half a cell short.
    let knob = |to: Duration| {
        let early = (length / (2 * width)).saturating_sub(Duration::from_millis(1));
        let to = to.saturating_sub(early).as_nanos();
        u16::try_from(to * u128::from(width) / length.as_nanos()).unwrap()
    };
    for cell in [0, 1, 17, bar.width - 1] {
        let Some(Intent::Transport(Transport::SeekTo(to))) =
            click(&mut screen, &world, MouseKind::Press, bar.x + cell, bar.y)
        else {
            panic!("no seek");
        };
        assert_eq!(knob(to), cell);
    }
}

#[test]
fn dragging_from_the_bar_seeks_along_it() {
    let world = World::playing();
    let mut screen = Screen::new();
    draw(&mut screen, &world, 80, 24);
    let bar = screen.hits.bar.unwrap();
    let width = u32::from(bar.width);
    let mut act = |kind, x, y| click(&mut screen, &world, kind, x, y);
    // A drag that didn't start on the bar does nothing.
    assert_eq!(act(MouseKind::Press, 3, 5), None);
    assert_eq!(act(MouseKind::Drag, bar.x + 4, bar.y), None);
    assert_eq!(act(MouseKind::Release, bar.x + 4, bar.y), None);
    assert_eq!(
        act(MouseKind::Press, bar.x + 2, bar.y),
        Some(middle(2, width))
    );
    // Once for each cell it reaches, wherever the pointer is: off the bar, the nearest end.
    assert_eq!(act(MouseKind::Drag, bar.x + 2, bar.y), None);
    assert_eq!(
        act(MouseKind::Drag, bar.x + 5, bar.y - 3),
        Some(middle(5, width))
    );
    assert_eq!(
        act(MouseKind::Drag, bar.right() + 6, bar.y),
        Some(middle(width - 1, width))
    );
    assert_eq!(act(MouseKind::Drag, bar.right() + 8, bar.y), None);
    assert_eq!(act(MouseKind::Drag, 0, bar.y), Some(seek(Duration::ZERO)));
    assert_eq!(act(MouseKind::Release, 0, bar.y), None);
    assert_eq!(act(MouseKind::Drag, bar.x + 9, bar.y), None, "it's over");
}

#[test]
fn a_click_on_a_tab_shows_its_mode() {
    let world = World::playing();
    let mut screen = Screen::new();
    let terminal = draw(&mut screen, &world, 80, 24);
    // ` sap  [1 Library]   2 Queue    3 Playlists    4 Sources`
    assert_eq!(cells(&terminal, 19, 0, 9), " 2 Queue ");
    let mut press = |x, y| click(&mut screen, &world, MouseKind::Press, x, y);
    assert_eq!(press(19, 0), Some(Intent::Show(ManagerMode::Queue)));
    assert_eq!(press(27, 0), Some(Intent::Show(ManagerMode::Queue)));
    assert_eq!(press(36, 0), Some(Intent::Show(ManagerMode::Playlists)));
    assert_eq!(press(10, 0), Some(Intent::Show(ManagerMode::Library)));
    // Between the tabs, `sap`, and the manager under them.
    assert_eq!(press(28, 0), None);
    assert_eq!(press(2, 0), None);
    assert_eq!(press(20, 1), None);
    // The wheel isn't a click.
    assert_eq!(
        click(&mut screen, &world, MouseKind::ScrollDown, 20, 0),
        None
    );
}

#[test]
fn the_help_overlay_keeps_its_mode_but_the_bar_still_seeks() {
    let world = World::playing();
    let mut screen = Screen::new();
    draw(&mut screen, &world, 80, 24);
    press(&mut screen, &world, "?");
    draw(&mut screen, &world, 80, 24);
    assert!(screen.help_overlay().is_some());
    assert_eq!(click(&mut screen, &world, MouseKind::Press, 20, 0), None);
    let bar = screen.hits.bar.unwrap();
    assert!(click(&mut screen, &world, MouseKind::Press, bar.x, bar.y).is_some());
}

#[test]
fn without_a_bar_or_full_screen_clicks_do_not_seek() {
    // Nothing playing: no bar, and the player's row is as `Space`.
    let idle = World::new();
    let mut screen = Screen::new();
    draw(&mut screen, &idle, 80, 24);
    assert_eq!(screen.hits.bar, None);
    for x in 0..80 {
        assert_eq!(
            click(&mut screen, &idle, MouseKind::Press, x, 21),
            Some(Intent::Transport(Transport::PlayPause))
        );
    }
    // Too short for the manager: the bar, but no tabs.
    let world = World::playing();
    let mut screen = Screen::new();
    draw(&mut screen, &world, 80, 6);
    assert!(screen.hits.bar.is_some());
    assert_eq!(screen.hits.tabs, Vec::new());
    // Inline: sap leaves the mouse to the terminal.
    let mut inline = World::playing();
    inline.ui.inline = true;
    let mut screen = Screen::new();
    draw(&mut screen, &inline, 80, 5);
    let bar = screen.hits.bar.unwrap();
    assert_eq!(
        click(&mut screen, &inline, MouseKind::Press, bar.x, bar.y),
        None
    );
}

/// A view that keeps what the mouse did to it.
struct MouseRecorder(Rc<RefCell<Vec<Mouse>>>);

impl Component for MouseRecorder {
    fn context(&self) -> KeyContext {
        KeyContext::LibraryArtists
    }

    fn handle(&mut self, _action: Action, _ctx: &ViewCtx<'_>) -> Handled {
        Handled::Ignored
    }

    fn mouse(&mut self, mouse: Mouse, _ctx: &ViewCtx<'_>) -> Handled {
        self.0.borrow_mut().push(mouse);
        Handled::Consumed
    }

    fn render(&mut self, _frame: &mut Frame<'_>, _area: Rect, _ctx: &ViewCtx<'_>) {}
}

fn mouse_recorder(screen: &mut Screen) -> Rc<RefCell<Vec<Mouse>>> {
    let seen = Rc::new(RefCell::new(Vec::new()));
    screen.set_view(
        ManagerMode::Library,
        Box::new(MouseRecorder(Rc::clone(&seen))),
    );
    seen
}

#[test]
fn a_second_press_soon_on_the_same_cell_is_a_double_click() {
    let mut world = World::new();
    let mut screen = Screen::new();
    let seen = mouse_recorder(&mut screen);
    draw(&mut screen, &world, 80, 24);
    let start = world.now;
    let mut at = |world: &mut World, millis, x| {
        world.now = start + Duration::from_millis(millis);
        click(&mut screen, world, MouseKind::Press, x, 5);
    };
    at(&mut world, 0, 10);
    at(&mut world, 300, 10);
    at(&mut world, 350, 10);
    at(&mut world, 400, 11);
    at(&mut world, 1000, 11);
    at(&mut world, 1401, 11);
    let kinds: Vec<MouseKind> = seen.borrow().iter().map(|mouse| mouse.kind).collect();
    assert_eq!(
        kinds,
        [
            MouseKind::Press,
            MouseKind::DoubleClick,
            MouseKind::Press,
            MouseKind::Press,
            MouseKind::Press,
            MouseKind::Press,
        ],
        "a third press starts again; another cell, or too late, is a press"
    );
}

#[test]
fn the_manager_area_gets_presses_and_the_wheel() {
    let world = World::new();
    let mut screen = Screen::new();
    let seen = mouse_recorder(&mut screen);
    draw(&mut screen, &world, 80, 24);
    for (kind, x, y) in [
        (MouseKind::ScrollDown, 10, 5),
        (MouseKind::ScrollUp, 79, 1),
        (MouseKind::Drag, 10, 5),
        (MouseKind::Release, 10, 5),
        // The tab bar, the player and the help bar.
        (MouseKind::Press, 2, 0),
        (MouseKind::ScrollDown, 10, 21),
        (MouseKind::Press, 10, 23),
    ] {
        click(&mut screen, &world, kind, x, y);
    }
    let kinds: Vec<MouseKind> = seen.borrow().iter().map(|mouse| mouse.kind).collect();
    assert_eq!(kinds, [MouseKind::ScrollDown, MouseKind::ScrollUp]);
}

#[test]
fn the_help_overlay_and_the_error_view_take_the_mouse_over_the_view() {
    let world = World::new();
    let mut screen = Screen::new();
    let seen = mouse_recorder(&mut screen);
    draw(&mut screen, &world, 80, 24);
    press(&mut screen, &world, "?");
    let first = screen.help_overlay().unwrap().highlighted();
    click(&mut screen, &world, MouseKind::ScrollDown, 10, 5);
    assert_ne!(
        screen.help_overlay().unwrap().highlighted(),
        first,
        "the wheel moves it"
    );
    click(&mut screen, &world, MouseKind::Press, 10, 5);
    assert!(screen.help_overlay().is_some());
    press(&mut screen, &world, "esc !");
    assert!(screen.shows_errors());
    for kind in [MouseKind::Press, MouseKind::ScrollDown] {
        click(&mut screen, &world, kind, 10, 5);
    }
    assert!(screen.shows_errors());
    assert_eq!(*seen.borrow(), Vec::new());
}

#[test]
fn a_click_on_the_rest_of_the_player_plays_or_pauses() {
    let toggle = Some(Intent::Transport(Transport::PlayPause));
    for layout in [PlayerLayout::Compact, PlayerLayout::Expanded] {
        let mut world = World::playing();
        world.ui.layout = layout;
        let mut screen = Screen::new();
        draw(&mut screen, &world, 80, 24);
        let player = screen.hits.player;
        assert_eq!(player.height, layout.rows(), "{layout:?}");
        let bar = screen.hits.bar.unwrap();
        // The title, the artwork's column, the last column.
        for (x, y) in [(10, player.y), (1, player.bottom() - 1), (79, player.y + 1)] {
            assert_eq!(
                click(&mut screen, &world, MouseKind::Press, x, y),
                toggle,
                "{layout:?}"
            );
        }
        assert!(matches!(
            click(&mut screen, &world, MouseKind::Press, bar.x + 3, bar.y),
            Some(Intent::Transport(Transport::SeekTo(_)))
        ));
        // A double click toggles once, and the help bar under the player isn't it.
        world.now += Duration::from_secs(1);
        assert_eq!(
            click(&mut screen, &world, MouseKind::Press, 20, player.y),
            toggle
        );
        assert_eq!(
            click(&mut screen, &world, MouseKind::Press, 20, player.y),
            None
        );
        assert_eq!(click(&mut screen, &world, MouseKind::Press, 20, 23), None);
        // A drag from the player doesn't seek, and the wheel does nothing there.
        assert_eq!(
            click(&mut screen, &world, MouseKind::Drag, bar.x + 5, bar.y),
            None
        );
        assert_eq!(
            click(&mut screen, &world, MouseKind::ScrollUp, 20, player.y),
            None
        );
    }
    // Too short for the manager, the player is still there.
    let world = World::playing();
    let mut screen = Screen::new();
    draw(&mut screen, &world, 80, 6);
    assert_eq!(click(&mut screen, &world, MouseKind::Press, 30, 1), toggle);
}

#[test]
fn a_theme_with_a_background_has_it_under_everything() {
    use ratatui::style::Color;
    let mut world = World::playing();
    world.theme = crate::theme::Theme::builtin("nord").unwrap();
    let background = world.theme.style(StyleKey::Text).bg;
    assert!(matches!(background, Some(Color::Rgb(..))), "{background:?}");
    world
        .toasts
        .error("Couldn't play Black Dog — skipped (unsupported codec)");
    for (inline, hide_help, width, height) in [
        (false, false, 80, 24),
        (true, false, 80, 5),
        (true, true, 80, 4),
    ] {
        world.ui.inline = inline;
        world.ui.hide_inline_help = hide_help;
        let mut screen = Screen::new();
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|frame| screen.render(frame, &world.ctx()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let bare = buffer
            .content()
            .iter()
            .filter(|cell| cell.bg == Color::Reset)
            .count();
        assert_eq!(bare, 0, "inline {inline}, help hidden {hide_help}");
    }
}

/// A world playing a track with every field the expanded player shows, in `theme`.
fn playing_every_field(theme: &str) -> World {
    use sap_core::model::{AudioProperties, Codec, Locator, Track};
    use sap_core::queue::QueueOp;
    let mut world = World::new();
    world.theme = crate::theme::Theme::builtin(theme).unwrap();
    let mut track = Track::untagged(
        Locator::File("/music/Rush/Moving Pictures/01 Tom Sawyer.flac".into()),
        AudioProperties::new(Codec::Flac),
    );
    track.title = Some("Tom Sawyer".into());
    track.artist = Some("Rush".into());
    track.album = Some("Moving Pictures".into());
    track.year = Some(1981);
    track.track_no = Some(1);
    track.genre = Some("Progressive Rock".into());
    world.queue.apply(QueueOp::Append(vec![Arc::new(track)]));
    world.play(0, Duration::from_secs(62));
    world
}

/// The rows of `buffer` whose every cell has the background `bg`.
fn rows_on(buffer: &ratatui::buffer::Buffer, bg: ratatui::style::Color) -> Vec<u16> {
    let area = buffer.area;
    (area.top()..area.bottom())
        .filter(|&y| (area.left()..area.right()).all(|x| buffer[(x, y)].bg == bg))
        .collect()
}

/// A screen [`full_screen_lays_the_bars_and_the_player_on_their_own_backgrounds`] draws.
struct Backgrounds {
    layout: PlayerLayout,
    size: (u16, u16),
    playing: bool,
    toast: bool,
    /// The rows on `bar`'s background.
    bars: Vec<u16>,
    /// The rows on `player.panel`'s.
    player: std::ops::Range<u16>,
}

#[test]
fn full_screen_lays_the_bars_and_the_player_on_their_own_backgrounds() {
    let mut world = playing_every_field("catppuccin-mocha");
    let bg = |world: &World, key| world.theme.style(key).bg.unwrap();
    let (bar, panel) = (bg(&world, StyleKey::Bar), bg(&world, StyleKey::PlayerPanel));
    let case = |layout, size, playing, toast, bars: &[u16], player| Backgrounds {
        layout,
        size,
        playing,
        toast,
        bars: bars.to_vec(),
        player,
    };
    let cases = [
        case(
            PlayerLayout::Expanded,
            (100, 30),
            true,
            false,
            &[0, 29],
            21..29,
        ),
        case(
            PlayerLayout::Expanded,
            (100, 30),
            true,
            true,
            &[0, 29],
            21..29,
        ),
        case(
            PlayerLayout::Compact,
            (100, 30),
            false,
            false,
            &[0, 29],
            25..29,
        ),
        // Too short for the manager: the player over the help bar, a toast in its row.
        case(PlayerLayout::Compact, (100, 8), true, true, &[7], 3..7),
        // Too narrow for the help bar too: a toast on the player's details line.
        case(PlayerLayout::Compact, (25, 5), true, true, &[], 1..5),
    ];
    for expected in cases {
        let Backgrounds {
            layout,
            size: (width, height),
            playing,
            toast,
            ..
        } = expected;
        let case = format!("{layout:?} {width}x{height}, playing {playing}, toast {toast}");
        world.ui.layout = layout;
        world.status.state = if playing {
            sap_core::status::PlayState::Playing
        } else {
            sap_core::status::PlayState::Stopped
        };
        world.status.entry = playing.then(|| world.queue.entries()[0].id);
        world.toasts = crate::toast::Toasts::default();
        if toast {
            world
                .toasts
                .error("Couldn't play Black Dog — skipped (unsupported codec)");
        }
        let terminal = draw(&mut Screen::new(), &world, width, height);
        let buffer = terminal.backend().buffer();
        if toast {
            let shown: String = buffer
                .content()
                .iter()
                .map(ratatui::buffer::Cell::symbol)
                .collect();
            assert!(shown.contains("Couldn't"), "{case}: the toast shows");
        }
        assert_eq!(rows_on(buffer, bar), expected.bars, "{case}: the bars");
        assert_eq!(
            rows_on(buffer, panel),
            expected.player.collect::<Vec<_>>(),
            "{case}: the player"
        );
    }
}

#[test]
fn inline_keeps_the_player_and_help_bar_on_the_text_background() {
    let mut world = playing_every_field("catppuccin-latte");
    world.ui.inline = true;
    world.ui.layout = PlayerLayout::Expanded;
    world.toasts.info("Volume 85%");
    let text = world.theme.style(StyleKey::Text).bg.unwrap();
    let terminal = draw(&mut Screen::new(), &world, 100, 9);
    assert_eq!(
        rows_on(terminal.backend().buffer(), text),
        (0..9).collect::<Vec<_>>()
    );
}
