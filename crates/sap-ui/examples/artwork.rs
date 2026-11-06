// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Artwork in a real terminal, for the manual test matrix (DESIGN.md §7.8).
//!
//! A scrolling list of albums with 3-line art, and the selected album at the expanded (8-line)
//! and compact (4-line) player sizes. Covers come from `testdata/covers` (`cargo xtask
//! sample-library`), or the committed fixture images without it.
//!
//! ```sh
//! cargo run --release -p sap-ui --example artwork
//! ```
//!
//! Keys: `↑` `↓` `PgUp` `PgDn` move, `0`–`6` artwork auto/kitty/sixel/iTerm2/blocks/ascii/off,
//! `r` probe the terminal again (after changing the font size), `q` quit.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, Paragraph};
use ratatui::{DefaultTerminal, Frame};
use sap_core::model::{AlbumId, ArtKey, GenericArt};
use sap_core::ports::{ArtError, ArtProvider};
use sap_ui::graphics::{ArtPainter, ArtworkCache, ArtworkSetting, GraphicsCaps, probe};

const ENTRY_ROWS: u16 = 3;

struct Album {
    name: String,
    cover: PathBuf,
}

/// Album `n` is the `n`th cover file.
struct Covers(Vec<PathBuf>);

impl ArtProvider for Covers {
    fn load(&self, key: &ArtKey) -> Result<Option<Vec<u8>>, ArtError> {
        let ArtKey::Album(AlbumId(id)) = key else {
            return Ok(None);
        };
        let Some(path) = usize::try_from(*id)
            .ok()
            .and_then(|index| self.0.get(index))
        else {
            return Ok(None);
        };
        Ok(Some(fs::read(path)?))
    }
}

fn albums() -> Vec<Album> {
    let covers = sap_fixtures::testdata_dir().join("covers");
    let mut albums: Vec<Album> = sorted_dirs(&covers)
        .iter()
        .flat_map(|artist| sorted_dirs(artist))
        .map(|dir| Album {
            name: format!("{} — {}", name(dir.parent().unwrap_or(&dir)), name(&dir)),
            cover: dir.join("cover.jpg"),
        })
        .filter(|album| album.cover.is_file())
        .collect();
    if albums.is_empty() {
        let images = sap_fixtures::fixtures_dir().join("images");
        albums = fs::read_dir(images)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| Album {
                name: format!("Fixture — {}", entry.file_name().to_string_lossy()),
                cover: entry.path(),
            })
            .collect();
        albums.sort_by(|a, b| a.name.cmp(&b.name));
    }
    albums
}

fn sorted_dirs(dir: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    dirs.sort();
    dirs
}

fn name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

struct State {
    albums: Vec<Album>,
    caps: GraphicsCaps,
    setting: ArtworkSetting,
    selected: usize,
    offset: usize,
}

const SETTINGS: [ArtworkSetting; 7] = [
    ArtworkSetting::Auto,
    ArtworkSetting::Kitty,
    ArtworkSetting::Sixel,
    ArtworkSetting::Iterm2,
    ArtworkSetting::Blocks,
    ArtworkSetting::Ascii,
    ArtworkSetting::Off,
];

fn main() -> io::Result<()> {
    // The probe must run before anything else reads stdin.
    let caps = probe();
    let albums = albums();
    let provider = Covers(albums.iter().map(|album| album.cover.clone()).collect());
    let mut cache = ArtworkCache::threaded(Arc::new(provider), || {});
    let mut state = State {
        albums,
        caps,
        setting: ArtworkSetting::Auto,
        selected: 0,
        offset: 0,
    };
    cache.configure(state.setting.resolve(&state.caps), &state.caps);
    let mut terminal = ratatui::init();
    // Entering the alternate screen is a screen switch.
    cache.screen_changed();
    let result = run(&mut terminal, &mut state, &mut cache);
    cache.delete_kitty_images(&mut io::stdout())?;
    ratatui::restore();
    println!("probe: {}", state.caps.summary());
    result
}

fn run(
    terminal: &mut DefaultTerminal,
    state: &mut State,
    cache: &mut ArtworkCache,
) -> io::Result<()> {
    let mut dirty = true;
    loop {
        dirty |= cache.poll();
        if dirty {
            let mut used = Vec::new();
            terminal.draw(|frame| used = draw(frame, state, cache))?;
            cache.update(used);
            dirty = false;
        }
        if !event::poll(Duration::from_millis(20))? {
            continue;
        }
        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                let count = state.albums.len();
                match key.code {
                    KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                    KeyCode::Down => {
                        state.selected = (state.selected + 1).min(count.saturating_sub(1));
                    }
                    KeyCode::Up => state.selected = state.selected.saturating_sub(1),
                    KeyCode::PageDown => {
                        state.selected = (state.selected + 10).min(count.saturating_sub(1));
                    }
                    KeyCode::PageUp => state.selected = state.selected.saturating_sub(10),
                    KeyCode::Char(digit @ '0'..='6') => {
                        state.setting = SETTINGS[usize::from(digit as u8 - b'0')];
                        cache.delete_kitty_images(&mut io::stdout())?;
                        cache.configure(state.setting.resolve(&state.caps), &state.caps);
                        redraw_all(terminal)?;
                    }
                    KeyCode::Char('r') => {
                        state.caps = probe();
                        cache.delete_kitty_images(&mut io::stdout())?;
                        cache.configure(state.setting.resolve(&state.caps), &state.caps);
                        redraw_all(terminal)?;
                    }
                    _ => continue,
                }
                dirty = true;
            }
            Event::Resize(..) => dirty = true,
            _ => {}
        }
    }
}

fn draw(
    frame: &mut Frame<'_>,
    state: &mut State,
    cache: &ArtworkCache,
) -> Vec<sap_ui::graphics::ArtRequest> {
    let area = frame.area();
    let painter = ArtPainter::new(cache);
    let dim = Style::new().add_modifier(Modifier::DIM);
    let status = format!(
        " {:?} → {:?} · {} · cached {} · pending {}",
        state.setting,
        state.setting.resolve(&state.caps),
        state.caps.summary(),
        cache.len(),
        cache.pending()
    );
    frame.render_widget(
        Paragraph::new(status).style(dim),
        Rect::new(0, 0, area.width, 1),
    );
    let help =
        " ↑↓ PgUp PgDn move · 0-6 auto/kitty/sixel/iterm2/blocks/ascii/off · r re-probe · q quit";
    frame.render_widget(
        Paragraph::new(help).style(dim),
        Rect::new(0, area.height.saturating_sub(1), area.width, 1),
    );

    // The list, on the left half.
    let list = Rect::new(0, 1, area.width / 2, area.height.saturating_sub(2));
    let block = Block::bordered().title(format!(" Albums ({}) ", state.albums.len()));
    let inner = block.inner(list);
    frame.render_widget(block, list);
    let visible = usize::from(inner.height / ENTRY_ROWS).max(1);
    if state.selected < state.offset {
        state.offset = state.selected;
    } else if state.selected >= state.offset + visible {
        state.offset = state.selected + 1 - visible;
    }
    let cols = painter.cols(ENTRY_ROWS);
    for (row, (index, album)) in state
        .albums
        .iter()
        .enumerate()
        .skip(state.offset)
        .take(visible)
        .enumerate()
    {
        let y = inner.y + u16::try_from(row).unwrap_or(0) * ENTRY_ROWS;
        let marker = if index == state.selected { "▸" } else { " " };
        frame.render_widget(Paragraph::new(marker), Rect::new(inner.x, y, 1, 1));
        let art = Rect::new(inner.x + 1, y, cols, ENTRY_ROWS);
        painter.draw(art, frame.buffer_mut(), &album_key(index));
        let text = Rect::new(
            art.right() + 1,
            y,
            inner.right().saturating_sub(art.right() + 1),
            ENTRY_ROWS,
        );
        let style = if index == state.selected {
            Style::new().add_modifier(Modifier::BOLD)
        } else {
            Style::new()
        };
        frame.render_widget(
            Paragraph::new(vec![
                Line::styled(album.name.clone(), style),
                Line::styled(album.cover.display().to_string(), dim),
            ]),
            text,
        );
    }

    // The selected album at the player sizes, and the built-in images, on the right half.
    let right = Rect::new(
        area.width / 2 + 1,
        2,
        area.width - area.width / 2 - 1,
        area.height.saturating_sub(3),
    );
    let key = album_key(state.selected);
    let mut x = right.x;
    for (rows, art) in [
        (8, key.clone()),
        (4, key),
        (4, ArtKey::Generic(GenericArt::Album)),
        (4, ArtKey::Generic(GenericArt::Artist)),
        (4, ArtKey::Generic(GenericArt::Stack)),
    ] {
        let cols = painter.cols(rows);
        if x + cols > right.right() {
            break;
        }
        painter.draw(
            Rect::new(x, right.y, cols, rows.min(right.height)),
            frame.buffer_mut(),
            &art,
        );
        x += cols + 2;
    }
    painter.into_used()
}

/// Clears the screen and redraws everything on the next frame. `Terminal::clear` would do it, but
/// it asks the terminal for the cursor position first, which fails on terminals that don't answer.
fn redraw_all(terminal: &mut DefaultTerminal) -> io::Result<()> {
    let size = terminal.size()?;
    terminal.resize(Rect::new(0, 0, size.width, size.height))
}

fn album_key(index: usize) -> ArtKey {
    ArtKey::Album(AlbumId(i64::try_from(index).unwrap_or(i64::MAX)))
}
