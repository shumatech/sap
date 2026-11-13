// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::fmt::Write as _;
use std::fs;

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::Position;
use tempfile::TempDir;

use super::*;
use crate::keymap::{Key, KeyChord};
use crate::mouse::{Mouse, MouseKind};
use crate::snapshot;
use crate::testing::{World, row_cell};
use crate::widgets::Borders;

/// A home directory with `~/Music` (six albums' folders, a hidden one and stray files) and
/// `~/Downloads` (a folder, playlists and other files).
struct Home {
    dir: TempDir,
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let home = Self { dir };
        for folder in [
            "Music/Ambient",
            "Music/Classical",
            "Music/Jazz",
            "Music/Pink Floyd/Animals",
            "Music/Rock",
            "Music/Soundtracks",
            "Music/.stversions",
            "Downloads/Archive",
            ".config",
        ] {
            fs::create_dir_all(home.path(folder)).unwrap();
        }
        for file in [
            "Music/notes.txt",
            "Music/folder.jpg",
            "Downloads/Road Trip Classics.m3u8",
            "Downloads/party-mix.m3u",
            "Downloads/workout.m3u",
            "Downloads/Seventies Rock.flt",
            "Downloads/LOUD.M3U",
            "Downloads/song.flac",
            "Downloads/.hidden.m3u",
        ] {
            fs::write(home.path(file), "").unwrap();
        }
        home
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.dir.path().join(relative)
    }

    fn places(&self) -> Places {
        Places {
            home: self.dir.path().to_owned(),
            music: Some(self.path("Music")),
        }
    }

    fn picker(&self, purpose: PickerPurpose, start: Option<&str>) -> FilePickerView {
        let request = PickerRequest {
            purpose,
            start: start.map(|start| self.path(start)),
        };
        FilePickerView::new(request, &self.places())
    }
}

/// The entries as the list shows them.
fn names(picker: &FilePickerView) -> Vec<String> {
    picker
        .entries
        .iter()
        .map(|entry| match entry {
            Entry::Here { .. } => "./".to_owned(),
            Entry::Parent => "../".to_owned(),
            Entry::Dir { name, .. } => format!("{name}/"),
            Entry::File { name, .. } => name.clone(),
        })
        .collect()
}

/// The entry under the cursor, narrowed or not.
fn highlighted(picker: &FilePickerView) -> String {
    let row = picker.find.row_at(&picker.list).unwrap();
    names(picker)[row].clone()
}

fn act(picker: &mut FilePickerView, actions: &[Action]) {
    let world = World::new();
    for &action in actions {
        picker.handle(action, &world.ctx());
    }
}

/// Moves the cursor to the entry called `name`.
fn point_at(picker: &mut FilePickerView, name: &str) {
    let at = names(picker)
        .iter()
        .position(|shown| shown == name)
        .unwrap();
    let len = picker.entries.len();
    picker.list.select(at, len);
}

#[test]
fn adding_a_source_lists_directories_from_the_music_folder() {
    let home = Home::new();
    let picker = home.picker(PickerPurpose::AddSource, None);
    assert_eq!(picker.dir(), home.path("Music"));
    assert_eq!(
        names(&picker),
        [
            "./",
            "../",
            "Ambient/",
            "Classical/",
            "Jazz/",
            "Pink Floyd/",
            "Rock/",
            "Soundtracks/"
        ]
    );
    assert_eq!(highlighted(&picker), "./");
    assert_eq!(picker.title(), "~/Music");

    let no_music = FilePickerView::new(
        PickerRequest {
            purpose: PickerPurpose::AddSource,
            start: None,
        },
        &Places {
            music: None,
            ..home.places()
        },
    );
    assert_eq!(no_music.dir(), home.dir.path(), "no music folder: home");
    assert_eq!(no_music.title(), "~");
}

#[test]
fn opening_a_playlist_lists_directories_then_playlists() {
    let home = Home::new();
    let picker = home.picker(PickerPurpose::OpenPlaylist, Some("Downloads"));
    assert_eq!(
        names(&picker),
        [
            "./",
            "../",
            "Archive/",
            "LOUD.M3U",
            "party-mix.m3u",
            "Road Trip Classics.m3u8",
            "Seventies Rock.flt",
            "workout.m3u"
        ]
    );
    assert_eq!(highlighted(&picker), "Archive/", "not ../");
}

#[test]
fn h_shows_hidden_entries_keeping_the_cursor() {
    let home = Home::new();
    let mut picker = home.picker(PickerPurpose::AddSource, None);
    point_at(&mut picker, "Jazz/");
    act(&mut picker, &[Action::ToggleHidden]);
    assert!(names(&picker).contains(&".stversions/".to_owned()));
    assert_eq!(highlighted(&picker), "Jazz/");
    act(&mut picker, &[Action::ToggleHidden]);
    assert!(!names(&picker).contains(&".stversions/".to_owned()));
}

#[test]
fn right_goes_in_and_left_comes_back_to_the_directory_left() {
    let home = Home::new();
    let mut picker = home.picker(PickerPurpose::AddSource, None);
    point_at(&mut picker, "Pink Floyd/");
    act(&mut picker, &[Action::EnterDir]);
    assert_eq!(picker.dir(), home.path("Music/Pink Floyd"));
    assert_eq!(names(&picker), ["./", "../", "Animals/"]);
    act(&mut picker, &[Action::ParentDir]);
    assert_eq!(picker.dir(), home.path("Music"));
    assert_eq!(highlighted(&picker), "Pink Floyd/");

    // `→` on `../` goes up too; `~` goes home.
    point_at(&mut picker, "../");
    act(&mut picker, &[Action::EnterDir]);
    assert_eq!(picker.dir(), home.dir.path());
    assert_eq!(highlighted(&picker), "Music/");
    act(
        &mut picker,
        &[Action::EnterDir, Action::EnterDir, Action::HomeDir],
    );
    assert_eq!(picker.dir(), home.dir.path());
}

#[test]
fn the_root_has_no_parent() {
    let mut picker = FilePickerView::new(
        PickerRequest {
            purpose: PickerPurpose::AddSource,
            start: Some(PathBuf::from("/")),
        },
        &Places::default(),
    );
    assert!(!names(&picker).contains(&"../".to_owned()));
    act(&mut picker, &[Action::ParentDir]);
    assert_eq!(picker.dir(), Path::new("/"));
}

#[test]
fn enter_picks_a_directory_to_add() {
    let home = Home::new();
    let mut picker = home.picker(PickerPurpose::AddSource, None);
    act(&mut picker, &[Action::Activate]);
    assert_eq!(
        picker.take_outcome(),
        Some(PickerOutcome::Picked(home.path("Music"))),
        "./ is this directory"
    );
    point_at(&mut picker, "Jazz/");
    act(&mut picker, &[Action::Activate]);
    assert_eq!(
        picker.take_outcome(),
        Some(PickerOutcome::Picked(home.path("Music/Jazz")))
    );
    point_at(&mut picker, "../");
    act(&mut picker, &[Action::Activate]);
    assert_eq!(picker.take_outcome(), None, "../ goes up");
    assert_eq!(picker.dir(), home.dir.path());
}

#[test]
fn enter_picks_a_playlist_and_goes_into_directories() {
    let home = Home::new();
    let mut picker = home.picker(PickerPurpose::OpenPlaylist, Some("Downloads"));
    act(&mut picker, &[Action::Activate]);
    assert_eq!(picker.take_outcome(), None);
    assert_eq!(picker.dir(), home.path("Downloads/Archive"));
    act(&mut picker, &[Action::ParentDir]);
    point_at(&mut picker, "workout.m3u");
    act(&mut picker, &[Action::Activate]);
    assert_eq!(
        picker.take_outcome(),
        Some(PickerOutcome::Picked(home.path("Downloads/workout.m3u")))
    );
}

#[test]
fn opening_playlists_can_pick_a_whole_folder() {
    let home = Home::new();
    let mut picker = home.picker(PickerPurpose::OpenPlaylist, Some("Downloads"));
    assert_eq!(
        picker.selected(),
        Some(&Entry::Dir {
            name: "Archive".to_owned(),
            path: home.path("Downloads/Archive"),
        }),
        "the cursor starts past ./"
    );
    act(&mut picker, &[Action::Top]);
    act(&mut picker, &[Action::Activate]);
    assert_eq!(
        picker.take_outcome(),
        Some(PickerOutcome::Picked(home.path("Downloads")))
    );
}

#[test]
fn esc_cancels() {
    let home = Home::new();
    let mut picker = home.picker(PickerPurpose::AddSource, None);
    act(&mut picker, &[Action::Back]);
    assert_eq!(picker.take_outcome(), Some(PickerOutcome::Cancelled));
    assert_eq!(picker.take_outcome(), None, "taken");
}

#[cfg(unix)]
#[test]
fn an_unreadable_directory_says_so_and_keeps_the_way_out() {
    use std::os::unix::fs::PermissionsExt as _;

    let home = Home::new();
    let locked = home.path("Music/Rock");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&locked).is_ok() {
        // Running as root: nothing is unreadable.
        return;
    }
    let mut picker = home.picker(PickerPurpose::AddSource, Some("Music/Rock"));
    assert_eq!(names(&picker), ["./", "../"]);
    assert!(picker.error.is_some());
    let world = World::new();
    let mut terminal = Terminal::new(TestBackend::new(60, 6)).unwrap();
    terminal
        .draw(|frame| picker.render(frame, frame.area(), &world.ctx()))
        .unwrap();
    let screen = snapshot::describe(terminal.backend().buffer());
    assert!(screen.contains("Can't read this directory"), "{screen}");
    act(&mut picker, &[Action::ParentDir]);
    assert_eq!(highlighted(&picker), "Rock/");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn snapshot_the_pickers() {
    let home = Home::new();
    let mut out = String::new();
    let world = World::new();
    let mut draw = |picker: &mut FilePickerView, world: &World, label: &str| {
        let mut terminal = Terminal::new(TestBackend::new(80, 12)).unwrap();
        terminal
            .draw(|frame| picker.render(frame, frame.area(), &world.ctx()))
            .unwrap();
        let _ = writeln!(
            out,
            "{label}\n{}",
            snapshot::describe(terminal.backend().buffer())
        );
    };
    draw(
        &mut home.picker(PickerPurpose::AddSource, None),
        &world,
        "add source",
    );
    let mut playlists = home.picker(PickerPurpose::OpenPlaylist, Some("Downloads"));
    point_at(&mut playlists, "Road Trip Classics.m3u8");
    draw(&mut playlists, &world, "open playlist");
    let mut minimal = World::new();
    minimal.ui.borders = Borders::Minimal;
    draw(&mut playlists, &minimal, "open playlist, minimal borders");
    insta::assert_snapshot!(out);
}

/// Types `text` into whatever has the keys.
fn typing(picker: &mut FilePickerView, text: &str) {
    let world = World::new();
    for c in text.chars() {
        assert_eq!(
            picker.key(KeyChord::char(c), &world.ctx()),
            Handled::Consumed
        );
    }
}

/// `g`, then `text` in place of what the prompt starts with.
fn go_to(picker: &mut FilePickerView, text: &str) {
    act(picker, &[Action::GoToPath, Action::ClearLine]);
    typing(picker, text);
}

fn prompt_text(picker: &FilePickerView) -> (&str, Option<&str>) {
    let prompt = picker.prompt.as_ref().expect("the prompt is open");
    (prompt.field.value(), prompt.note.as_deref())
}

#[test]
fn g_types_a_path_to_go_to() {
    let home = Home::new();
    let mut picker = home.picker(PickerPurpose::AddSource, None);
    act(&mut picker, &[Action::GoToPath]);
    assert_eq!(picker.context(), KeyContext::PathPrompt);
    assert_eq!(
        prompt_text(&picker),
        ("~/Music/", None),
        "starts where it is"
    );
    typing(&mut picker, "Jazz");
    act(&mut picker, &[Action::Submit]);
    assert_eq!(picker.dir(), home.path("Music/Jazz"));
    assert!(picker.prompt.is_none());
    assert_eq!(picker.context(), KeyContext::Picker);

    go_to(&mut picker, "~");
    act(&mut picker, &[Action::Submit]);
    assert_eq!(picker.dir(), home.dir.path(), "~ is home");
    go_to(&mut picker, "Downloads");
    act(&mut picker, &[Action::Submit]);
    assert_eq!(
        picker.dir(),
        home.path("Downloads"),
        "relative to where it is"
    );
    go_to(&mut picker, &home.path("Music/Rock").display().to_string());
    act(&mut picker, &[Action::Submit]);
    assert_eq!(picker.dir(), home.path("Music/Rock"), "absolute");

    // `Esc` closes the prompt only.
    act(&mut picker, &[Action::GoToPath, Action::Back]);
    assert!(picker.prompt.is_none());
    assert_eq!(picker.take_outcome(), None);
}

#[test]
fn a_typed_file_shows_its_directory_with_the_cursor_on_it() {
    let home = Home::new();
    let mut picker = home.picker(PickerPurpose::OpenPlaylist, None);
    go_to(&mut picker, "~/Downloads/workout.m3u");
    act(&mut picker, &[Action::Submit]);
    assert_eq!(picker.dir(), home.path("Downloads"));
    assert_eq!(highlighted(&picker), "workout.m3u");
}

#[test]
fn a_path_that_isnt_there_stays_in_the_prompt() {
    let home = Home::new();
    let mut picker = home.picker(PickerPurpose::AddSource, None);
    go_to(&mut picker, "~/Nowhere");
    act(&mut picker, &[Action::Submit]);
    assert_eq!(
        prompt_text(&picker),
        ("~/Nowhere", Some("no such file or directory"))
    );
    assert_eq!(picker.dir(), home.path("Music"));
    typing(&mut picker, "x");
    assert_eq!(prompt_text(&picker).1, None, "typing clears the note");
}

#[test]
fn tab_completes_the_path() {
    let home = Home::new();
    fs::create_dir(home.path("Music/Rockabilly")).unwrap();
    let mut picker = home.picker(PickerPurpose::AddSource, None);
    act(&mut picker, &[Action::GoToPath]);
    typing(&mut picker, "J");
    act(&mut picker, &[Action::Complete]);
    assert_eq!(
        prompt_text(&picker),
        ("~/Music/Jazz/", None),
        "one match, whole"
    );
    typing(&mut picker, "x");
    act(&mut picker, &[Action::Complete]);
    assert_eq!(prompt_text(&picker), ("~/Music/Jazz/x", Some("no match")));

    go_to(&mut picker, "~/Music/Ro");
    act(&mut picker, &[Action::Complete]);
    assert_eq!(
        prompt_text(&picker),
        ("~/Music/Rock", Some("2 matches")),
        "several: as far as they agree"
    );
    go_to(&mut picker, "~/Music/Pink");
    act(&mut picker, &[Action::Complete]);
    assert_eq!(prompt_text(&picker).0, "~/Music/Pink Floyd/");

    go_to(&mut picker, "~");
    act(&mut picker, &[Action::Complete]);
    assert_eq!(prompt_text(&picker).0, "~/");
    act(&mut picker, &[Action::Complete]);
    assert_eq!(
        prompt_text(&picker),
        ("~/", Some("2 matches")),
        "Downloads, Music"
    );
    typing(&mut picker, ".");
    act(&mut picker, &[Action::Complete]);
    assert_eq!(
        prompt_text(&picker).0,
        "~/.config/",
        "a hidden one, asked for"
    );
}

#[test]
fn tab_completes_playlists_when_opening_one() {
    let home = Home::new();
    let mut picker = home.picker(PickerPurpose::OpenPlaylist, Some("Downloads"));
    go_to(&mut picker, "~/Downloads/wor");
    act(&mut picker, &[Action::Complete]);
    assert_eq!(prompt_text(&picker).0, "~/Downloads/workout.m3u");
}

#[test]
fn quick_find_narrows_the_entries() {
    let home = Home::new();
    let mut picker = home.picker(PickerPurpose::AddSource, None);
    act(&mut picker, &[Action::QuickFind]);
    assert_eq!(picker.context(), KeyContext::QuickFindInput);
    typing(&mut picker, "ja");
    assert_eq!(picker.find.matches().map(<[usize]>::len), Some(1));
    assert_eq!(highlighted(&picker), "Jazz/", "./ and ../ never match");
    act(&mut picker, &[Action::Submit]);
    assert_eq!(picker.context(), KeyContext::Picker);
    // `Esc` clears quick-find first, then cancels.
    act(&mut picker, &[Action::Back]);
    assert!(!picker.find.is_open());
    assert_eq!(highlighted(&picker), "Jazz/");
    assert_eq!(picker.take_outcome(), None);

    act(&mut picker, &[Action::QuickFind]);
    typing(&mut picker, "pink");
    act(&mut picker, &[Action::Submit, Action::EnterDir]);
    assert_eq!(picker.dir(), home.path("Music/Pink Floyd"));
    assert!(!picker.find.is_open(), "a new directory, a new list");
}

#[test]
fn snapshot_the_path_prompt() {
    let home = Home::new();
    let mut picker = home.picker(PickerPurpose::AddSource, None);
    go_to(&mut picker, "~/Music/Nowhere");
    act(&mut picker, &[Action::Submit]);
    let world = World::new();
    let mut terminal = Terminal::new(TestBackend::new(70, 6)).unwrap();
    terminal
        .draw(|frame| picker.render(frame, frame.area(), &world.ctx()))
        .unwrap();
    let cursor = terminal.get_cursor_position().unwrap();
    insta::assert_snapshot!(format!(
        "cursor at {}, {}\n{}",
        cursor.x,
        cursor.y,
        snapshot::describe(terminal.backend().buffer())
    ));
}

#[test]
fn a_folder_key_while_typing_keeps_the_narrowing_and_moves() {
    let home = Home::new();
    let world = World::new();
    let mut picker = home.picker(PickerPurpose::AddSource, None);
    act(&mut picker, &[Action::QuickFind]);
    typing(&mut picker, "pin");
    picker.key(KeyChord::new(Key::Right), &world.ctx());
    assert_eq!(picker.dir(), home.path("Music/Pink Floyd"), "→ goes in");

    act(&mut picker, &[Action::QuickFind]);
    typing(&mut picker, "an");
    picker.key(KeyChord::new(Key::Backspace), &world.ctx());
    assert_eq!(picker.find.query().value(), "a", "Backspace still deletes");
    picker.key(KeyChord::new(Key::Left), &world.ctx());
    assert_eq!(picker.dir(), home.path("Music"), "← goes up");
    assert_eq!(highlighted(&picker), "Pink Floyd/");
}

#[test]
fn a_double_click_picks_or_goes_in() {
    let home = Home::new();
    let world = World::new();
    let mut picker = home.picker(PickerPurpose::OpenPlaylist, Some("Downloads"));
    let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
    let mut draw = |picker: &mut FilePickerView| {
        terminal
            .draw(|frame| picker.render(frame, frame.area(), &world.ctx()))
            .unwrap();
    };
    draw(&mut picker);
    let at = |picker: &FilePickerView, name: &str| {
        let row = names(picker)
            .iter()
            .position(|shown| shown == name)
            .unwrap();
        row_cell(&picker.list, row)
    };
    let mouse = |kind, at: Position| Mouse::new(kind, at.x, at.y);
    let party = at(&picker, "party-mix.m3u");
    assert_eq!(
        picker.mouse(mouse(MouseKind::Press, party), &world.ctx()),
        Handled::Consumed
    );
    assert_eq!(highlighted(&picker), "party-mix.m3u");
    picker.mouse(mouse(MouseKind::DoubleClick, party), &world.ctx());
    assert_eq!(
        picker.take_outcome(),
        Some(PickerOutcome::Picked(home.path("Downloads/party-mix.m3u")))
    );
    // A directory is gone into.
    let archive = at(&picker, "Archive/");
    picker.mouse(mouse(MouseKind::DoubleClick, archive), &world.ctx());
    assert_eq!(picker.take_outcome(), None);
    assert_eq!(picker.dir(), home.path("Downloads/Archive"));
    draw(&mut picker);
    let top = row_cell(&picker.list, 0);
    picker.mouse(mouse(MouseKind::ScrollUp, top), &world.ctx());
    assert_eq!(picker.list.cursor(), 0, "no wrapping");
    // The path prompt takes no clicks.
    act(&mut picker, &[Action::GoToPath]);
    assert_eq!(
        picker.mouse(mouse(MouseKind::Press, top), &world.ctx()),
        Handled::Consumed
    );
}
