// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Library mode (DESIGN.md §3.6): Artists → Albums → Tracks, under the filter bar's row.
//!
//! ```text
//!  Filter ▏                                                             all 4,102 tracks
//! ┏ Artists ━━━━━━━━━━━┓┌ Albums ───────────────┐┌ Tracks ──────────────────────────┐
//! ┃ All artists        ┃│ All albums            ││  1  Shine On You Crazy Diamond … │
//! ┃▌Pink Floyd         ┃│▸Wish You Were Here (… ││  2  Welcome to the Machine       │
//! ┗━━━━━━━━━━━━ 2/5 ━━━┛└───────────── 1/4 ─────┘└──────────────────── 5 tracks ───┘
//! ```
//!
//! The view keeps each pane's rows as it last read them through
//! [`LibraryRead`](sap_core::ports::LibraryRead). Moving the highlight in a pane marks the panes
//! to its right to be read again, which happens when they're next needed (drawn, or given a key),
//! so holding `↓` doesn't read every artist's albums on the way. A new artist puts the Albums
//! cursor on its first album, a new album the Tracks cursor on its first track. When
//! [`ViewCtx::library_version`] changes, everything is read again, each cursor staying on its
//! entry if it's still there.
//!
//! The filter bar (`Tab`) narrows every pane. Its text is parsed [`FILTER_PAUSE`] after the
//! last edit; a filter that doesn't parse keeps the last valid results and shows why on the right
//! of the bar, the part at fault underlined.
//!
//! Below [`PANES_MIN_WIDTH`] only the focused pane shows, at full width, with a breadcrumb for
//! its title (`Pink Floyd › Wish You Were Here`), so `→` drills in and `←` goes back up.
//!
//! `⏎` plays the focused pane's entry, and `a` `A` `i` add it to the queue: an artist (or *All
//! artists*) brings all its tracks, an album (or *All albums*) its tracks, a track itself. `c`
//! reveals the playing track.

mod rename;
mod rows;
mod tags;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Position, Rect};
use ratatui::style::Modifier;
use ratatui::text::Line;
use sap_core::filter::{self, ParseError};
use sap_core::model::{AlbumId, AlbumRow, ArtistId, ArtistRow, PlaylistId, TrackId, TrackRow};
use sap_core::ports::{ArtistScope, ArtistView, Browse, LibraryError, Totals, TrackSet};
use sap_core::status::PlayState;
use sap_core::text::{count_noun, fmt_count, width};

pub use self::rows::EntryStyle;
use self::rows::{Entry, EntryRow, Look, TALL_LINES, TrackEntry, TrackLook};
use self::tags::{Follow, TagDialog};
use super::FileInfoDialog;
use super::save_dialog::{SaveAnswer, SaveDialog, Saving};
use crate::component::{Component, Handled, ViewCommand, ViewCtx};
use crate::graphics::ArtPainter;
use crate::intent::{Intent, LibraryTracks, LineEdit, ManagerMode, Where};
use crate::keymap::{Action, HelpItem, KeyChord, KeyContext};
use crate::memory::{Pick, ViewMemory};
use crate::mouse::{Mouse, MouseKind};
use crate::screen::{key_label, key_label_in};
use crate::theme::StyleKey;
use crate::widgets::{
    Borders, Edit, ListRow, ListState, OverlayFrame, Pane, PaneFrame, QuickFind, RichList,
    RowContext, TextField, centered,
};

/// Tall entries need a pane at least this wide (frame included); narrower, they take one line
/// (DESIGN.md §3.13). The saved style doesn't change.
pub(crate) const TALL_MIN_WIDTH: u16 = 20;

/// The filter bar's field keeps at least this many columns before the totals or error show.
const FIELD_MIN_WIDTH: u16 = 12;

/// *Stop editing?*, asked before the editing of a changed line stops.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stopping {
    /// The line to edit next, when that's why it stops.
    next: Option<LineEdit>,
}

/// The help bar's `w save line  Esc stop editing`, kept before everything but `? help`.
const EDITING_PRIORITY: u8 = u8::MAX - 1;

/// How many filters the history keeps, as the library does.
const FILTER_HISTORY_LIMIT: usize = 100;

/// How long the filter bar waits after an edit before applying it (DESIGN.md §3.6).
pub(crate) const FILTER_PAUSE: Duration = Duration::from_millis(150);

/// Narrower than this (DESIGN.md §3.13), the Library shows only the focused pane.
pub(crate) const PANES_MIN_WIDTH: u16 = 60;

/// The Library's panes, left to right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum LibraryPane {
    /// Artists.
    #[default]
    Artists,
    /// Albums.
    Albums,
    /// Tracks.
    Tracks,
}

impl LibraryPane {
    const fn left(self) -> Self {
        match self {
            Self::Artists | Self::Albums => Self::Artists,
            Self::Tracks => Self::Albums,
        }
    }

    const fn right(self) -> Self {
        match self {
            Self::Artists => Self::Albums,
            Self::Albums | Self::Tracks => Self::Tracks,
        }
    }
}

/// What `⏎` does in the Library (`library.enter`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Enter {
    /// Add to the end of the queue and play.
    Append,
    /// Replace the queue and play, as `⏎` on a playlist does. A track brings the rest of its
    /// pane, and plays from itself.
    #[default]
    Replace,
    /// Add after the current track and play.
    Next,
}

/// How the Library starts, from the config.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LibraryOptions {
    /// What the Artists pane lists (`library.artists`).
    pub artists: ArtistView,
    /// Every copy of a duplicate track (`library.duplicates = "all"`).
    pub all_copies: bool,
    /// What `⏎` does (`library.enter`).
    pub enter: Enter,
}

/// A row with an id, so a pane's cursor can stay on it when the rows are read again.
/// It's also what quick-find matches.
trait Keyed {
    type Id: Copy + PartialEq;
    fn key(&self) -> Self::Id;
    fn search_text(&self) -> &str;
}

impl Keyed for ArtistRow {
    type Id = ArtistId;
    fn key(&self) -> ArtistId {
        self.id
    }
    fn search_text(&self) -> &str {
        &self.name
    }
}

impl Keyed for AlbumRow {
    type Id = AlbumId;
    fn key(&self) -> AlbumId {
        self.id
    }
    fn search_text(&self) -> &str {
        &self.title
    }
}

impl Keyed for TrackRow {
    type Id = TrackId;
    fn key(&self) -> TrackId {
        self.id
    }
    fn search_text(&self) -> &str {
        &self.title
    }
}

/// A list entry as quick-find sees it: the *All* entry matches nothing.
struct Findable<'a>(&'a str);

impl ListRow for Findable<'_> {
    fn height(&self) -> u16 {
        1
    }

    fn render(&self, _: Rect, _: &mut Buffer, _: &RowContext<'_>) {}

    fn search_text(&self) -> &str {
        self.0
    }
}

/// The entries of a pane with `rows`, as quick-find sees them.
fn findable<T: Keyed>(rows: &Result<Vec<T>, String>, has_all: bool) -> Vec<Findable<'_>> {
    let all = has_all.then_some(Findable(""));
    all.into_iter()
        .chain(ok(rows).iter().map(|row| Findable(row.search_text())))
        .collect()
}

/// Where a pane's cursor goes when its rows are read again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reload<Id> {
    /// The first entry after the *All* one.
    First,
    /// The same entry if it's still there (`None`: the *All* one), else the first.
    Keep(Option<Id>),
    /// This entry if it's there, else the *All* one (or the first, with none).
    Reveal(Id),
}

/// Runs `$body` with `$pane` the view's focused [`PaneState`], whichever its rows are.
macro_rules! focused_pane {
    ($view:expr, $pane:ident => $body:expr) => {
        pane_of!($view, $view.focus, $pane => $body)
    };
}

/// Runs `$body` with `$pane` the view's [`PaneState`] for `$which`, whichever its rows are.
macro_rules! pane_of {
    ($view:expr, $which:expr, $pane:ident => $body:expr) => {
        match $which {
            LibraryPane::Artists => {
                let $pane = &mut $view.artists;
                $body
            }
            LibraryPane::Albums => {
                let $pane = &mut $view.albums;
                $body
            }
            LibraryPane::Tracks => {
                let $pane = &mut $view.tracks;
                $body
            }
        }
    };
}

/// One pane: its rows as last read, the cursor, its style and its quick-find. While quick-find
/// narrows the pane, the cursor counts the matches shown.
#[derive(Debug)]
struct PaneState<T: Keyed> {
    rows: Result<Vec<T>, String>,
    list: ListState,
    find: QuickFind,
    style: EntryStyle,
    /// Row 0 is the *All* entry.
    has_all: bool,
    /// To be read again before it's next used.
    reload: Option<Reload<T::Id>>,
}

impl<T: Keyed> PaneState<T> {
    fn new(has_all: bool) -> Self {
        Self {
            rows: Ok(Vec::new()),
            list: ListState::default(),
            find: QuickFind::new(),
            style: EntryStyle::Artwork,
            has_all,
            reload: Some(Reload::First),
        }
    }

    const fn offset(&self) -> usize {
        if self.has_all { 1 } else { 0 }
    }

    fn rows(&self) -> &[T] {
        ok(&self.rows)
    }

    /// Entries in the list, the *All* one included.
    fn len(&self) -> usize {
        match &self.rows {
            Ok(rows) => rows.len() + self.offset(),
            Err(_) => 0,
        }
    }

    /// Entries shown: the matches while narrowed.
    fn shown(&self) -> usize {
        self.find
            .matches()
            .map_or_else(|| self.len(), <[usize]>::len)
    }

    /// The row under the cursor, unless it's the *All* entry (or nothing matches).
    fn selected(&self) -> Option<&T> {
        self.find
            .row_at(&self.list)
            .and_then(|entry| entry.checked_sub(self.offset()))
            .and_then(|index| self.rows().get(index))
    }

    fn keep(&self) -> Reload<T::Id> {
        Reload::Keep(self.selected().map(Keyed::key))
    }

    /// The selection to remember: the row under the cursor (the *All* one is
    /// [`Pick::All`]), or the one it will be on once read. `None` when it will be on the first.
    fn remembered(&self) -> Option<Pick<T::Id>> {
        let pick = |id: Option<T::Id>| id.map_or(Pick::All, Pick::Row);
        match self.reload {
            Some(Reload::First) => None,
            Some(Reload::Keep(id)) => Some(pick(id)),
            Some(Reload::Reveal(id)) => Some(Pick::Row(id)),
            None => Some(pick(self.selected().map(Keyed::key))),
        }
    }

    /// Asks for the rows to be read again keeping the cursor, unless they already will be.
    fn stale(&mut self) {
        if self.reload.is_none() {
            self.reload = Some(self.keep());
        }
    }

    /// Takes newly read `rows`, placing the cursor as `reload` says.
    fn set(&mut self, rows: Result<Vec<T>, LibraryError>, reload: Reload<T::Id>) {
        self.rows = rows.map_err(|error| error.to_string());
        let offset = self.offset();
        let first = if self.rows().is_empty() { 0 } else { offset };
        let cursor = match reload {
            Reload::First => first,
            Reload::Keep(None) => 0,
            Reload::Keep(Some(id)) => self.position_of(id).map_or(first, |index| index + offset),
            Reload::Reveal(id) => self.position_of(id).map_or(0, |index| index + offset),
        };
        if self.find.is_open() {
            let entries = findable(&self.rows, self.has_all);
            self.find
                .rows_changed(&entries, &mut self.list, Some(cursor));
        } else {
            let len = self.len();
            self.list.select(cursor, len);
        }
    }

    /// `/`: starts (or goes back to) typing a quick-find query.
    fn open_find(&mut self) {
        let entries = findable(&self.rows, self.has_all);
        self.find.open(&entries, &mut self.list);
    }

    /// Shows every entry again, the cursor on the one it was on.
    fn close_find(&mut self) {
        self.find.close(&mut self.list);
    }

    /// A key typed into the quick-find query.
    fn find_key(&mut self, chord: KeyChord) {
        let entries = findable(&self.rows, self.has_all);
        self.find.handle(chord, &entries, &mut self.list);
    }

    /// A text-field action on the quick-find query.
    fn find_action(&mut self, action: Action) {
        let entries = findable(&self.rows, self.has_all);
        self.find.apply(action, &entries, &mut self.list);
    }

    /// Where the row `id` is among the rows, the *All* one not counted.
    fn position_of(&self, id: T::Id) -> Option<usize> {
        self.rows().iter().position(|row| row.key() == id)
    }

    /// A click at `at`: the cursor to the row there. Whether there was one, and whether the
    /// cursor moved.
    fn click(&mut self, at: Position) -> Option<bool> {
        let row = self.list.row_at(at)?;
        let before = self.list.cursor();
        self.list.select(row, self.shown());
        Some(self.list.cursor() != before)
    }

    /// Moves the cursor for `action`, if it's a move; whether it did is the answer.
    fn step(&mut self, action: Action) -> Option<bool> {
        let len = self.shown();
        let before = self.list.cursor();
        match action {
            Action::Up => self.list.up(len),
            Action::Down => self.list.down(len),
            Action::PageUp => self.list.page_up(),
            Action::PageDown => self.list.page_down(len),
            Action::Top => self.list.home(),
            Action::Bottom => self.list.end(len),
            _ => return None,
        }
        Some(self.list.cursor() != before)
    }

    /// While narrowed, `6 of 15`: the entries that match, of them all, the *All* one not
    /// counted.
    fn found(&self) -> Option<String> {
        let offset = self.offset();
        let matches = self.find.matches()?;
        let found = matches.iter().filter(|&&entry| entry >= offset).count();
        Some(format!(
            "{} of {}",
            fmt_count(found as u64),
            fmt_count(self.rows().len() as u64)
        ))
    }

    /// `All`, `8/15`, or nothing in an empty or unreadable pane; `6 of 15` while narrowed.
    fn position(&self) -> String {
        if let Some(found) = self.found() {
            return found;
        }
        if self.len() <= self.offset() {
            return String::new();
        }
        match self.list.cursor().checked_sub(self.offset()) {
            Some(index) => format!("{}/{}", index + 1, self.rows().len()),
            None => "All".to_owned(),
        }
    }
}

/// The Library view.
#[derive(Debug)]
pub struct LibraryView {
    artist_view: ArtistView,
    enter: Enter,
    browse: Browse,
    focus: LibraryPane,
    artists: PaneState<ArtistRow>,
    albums: PaneState<AlbumRow>,
    tracks: PaneState<TrackRow>,
    /// The whole view's totals: *All artists*, and the row above the panes.
    all: Totals,
    /// The Artists entry's totals, for *All albums*.
    scope: Totals,
    /// The library version the rows were read at.
    version: Option<u64>,
    /// Whether every album's edition was shown when the rows were read
    /// (`library.show_editions`).
    show_editions: bool,
    /// The filter bar's text.
    filter: TextField,
    /// Whether the filter bar has focus.
    filtering: bool,
    /// Where the last draw put the filter bar, for the mouse.
    filter_area: Rect,
    /// When the filter bar's last edit is due to apply.
    filter_due: Option<Instant>,
    /// Why the filter bar's text doesn't parse; the panes keep the last valid filter.
    filter_error: Option<ParseError>,
    /// The filters used before, newest first: read once, then kept up to date here.
    history: Option<Vec<String>>,
    /// What was being typed when `↑` went into the history, for `↓` from the newest to bring
    /// back. Dropped when the bar is left.
    draft: Option<String>,
    /// Whether the last draw could show artwork: keys come without the painter, so `v` asks
    /// this whether the artwork style is in the cycle.
    artwork: bool,
    /// The dialog saving the filter to a filter playlist (`w`), while it's open.
    save: Option<SaveDialog>,
    /// The filter playlist's line being edited (DESIGN.md §3.8 *Editing a line*).
    editing: Option<LineEdit>,
    /// The question before the editing stops with the line changed.
    stopping: Option<Stopping>,
    /// The tag dialog (`e`), while it's open.
    tag_dialog: Option<TagDialog>,
    /// File info (`I`), while it's open.
    file_info: Option<FileInfoDialog>,
    /// The track whose tag edits were saved, for the highlight to follow.
    follow: Option<Follow>,
    /// The home directory, shown as `~`.
    home: PathBuf,
}

impl LibraryView {
    /// The view, set up by `options`, every pane in the artwork style.
    #[must_use]
    pub fn new(options: LibraryOptions) -> Self {
        Self {
            artist_view: options.artists,
            enter: options.enter,
            browse: Browse {
                all_copies: options.all_copies,
                ..Browse::default()
            },
            focus: LibraryPane::Artists,
            artists: PaneState::new(true),
            albums: PaneState::new(true),
            // Two lines a track until `v` asks for three.
            tracks: PaneState {
                style: EntryStyle::Details,
                ..PaneState::new(false)
            },
            all: Totals::default(),
            scope: Totals::default(),
            version: None,
            show_editions: false,
            filter: TextField::new(),
            filtering: false,
            filter_area: Rect::default(),
            filter_due: None,
            filter_error: None,
            history: None,
            draft: None,
            artwork: false,
            save: None,
            editing: None,
            stopping: None,
            tag_dialog: None,
            file_info: None,
            follow: None,
            home: PathBuf::new(),
        }
    }

    /// With `home` shown as `~` (the tag dialog's file).
    #[must_use]
    pub fn with_home(mut self, home: PathBuf) -> Self {
        self.home = home;
        self
    }

    /// The focused pane.
    #[must_use]
    pub const fn focus(&self) -> LibraryPane {
        self.focus
    }

    /// What the Artists pane lists.
    #[must_use]
    pub const fn artist_view(&self) -> ArtistView {
        self.artist_view
    }

    /// The style of `pane`'s entries.
    #[must_use]
    pub const fn style(&self, pane: LibraryPane) -> EntryStyle {
        match pane {
            LibraryPane::Artists => self.artists.style,
            LibraryPane::Albums => self.albums.style,
            LibraryPane::Tracks => self.tracks.style,
        }
    }

    /// Sets the style of `pane`'s entries.
    pub const fn set_style(&mut self, pane: LibraryPane, style: EntryStyle) {
        match pane {
            LibraryPane::Artists => self.artists.style = style,
            LibraryPane::Albums => self.albums.style = style,
            LibraryPane::Tracks => self.tracks.style = style,
        }
    }

    /// The Artists entry under the cursor, which scopes the Albums pane.
    fn artist_scope(&self) -> ArtistScope {
        match (self.artists.selected(), self.artist_view) {
            (None, _) => ArtistScope::All,
            (Some(artist), ArtistView::Album) => ArtistScope::AlbumArtist(artist.id),
            (Some(artist), ArtistView::Track) => ArtistScope::TrackArtist(artist.id),
        }
    }

    /// What the Tracks pane shows.
    fn track_set(&self) -> TrackSet {
        let artist = self.artist_scope();
        match self.albums.selected() {
            Some(album) => TrackSet::Album {
                album: album.id,
                artist,
            },
            None => TrackSet::AllAlbums(artist),
        }
    }

    /// The tracks the focused pane's entry stands for: an Artists entry's albums, an Albums
    /// entry's tracks, or the track. `None` on an empty Tracks pane.
    fn highlighted(&self) -> Option<TrackSet> {
        match self.focus {
            LibraryPane::Artists => Some(TrackSet::AllAlbums(self.artist_scope())),
            LibraryPane::Albums => Some(self.track_set()),
            LibraryPane::Tracks => self
                .tracks
                .selected()
                .map(|track| TrackSet::Tracks(vec![track.id])),
        }
    }

    /// `set`, as the view browses.
    fn library_tracks(&self, set: TrackSet) -> LibraryTracks {
        LibraryTracks {
            set,
            browse: self.browse.clone(),
        }
    }

    /// `a` `A` `i`: the focused entry's tracks to the queue.
    fn enqueue(&self, at: Where) -> Option<Intent> {
        let set = self.highlighted()?;
        Some(Intent::Enqueue {
            tracks: self.library_tracks(set),
            at,
        })
    }

    /// `⏎`: the focused entry's tracks to the queue as `library.enter` says, playing them. To
    /// replace the queue, a track brings its whole pane and plays from itself.
    fn play(&self) -> Option<Intent> {
        let at = match self.enter {
            Enter::Append => Where::End,
            Enter::Replace => Where::Replace,
            Enter::Next => Where::Next,
        };
        let (set, from) = match (self.enter, self.focus, self.tracks.selected()) {
            (Enter::Replace, LibraryPane::Tracks, Some(track)) => {
                (self.track_set(), Some(track.id))
            }
            _ => (self.highlighted()?, None),
        };
        Some(Intent::Play {
            tracks: self.library_tracks(set),
            at,
            from,
        })
    }

    /// `c`: selects the playing track, its album and artist, and focuses the Tracks pane. In
    /// the track-artist view the artist is the first credited one listed. What isn't listed
    /// (the filter hides it, say) leaves its pane on the *All* entry.
    fn reveal(&mut self, ctx: &ViewCtx<'_>) {
        let Some(track) = playing_track(ctx) else {
            return;
        };
        if self.aim_at(track, ctx) {
            self.refresh(LibraryPane::Tracks, ctx);
        }
    }

    /// Has the next refresh select `track`, its album and artist, with the Tracks pane focused.
    /// `false` when the library doesn't have it.
    fn aim_at(&mut self, track: TrackId, ctx: &ViewCtx<'_>) -> bool {
        let Ok(Some(located)) = ctx.library.locate(track) else {
            return false;
        };
        self.artists.close_find();
        self.albums.close_find();
        self.tracks.close_find();
        let artist = match self.artist_view {
            ArtistView::Album => located.album_artist,
            ArtistView::Track => {
                let listed = self.artists.rows();
                located
                    .artists
                    .iter()
                    .copied()
                    .find(|id| listed.iter().any(|artist| artist.id == *id))
                    .unwrap_or(located.album_artist)
            }
        };
        self.artists.reload = Some(Reload::Reveal(artist));
        self.albums.reload = Some(Reload::Reveal(located.album));
        self.tracks.reload = Some(Reload::Reveal(track));
        self.focus = LibraryPane::Tracks;
        true
    }

    /// The library holds nothing (rather than nothing that passes the filter, or no track
    /// with a credited artist).
    fn is_empty(&self) -> bool {
        matches!(&self.artists.rows, Ok(rows) if rows.is_empty())
            && self.all.tracks == 0
            && self.browse.filter.terms.is_empty()
    }

    /// Whether the filter bar has focus.
    #[must_use]
    pub const fn is_filtering(&self) -> bool {
        self.filtering
    }

    /// Whether `pane` is drawn focused: it's the focused pane, and the filter bar doesn't have
    /// focus.
    fn pane_focused(&self, pane: LibraryPane) -> bool {
        !self.filtering && self.focus == pane
    }

    /// Parses the filter bar's text: a valid filter goes to every pane, which are read again
    /// keeping their cursors; an invalid one is kept to show, the panes left as they were.
    fn apply_filter(&mut self) {
        self.filter_due = None;
        match filter::parse(self.filter.value()) {
            Ok(query) => {
                self.filter_error = None;
                if query != self.browse.filter {
                    self.browse.filter = query;
                    self.artists.stale();
                    self.albums.stale();
                    self.tracks.stale();
                }
            }
            Err(error) => self.filter_error = Some(error),
        }
    }

    /// A key while the filter bar has focus.
    fn handle_filter(&mut self, action: Action, ctx: &ViewCtx<'_>) -> Handled {
        let mut handled = Handled::Consumed;
        match action {
            Action::Submit | Action::SwitchFocus => {
                if self.filter_due.is_some() {
                    self.apply_filter();
                }
                self.filtering = false;
                self.draft = None;
                if let Some(intent) = self.remember(ctx) {
                    handled = Handled::Intent(intent);
                }
            }
            Action::Back => {
                self.filter.clear();
                self.apply_filter();
                self.filtering = false;
                self.draft = None;
            }
            Action::Up => self.recall_older(ctx),
            Action::Down => self.recall_newer(ctx),
            Action::ClearLine | Action::DeleteWord => {
                let edit = self.filter.apply(action);
                self.edited(edit, ctx);
            }
            _ => return Handled::Ignored,
        }
        self.refresh(self.focus, ctx);
        handled
    }

    /// After an edit to the filter bar: a change applies once the bar has been left alone for
    /// [`FILTER_PAUSE`].
    fn edited(&mut self, edit: Edit, ctx: &ViewCtx<'_>) {
        if edit == Edit::Changed {
            self.filter_due = Some(ctx.now + FILTER_PAUSE);
        }
    }

    /// The filters used before, read the first time they're needed.
    fn history(&mut self, ctx: &ViewCtx<'_>) -> &mut Vec<String> {
        self.history.get_or_insert_with(|| {
            ctx.library.filter_history().unwrap_or_else(|error| {
                tracing::warn!(%error, "can't read the filter history");
                Vec::new()
            })
        })
    }

    /// Leaving the bar: a valid, non-empty filter that isn't in the history yet goes in as the
    /// newest, and is to be saved. One from the history, edited or not, keeps its place.
    fn remember(&mut self, ctx: &ViewCtx<'_>) -> Option<Intent> {
        let text = self.filter.value().trim().to_owned();
        if text.is_empty() || self.filter_error.is_some() {
            return None;
        }
        let history = self.history(ctx);
        if history.contains(&text) {
            return None;
        }
        history.insert(0, text.clone());
        history.truncate(FILTER_HISTORY_LIMIT);
        Some(Intent::RememberFilter(text))
    }

    /// Where the bar's text is in the history, newest first, if it's there.
    fn recalled(&mut self, ctx: &ViewCtx<'_>) -> Option<usize> {
        let text = self.filter.value().trim().to_owned();
        self.history(ctx).iter().position(|used| *used == text)
    }

    /// `↑`: from a filter in the history, the next older one; from anything else, the newest,
    /// keeping what was typed for `↓` to bring back. Applied at once.
    fn recall_older(&mut self, ctx: &ViewCtx<'_>) {
        let recalled = self.recalled(ctx);
        let at = recalled.map_or(0, |at| at + 1);
        let Some(text) = self.history(ctx).get(at).cloned() else {
            return;
        };
        if recalled.is_none() {
            self.draft = Some(self.filter.value().to_owned());
        }
        self.show_filter(text);
    }

    /// `↓`: from a filter in the history, the next newer one; from the newest, what was being
    /// typed before `↑`, or no filter. Text that isn't in the history is already past the
    /// newest: nothing to do.
    fn recall_newer(&mut self, ctx: &ViewCtx<'_>) {
        match self.recalled(ctx) {
            Some(0) => {
                let draft = self.draft.take().unwrap_or_default();
                self.show_filter(draft);
            }
            Some(at) => {
                let text = self.history(ctx)[at - 1].clone();
                self.show_filter(text);
            }
            None => {}
        }
    }

    /// Puts `text` in the bar and applies it at once.
    fn show_filter(&mut self, text: String) {
        self.filter = TextField::with_value(text);
        self.apply_filter();
    }

    /// Reads what's stale, from the Artists pane up to `upto`, once a filter that's due has
    /// been applied.
    fn refresh(&mut self, upto: LibraryPane, ctx: &ViewCtx<'_>) {
        if self.filter_due.is_some_and(|due| ctx.now >= due) {
            self.apply_filter();
        }
        if self.version != Some(ctx.library_version) {
            self.version = Some(ctx.library_version);
            self.artists.stale();
            self.albums.stale();
            self.tracks.stale();
            // What tags were edited is selected where the library has it now.
            self.follow_edits(ctx);
        }
        if self.show_editions != ctx.ui.show_editions {
            self.show_editions = ctx.ui.show_editions;
            self.albums.stale();
            self.tracks.stale();
        }
        let library = ctx.library;
        if let Some(reload) = self.artists.reload.take() {
            let rows = library.artists(self.artist_view, &self.browse);
            // The album-artist view's totals follow from its rows, which saves reading the
            // whole library again (DESIGN.md §7.7).
            self.all = match (&rows, self.artist_view) {
                (Ok(rows), ArtistView::Album) => Totals::of_album_artists(rows),
                _ => library
                    .totals(self.artist_view, ArtistScope::All, &self.browse)
                    .unwrap_or_default(),
            };
            self.artists.set(rows, reload);
        }
        if upto == LibraryPane::Artists {
            return;
        }
        if let Some(reload) = self.albums.reload.take() {
            let scope = self.artist_scope();
            let rows = library
                .albums(scope, &self.browse)
                .map(|rows| shown_editions(rows, self.show_editions));
            self.albums.set(rows, reload);
            self.scope = if scope == ArtistScope::All {
                self.all
            } else {
                library
                    .totals(self.artist_view, scope, &self.browse)
                    .unwrap_or_default()
            };
        }
        if upto == LibraryPane::Albums {
            return;
        }
        if let Some(reload) = self.tracks.reload.take() {
            let rows = library
                .track_rows(&self.track_set(), &self.browse)
                .map(|rows| shown_album_editions(rows, self.show_editions));
            self.tracks.set(rows, reload);
        }
    }

    /// The panes right of `pane` show something new: their cursors start at the top, and a
    /// quick-find there is over.
    fn moved_in(&mut self, pane: LibraryPane) {
        if pane < LibraryPane::Albums {
            self.albums.reload = Some(Reload::First);
            self.albums.close_find();
        }
        if pane < LibraryPane::Tracks {
            self.tracks.reload = Some(Reload::First);
            self.tracks.close_find();
        }
    }

    /// The entries under the three cursors, to notice when quick-find moved one.
    fn selection(&self) -> (Option<ArtistId>, Option<AlbumId>, Option<TrackId>) {
        (
            self.artists.selected().map(Keyed::key),
            self.albums.selected().map(Keyed::key),
            self.tracks.selected().map(Keyed::key),
        )
    }

    /// Whether the focused pane's quick-find is open, and whether keys go to its query.
    fn finding(&self) -> (bool, bool) {
        let find = match self.focus {
            LibraryPane::Artists => &self.artists.find,
            LibraryPane::Albums => &self.albums.find,
            LibraryPane::Tracks => &self.tracks.find,
        };
        (find.is_open(), find.is_typing())
    }

    /// Runs `change` on the focused pane's quick-find; if it moved the cursor to another entry,
    /// the panes to the right follow.
    fn finding_change(&mut self, change: impl FnOnce(&mut Self)) {
        let before = self.selection();
        change(self);
        if self.selection() != before {
            self.moved_in(self.focus);
        }
    }

    /// A key while typing a quick-find query.
    fn handle_find(&mut self, action: Action) -> Handled {
        match action {
            Action::Submit => focused_pane!(self, pane => pane.find.keep()),
            Action::Back => focused_pane!(self, pane => pane.close_find()),
            Action::Up | Action::Down => self.finding_change(|view| {
                view.step(action);
            }),
            Action::ClearLine | Action::DeleteWord => {
                self.finding_change(|view| focused_pane!(view, pane => pane.find_action(action)));
            }
            _ => return Handled::Ignored,
        }
        Handled::Consumed
    }

    fn step(&mut self, action: Action) -> Option<bool> {
        match self.focus {
            LibraryPane::Artists => self.artists.step(action),
            LibraryPane::Albums => self.albums.step(action),
            LibraryPane::Tracks => self.tracks.step(action),
        }
    }

    /// Settings changed: what `⏎` does, whether every copy shows (the panes read again, keeping
    /// their cursors), and what the Artists pane lists (switched as `t` does).
    fn set_options(&mut self, enter: Enter, all_copies: bool, artists: Option<ArtistView>) {
        self.enter = enter;
        if all_copies != self.browse.all_copies {
            self.browse.all_copies = all_copies;
            self.artists.stale();
            self.albums.stale();
            self.tracks.stale();
        }
        if artists.is_some_and(|artists| artists != self.artist_view) {
            self.toggle_artists();
        }
    }

    /// `t`: album artists ↔ track artists, staying on the same artist and album if they're in
    /// the other view.
    fn toggle_artists(&mut self) {
        self.artist_view = match self.artist_view {
            ArtistView::Album => ArtistView::Track,
            ArtistView::Track => ArtistView::Album,
        };
        self.artists.reload = Some(self.artists.keep());
        self.albums.reload = Some(self.albums.keep());
        self.tracks.reload = Some(self.tracks.keep());
    }

    /// The pane titles: the Artists one says which artists, the Tracks one *all albums*. When
    /// `narrow`, the Albums and Tracks titles are breadcrumbs of the entries to their left.
    fn titles(&self, narrow: bool) -> [String; 3] {
        let artists = match self.artist_view {
            ArtistView::Album => "Artists",
            ArtistView::Track => "Track artists",
        };
        if narrow {
            let artist = self
                .artists
                .selected()
                .map_or("All artists", |artist| artist.name.as_str());
            let album = self
                .albums
                .selected()
                .map_or("All albums", |album| album.title.as_str());
            return [
                artists.to_owned(),
                artist.to_owned(),
                format!("{artist} › {album}"),
            ];
        }
        let tracks = if matches!(self.track_set(), TrackSet::AllAlbums(_)) {
            "Tracks · all albums"
        } else {
            "Tracks"
        };
        [artists.to_owned(), "Albums".to_owned(), tracks.to_owned()]
    }

    /// The row above the panes: the filter bar's place, and the totals.
    /// The filter bar's row: the prompt and the field, then on the right why the filter doesn't
    /// parse, or the totals. The right side gives way first when the row is tight.
    fn render_filter_row(&self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        let theme = ctx.theme;
        // Editing a line, the prompt says so in the accent, and the line is named on the right.
        let prompt = if self.editing.is_some() {
            " Editing ▏"
        } else {
            " Filter ▏"
        };
        frame.buffer_mut().set_stringn(
            area.x,
            area.y,
            prompt,
            usize::from(area.width),
            theme.style(if self.filtering || self.editing.is_some() {
                StyleKey::FilterPromptFocused
            } else {
                StyleKey::FilterPrompt
            }),
        );
        let field_x = area.x.saturating_add(text_width(prompt)).min(area.right());
        let right = if let Some(error) = &self.filter_error {
            Some((error.to_string(), StyleKey::TextError))
        } else if let Some(line) = &self.editing {
            Some((line.label(), StyleKey::TextDim))
        } else if self.is_empty() || self.error().is_some() {
            None
        } else if self.browse.filter.terms.is_empty() {
            Some((
                format!("all {}", count_noun(self.all.tracks, "track", "tracks")),
                StyleKey::TextDim,
            ))
        } else {
            Some((
                format!(
                    "{} · {}",
                    count_noun(self.all.artists, "artist", "artists"),
                    count_noun(self.all.tracks, "track", "tracks")
                ),
                StyleKey::TextDim,
            ))
        };
        let room = area.right() - field_x;
        // The field keeps room for its text (and the cursor after it) before the right side
        // shows; one column of margin follows the right side.
        let wanted = text_width(self.filter.value())
            .saturating_add(1)
            .max(FIELD_MIN_WIDTH);
        let mut field_right = area.right().saturating_sub(1);
        if let Some((text, style)) = right {
            let width = text_width(&text);
            if wanted
                .saturating_add(2)
                .saturating_add(width)
                .saturating_add(1)
                <= room
            {
                let x = area.right() - 1 - width;
                frame
                    .buffer_mut()
                    .set_string(x, area.y, text, theme.style(style));
                field_right = x.saturating_sub(2);
            }
        }
        let field = Rect {
            x: field_x,
            y: area.y,
            width: field_right.saturating_sub(field_x),
            height: 1,
        };
        let mut widget = self.filter.widget(theme, "");
        if let Some(error) = &self.filter_error {
            let marked = theme
                .style(StyleKey::TextError)
                .add_modifier(Modifier::UNDERLINED);
            widget = widget.marked(error.span.clone(), marked);
        }
        frame.render_widget(widget, field);
        if self.filtering && !field.is_empty() {
            frame.set_cursor_position(self.filter.cursor_position(field));
        }
    }

    /// Why a pane couldn't be read, if one couldn't.
    fn error(&self) -> Option<&str> {
        [
            self.artists.rows.as_ref().err(),
            self.albums.rows.as_ref().err(),
            self.tracks.rows.as_ref().err(),
        ]
        .into_iter()
        .flatten()
        .next()
        .map(String::as_str)
    }
}

/// One pane across the Library with `lines` in it: the empty library, or a read error.
fn render_message(
    frame: &mut Frame<'_>,
    area: Rect,
    lines: &[(String, StyleKey)],
    ctx: &ViewCtx<'_>,
) {
    let pane_frame = PaneFrame::new(
        vec![Pane::new("Library").focused(true)],
        ctx.ui.borders,
        ctx.theme,
    );
    frame.render_widget(&pane_frame, area);
    let inner = pane_frame.inner(area)[0];
    let buf = frame.buffer_mut();
    let x = inner.x.saturating_add(3);
    let room = usize::from(inner.right().saturating_sub(x));
    for ((line, style), y) in lines.iter().zip(inner.y.saturating_add(1)..inner.bottom()) {
        buf.set_stringn(x, y, line, room, ctx.theme.style(*style));
    }
}

/// The §3.6 empty-library message.
fn render_empty(frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
    let sources = key_label(ctx, Action::ShowSources);
    let enter = key_label_in(ctx, KeyContext::LibraryArtists, Action::Activate);
    let lines = [
        ("Your library is empty.".to_owned(), StyleKey::Text),
        (
            format!(
                "Press {sources} to open Sources and add a music folder, or {enter} to go there now."
            ),
            StyleKey::Text,
        ),
    ];
    render_message(frame, area, &lines, ctx);
}

impl Default for LibraryView {
    fn default() -> Self {
        Self::new(LibraryOptions::default())
    }
}

fn text_width(text: &str) -> u16 {
    u16::try_from(width(text)).unwrap_or(u16::MAX)
}

/// The pane action (`←` `→`, or what they're rebound to) that `chord` is in the Library.
fn pane_key(chord: KeyChord, ctx: &ViewCtx<'_>) -> Option<Action> {
    [Action::FocusLeft, Action::FocusRight]
        .into_iter()
        .find(|&action| {
            ctx.keymap
                .binding(KeyContext::Library, action)
                .is_some_and(|binding| binding.keys.iter().any(|keys| keys[..] == [chord]))
        })
}

/// The library track being heard, if any.
fn playing_track(ctx: &ViewCtx<'_>) -> Option<TrackId> {
    ctx.playing
        .filter(|_| ctx.status.state != PlayState::Stopped)
        .and_then(|entry| entry.track.id)
}

/// Album rows with their titles as shown, each with its edition when `show_editions` is set or
/// another album of the artist has its title (DESIGN.md §3.6, *Editions*). The pane, its
/// breadcrumb and quick-find all go by the title, so it's put there once.
fn shown_editions(rows: Vec<AlbumRow>, show_editions: bool) -> Vec<AlbumRow> {
    rows.into_iter()
        .map(|row| AlbumRow {
            title: row.shown_title(show_editions).into_owned(),
            ..row
        })
        .collect()
}

/// Track rows with their albums as shown, as [`shown_editions`] shows album titles.
fn shown_album_editions(rows: Vec<TrackRow>, show_editions: bool) -> Vec<TrackRow> {
    rows.into_iter()
        .map(|row| TrackRow {
            album: row.shown_album(show_editions).into_owned(),
            ..row
        })
        .collect()
}

/// The rows read, or none.
fn ok<T>(rows: &Result<Vec<T>, String>) -> &[T] {
    rows.as_deref().unwrap_or_default()
}

/// An artist or album pane's rows: the *All* entry, then the rest.
fn entries<'a>(
    first: Entry<'a>,
    rest: impl Iterator<Item = Entry<'a>>,
    look: Look,
) -> Vec<EntryRow<'a>> {
    std::iter::once(first)
        .chain(rest)
        .map(|entry| EntryRow { entry, look })
        .collect()
}

/// How an artist or album pane `inner` wide draws its entries in `style`.
fn look(style: EntryStyle, inner: Rect, borders: u16, ctx: &ViewCtx<'_>) -> Look {
    let wide = inner.width + borders >= TALL_MIN_WIDTH;
    let art = ctx
        .art
        .filter(|painter| wide && style == EntryStyle::Artwork && painter.shows_artwork())
        .map_or(0, |painter| painter.cols(TALL_LINES));
    let lines = if !wide || style == EntryStyle::Text {
        1
    } else if art > 0 {
        TALL_LINES
    } else {
        2
    };
    Look { lines, art }
}

/// Where an artist or album pane's cursor goes to recall `pick`: the row if it's still there, else the
/// first.
fn recalled<Id>(pick: Pick<Id>) -> Reload<Id> {
    match pick {
        Pick::All => Reload::Keep(None),
        Pick::Row(id) => Reload::Keep(Some(id)),
    }
}

impl Component for LibraryView {
    fn remember(&self, memory: &mut ViewMemory) {
        let library = &mut memory.library;
        library.styles = [self.artists.style, self.albums.style, self.tracks.style].map(Some);
        library.artist_view = Some(self.artist_view);
        library.filter = Some(self.filter.value().to_owned()).filter(|text| !text.is_empty());
        library.focus = Some(self.focus);
        library.artist = self.artists.remembered();
        library.album = self.albums.remembered();
        // The Tracks pane has no *All* entry.
        library.track = match self.tracks.remembered() {
            Some(Pick::Row(id)) => Some(id),
            Some(Pick::All) | None => None,
        };
    }

    fn recall(&mut self, memory: &ViewMemory) {
        let library = &memory.library;
        let panes = [
            LibraryPane::Artists,
            LibraryPane::Albums,
            LibraryPane::Tracks,
        ];
        for (pane, style) in panes.into_iter().zip(library.styles) {
            if let Some(style) = style {
                self.set_style(pane, style);
            }
        }
        if let Some(view) = library.artist_view {
            self.artist_view = view;
        }
        if let Some(text) = &library.filter {
            self.show_filter(text.clone());
        }
        if let Some(focus) = library.focus {
            self.focus = focus;
        }
        if let Some(artist) = library.artist {
            self.artists.reload = Some(recalled(artist));
        }
        if let Some(album) = library.album {
            self.albums.reload = Some(recalled(album));
        }
        if let Some(track) = library.track {
            self.tracks.reload = Some(Reload::Keep(Some(track)));
        }
    }

    fn context(&self) -> KeyContext {
        if self.stopping.is_some() {
            return KeyContext::StopEditing;
        }
        if let Some(dialog) = &self.save {
            return dialog.context();
        }
        if let Some(dialog) = &self.tag_dialog {
            return dialog.context();
        }
        if let Some(dialog) = &self.file_info {
            return dialog.context();
        }
        if self.filtering {
            return KeyContext::Filter;
        }
        if self.finding().1 {
            return KeyContext::QuickFindInput;
        }
        match self.focus {
            LibraryPane::Artists => KeyContext::LibraryArtists,
            LibraryPane::Albums => KeyContext::LibraryAlbums,
            LibraryPane::Tracks => KeyContext::LibraryTracks,
        }
    }

    fn handle(&mut self, action: Action, ctx: &ViewCtx<'_>) -> Handled {
        self.refresh(self.focus, ctx);
        if self.stopping.is_some() {
            self.handle_stopping(action);
            return Handled::Consumed;
        }
        if self.save.is_some() {
            return self.handle_save(action, ctx);
        }
        if self.tag_dialog.is_some() {
            return self.handle_tags(action, ctx);
        }
        if let Some(dialog) = &mut self.file_info {
            let handled = dialog.handle(action, ctx);
            if dialog.is_closed() {
                self.file_info = None;
            }
            return handled;
        }
        if self.filtering {
            return self.handle_filter(action, ctx);
        }
        if self.finding().1 {
            return self.handle_find(action);
        }
        if self.is_empty() {
            return match action {
                Action::Activate => Handled::Intent(Intent::Show(ManagerMode::Sources)),
                _ => Handled::Ignored,
            };
        }
        if let Some(moved) = self.step(action) {
            if moved {
                self.moved_in(self.focus);
            }
            return Handled::Consumed;
        }
        if action == Action::SaveFilter {
            return self.ask_save(ctx);
        }
        // Nothing to play from an unreadable library.
        let readable = self.error().is_none();
        if action == Action::EditTags && readable {
            return self.edit_tags(ctx);
        }
        if action == Action::FileInfo && readable {
            return self.open_file_info(ctx);
        }
        let intent = match action {
            Action::Activate if readable => self.play(),
            Action::Append if readable => self.enqueue(Where::End),
            Action::Prepend if readable => self.enqueue(Where::Start),
            Action::PlayNext if readable => self.enqueue(Where::Next),
            Action::Reveal if readable => {
                self.reveal(ctx);
                return Handled::Consumed;
            }
            _ => None,
        };
        if let Some(intent) = intent {
            return Handled::Intent(intent);
        }
        match action {
            Action::FocusLeft => self.focus = self.focus.left(),
            Action::FocusRight => self.focus = self.focus.right(),
            Action::CycleView => {
                let tall = self.artwork || self.focus == LibraryPane::Tracks;
                self.set_style(self.focus, self.style(self.focus).next(tall));
            }
            Action::ToggleArtists => self.toggle_artists(),
            Action::SwitchFocus => self.filtering = true,
            Action::QuickFind => focused_pane!(self, pane => pane.open_find()),
            Action::Back if self.finding().0 => focused_pane!(self, pane => pane.close_find()),
            Action::Back if self.editing.is_some() => self.stop_editing(None),
            _ => return Handled::Ignored,
        }
        Handled::Consumed
    }

    fn key(&mut self, chord: KeyChord, ctx: &ViewCtx<'_>) -> Handled {
        if self.stopping.is_some() {
            return Handled::Consumed;
        }
        if let Some(dialog) = &mut self.save {
            dialog.key(chord);
            return Handled::Consumed;
        }
        if let Some(dialog) = &mut self.tag_dialog {
            dialog.key(chord, ctx);
            return Handled::Consumed;
        }
        if self.file_info.is_some() {
            return Handled::Ignored;
        }
        if self.filtering {
            let edit = self.filter.handle(chord);
            self.edited(edit, ctx);
            return Handled::Consumed;
        }
        if !self.finding().1 {
            return Handled::Ignored;
        }
        self.refresh(self.focus, ctx);
        // The pane keys keep the narrowing and change pane, as `⏎` then the key would.
        if let Some(action) = pane_key(chord, ctx) {
            focused_pane!(self, pane => pane.find.keep());
            self.focus = match action {
                Action::FocusLeft => self.focus.left(),
                _ => self.focus.right(),
            };
            return Handled::Consumed;
        }
        self.finding_change(|view| focused_pane!(view, pane => pane.find_key(chord)));
        Handled::Consumed
    }

    fn wake_at(&self) -> Option<Instant> {
        self.filter_due
    }

    fn command(&mut self, command: ViewCommand) {
        match command {
            ViewCommand::Filter(text) => {
                self.filter = TextField::with_value(text);
                self.filtering = false;
                self.apply_filter();
            }
            ViewCommand::EditLine(line) => self.edit_line(line),
            ViewCommand::LineSaved => self.editing = None,
            ViewCommand::LibraryOptions {
                enter,
                all_copies,
                artists,
            } => self.set_options(enter, all_copies, artists),
            ViewCommand::LineDeleted {
                playlist,
                number,
                line,
            } => self.line_deleted(playlist, number, line),
            ViewCommand::AddRefused { .. }
            | ViewCommand::SourceAdded(_)
            | ViewCommand::ShowLine { .. }
            | ViewCommand::PlaylistsAdded { .. } => {}
            ViewCommand::TagsWritten { written } => self.tags_written(written),
            command @ ViewCommand::FileInfo { .. } => {
                if let Some(dialog) = &mut self.file_info {
                    dialog.answer(command);
                }
            }
            ViewCommand::ConfirmCommand(question) => self.confirm_command(question),
        }
    }

    fn wake(&mut self, ctx: &ViewCtx<'_>) {
        if self.filter_due.is_some_and(|due| ctx.now >= due) {
            self.apply_filter();
        }
    }

    fn mouse(&mut self, mouse: Mouse, ctx: &ViewCtx<'_>) -> Handled {
        if let Some(dialog) = &mut self.file_info {
            return dialog.mouse(mouse, ctx);
        }
        // The dialogs take none of it.
        if self.save.is_some() || self.stopping.is_some() || self.tag_dialog.is_some() {
            return Handled::Consumed;
        }
        let at = mouse.at;
        let wheel = match mouse.kind {
            MouseKind::ScrollUp => Some(false),
            MouseKind::ScrollDown => Some(true),
            MouseKind::Press | MouseKind::DoubleClick => None,
            MouseKind::Drag | MouseKind::Release => return Handled::Ignored,
        };
        if self.filter_area.contains(at) {
            if wheel.is_none() && !self.filtering {
                return self.handle(Action::SwitchFocus, ctx);
            }
            return Handled::Consumed;
        }
        let panes = [
            LibraryPane::Artists,
            LibraryPane::Albums,
            LibraryPane::Tracks,
        ];
        let Some(pane) = panes
            .into_iter()
            .find(|&pane| pane_of!(self, pane, list => list.list.contains(at)))
        else {
            return Handled::Ignored;
        };
        // Leaving the filter bar as `Tab` does, and a quick-find query kept as a pane key
        // keeps it.
        let mut handled = Handled::Consumed;
        if self.filtering {
            handled = self.handle_filter(Action::SwitchFocus, ctx);
        }
        if self.finding().1 {
            focused_pane!(self, find => find.find.keep());
        }
        self.focus = pane;
        self.refresh(pane, ctx);
        let moved = match wheel {
            Some(down) => pane_of!(self, pane, list => list.list.wheel(down, list.shown())),
            None => match pane_of!(self, pane, list => list.click(at)) {
                Some(moved) => moved,
                None => return handled,
            },
        };
        if moved {
            self.moved_in(pane);
        }
        if mouse.kind == MouseKind::DoubleClick {
            return self.handle(Action::Activate, ctx);
        }
        handled
    }

    fn render(&mut self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        self.render_view(frame, area, ctx);
        if let Some(dialog) = &mut self.save {
            dialog.render(frame, area, ctx);
        }
        if let Some(dialog) = &self.tag_dialog {
            dialog.render(frame, area, ctx);
        }
        if let Some(dialog) = &mut self.file_info {
            dialog.render(frame, area, ctx);
        }
        if let (Some(stopping), Some(line)) = (&self.stopping, &self.editing) {
            render_stopping(frame, area, line, stopping.next.as_ref(), ctx);
        }
    }

    /// While editing a line, the help bar starts with what ends it: `w save line  Esc stop
    /// editing`.
    fn help(&self, ctx: &ViewCtx<'_>) -> Vec<HelpItem> {
        let context = self.context();
        let mut items = ctx.keymap.help_bar(context, ctx.ui.keys);
        if self
            .tag_dialog
            .as_ref()
            .is_some_and(|dialog| !dialog.runs())
        {
            // No command applies: `Ctrl-T` is hidden.
            items.retain(|item| item.label != "run");
        }
        let panes = matches!(
            context,
            KeyContext::LibraryArtists | KeyContext::LibraryAlbums | KeyContext::LibraryTracks
        );
        if self.editing.is_none() || !panes {
            return items;
        }
        items.retain(|item| item.label != "save");
        let first = |action, label| HelpItem {
            keys: key_label_in(ctx, context, action),
            label,
            priority: EDITING_PRIORITY,
        };
        let mut editing = vec![
            first(Action::SaveFilter, "save line"),
            first(Action::Back, "stop editing"),
        ];
        editing.append(&mut items);
        editing
    }
}

impl LibraryView {
    /// Starts editing `line`: its filter goes in the bar, applied, and the bar takes focus with
    /// the cursor at the end, ready to change it. While another line is being edited with a
    /// change, asks first.
    fn edit_line(&mut self, line: LineEdit) {
        if let Some(editing) = &self.editing {
            let same = editing.playlist == line.playlist && editing.line == line.line;
            if same {
                self.filtering = true;
                return;
            }
            if self.line_changed() {
                self.stopping = Some(Stopping { next: Some(line) });
                return;
            }
        }
        self.save = None;
        self.filter = TextField::with_value(line.text.clone());
        self.filtering = true;
        self.draft = None;
        self.apply_filter();
        self.editing = Some(line);
    }

    /// A filter of `playlist` was deleted, its `number` on the file's `line`: the line being
    /// edited after it moves up, and the line itself isn't there to edit any more (the filter
    /// stays in the bar).
    fn line_deleted(&mut self, playlist: PlaylistId, number: usize, line: usize) {
        let Some(editing) = self
            .editing
            .as_mut()
            .filter(|edit| edit.playlist == playlist)
        else {
            return;
        };
        if editing.number == number {
            self.editing = None;
            self.stopping = None;
            return;
        }
        editing.count = editing.count.saturating_sub(1);
        if number < editing.number {
            editing.number -= 1;
        }
        if line < editing.line {
            editing.line -= 1;
        }
    }

    /// Whether the bar's filter isn't what the line being edited holds.
    fn line_changed(&self) -> bool {
        self.editing
            .as_ref()
            .is_some_and(|line| line.text.trim() != self.filter.value().trim())
    }

    /// Stops editing, then edits `next` if it's given; with the line changed, asks first.
    fn stop_editing(&mut self, next: Option<LineEdit>) {
        if self.line_changed() {
            self.stopping = Some(Stopping { next });
            return;
        }
        self.editing = None;
        if let Some(next) = next {
            self.edit_line(next);
        }
    }

    /// A key while *Stop editing?* asks: `d` drops the change (the filter stays in the bar, or
    /// the next line's takes its place), `Esc` keeps editing.
    fn handle_stopping(&mut self, action: Action) {
        match action {
            Action::Discard => {
                let next = self.stopping.take().and_then(|stopping| stopping.next);
                self.editing = None;
                if let Some(next) = next {
                    self.edit_line(next);
                }
            }
            Action::Cancel | Action::Back => self.stopping = None,
            _ => {}
        }
    }

    /// `w`: the dialog saving the filter bar's filter, as typed, to a filter playlist. With no
    /// filter, or one that doesn't parse, it doesn't open, and a toast says why.
    fn ask_save(&mut self, ctx: &ViewCtx<'_>) -> Handled {
        let text = self.filter.value().trim();
        if text.is_empty() {
            let tab = key_label_in(ctx, KeyContext::Library, Action::SwitchFocus);
            return Handled::Intent(Intent::Notify(format!(
                "No filter to save: {tab} to the filter bar and type one"
            )));
        }
        if let Err(error) = filter::parse(text) {
            return Handled::Intent(Intent::Notify(format!(
                "Can't save a filter that doesn't parse: {error}"
            )));
        }
        let filter = text.to_owned();
        self.save = Some(match &self.editing {
            Some(line) => SaveDialog::over_line(filter, line.clone(), ctx),
            None => SaveDialog::new(Saving::Filter(filter), ctx),
        });
        Handled::Consumed
    }

    /// A key while the save dialog is open: saving or cancelling closes it.
    fn handle_save(&mut self, action: Action, ctx: &ViewCtx<'_>) -> Handled {
        let Some(dialog) = &mut self.save else {
            return Handled::Ignored;
        };
        match dialog.handle(action, ctx) {
            SaveAnswer::Open => Handled::Consumed,
            SaveAnswer::Cancelled => {
                self.save = None;
                Handled::Consumed
            }
            SaveAnswer::Save(to) => {
                let filter = match dialog.saving() {
                    Saving::Filter(filter) => filter.clone(),
                    Saving::Queue(_) => String::new(),
                };
                self.save = None;
                Handled::Intent(Intent::SaveFilter { filter, to })
            }
        }
    }

    /// The save dialog's title, while it's open.
    #[must_use]
    pub fn save_dialog(&self) -> Option<String> {
        self.save.as_ref().map(SaveDialog::title)
    }

    /// `I` in the Tracks pane: File info for the highlighted track, read from its file.
    fn open_file_info(&mut self, ctx: &ViewCtx<'_>) -> Handled {
        if self.focus != LibraryPane::Tracks {
            return Handled::Ignored;
        }
        let Some(id) = self.tracks.selected().map(|row| row.id) else {
            return Handled::Consumed;
        };
        // Every copy, so a hidden one asked for by id is found.
        let browse = Browse {
            all_copies: true,
            ..Browse::default()
        };
        let track = match ctx.library.tracks(&TrackSet::Tracks(vec![id]), &browse) {
            Ok(tracks) => tracks.into_iter().find(|track| track.id == Some(id)),
            Err(error) => {
                return Handled::Intent(Intent::Notify(format!("Can't read this track: {error}")));
            }
        };
        let Some(locator) = track.map(|track| track.locator) else {
            return Handled::Consumed;
        };
        self.file_info = Some(FileInfoDialog::new(locator.clone(), self.home.clone()));
        Handled::Intent(Intent::Inspect(locator))
    }

    /// The filter bar and the panes, under the dialog if one is open.
    fn render_view(&mut self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        self.refresh(LibraryPane::Tracks, ctx);
        self.artwork = ctx.art.is_some_and(ArtPainter::shows_artwork);
        // What isn't drawn this time can't be clicked.
        self.artists.list.hide();
        self.albums.list.hide();
        self.tracks.list.hide();
        self.filter_area = Rect { height: 1, ..area };
        if area.is_empty() {
            return;
        }
        self.render_filter_row(frame, Rect { height: 1, ..area }, ctx);
        let area = Rect {
            y: area.y + 1,
            height: area.height - 1,
            ..area
        };
        if area.is_empty() {
            return;
        }
        if self.is_empty() {
            render_empty(frame, area, ctx);
            return;
        }
        if let Some(error) = self.error() {
            let lines = [(
                format!("Couldn't read the library: {error}"),
                StyleKey::TextError,
            )];
            render_message(frame, area, &lines, ctx);
            return;
        }
        let narrow = area.width < PANES_MIN_WIDTH;
        let all = [
            LibraryPane::Artists,
            LibraryPane::Albums,
            LibraryPane::Tracks,
        ];
        let focus = [self.focus];
        let shown: &[LibraryPane] = if narrow { &focus } else { &all };
        let titles = self.titles(narrow);
        let queries = [
            self.artists.find.label().unwrap_or_default(),
            self.albums.find.label().unwrap_or_default(),
            self.tracks.find.label().unwrap_or_default(),
        ];
        let panes = shown
            .iter()
            .map(|&pane| {
                let (at, status, share) = match pane {
                    LibraryPane::Artists => (0, self.artists.position(), 3),
                    LibraryPane::Albums => (1, self.albums.position(), 3),
                    LibraryPane::Tracks => (
                        2,
                        self.tracks.found().unwrap_or_else(|| {
                            count_noun(self.tracks.rows().len() as u64, "track", "tracks")
                        }),
                        4,
                    ),
                };
                Pane::new(&titles[at])
                    .status(Line::from(status))
                    .query(&queries[at])
                    .focused(self.pane_focused(pane))
                    .width(Constraint::Fill(share))
            })
            .collect();
        let pane_frame = PaneFrame::new(panes, ctx.ui.borders, ctx.theme);
        frame.render_widget(&pane_frame, area);
        let borders = match ctx.ui.borders {
            Borders::Full => 2,
            Borders::Minimal => 1,
        };
        for (&pane, inner) in shown.iter().zip(pane_frame.inner(area)) {
            match pane {
                LibraryPane::Artists => self.render_artists(frame, inner, borders, ctx),
                LibraryPane::Albums => self.render_albums(frame, inner, borders, ctx),
                LibraryPane::Tracks => self.render_tracks(frame, inner, ctx),
            }
        }
    }

    fn render_artists(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        borders: u16,
        ctx: &ViewCtx<'_>,
    ) {
        // The rows borrow only the pane's rows, not its list.
        let artists = entries(
            Entry::AllArtists(self.all),
            ok(&self.artists.rows).iter().map(Entry::Artist),
            look(self.artists.style, area, borders, ctx),
        );
        let find = &self.artists.find;
        let highlights = |entry: usize| find.highlights(artists[entry].search_text());
        let mut list = RichList::new(&artists, ctx.theme, ctx.icons)
            .focused(self.pane_focused(LibraryPane::Artists))
            .art(ctx.art);
        if let Some(shown) = find.matches() {
            list = list.view(shown).highlights(&highlights);
        }
        frame.render_stateful_widget(list, area, &mut self.artists.list);
    }

    fn render_albums(
        &mut self,
        frame: &mut Frame<'_>,
        area: Rect,
        borders: u16,
        ctx: &ViewCtx<'_>,
    ) {
        let albums = entries(
            Entry::AllAlbums(self.scope),
            ok(&self.albums.rows).iter().map(Entry::Album),
            look(self.albums.style, area, borders, ctx),
        );
        let find = &self.albums.find;
        let highlights = |entry: usize| find.highlights(albums[entry].search_text());
        let mut list = RichList::new(&albums, ctx.theme, ctx.icons)
            .focused(self.pane_focused(LibraryPane::Albums))
            .art(ctx.art);
        if let Some(shown) = find.matches() {
            list = list.view(shown).highlights(&highlights);
        }
        frame.render_stateful_widget(list, area, &mut self.albums.list);
    }

    fn render_tracks(&mut self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        let all_albums = matches!(self.track_set(), TrackSet::AllAlbums(_));
        let tracks = ok(&self.tracks.rows);
        let track_look = TrackLook::new(tracks, self.tracks.style.track_lines(), all_albums);
        let playing = playing_track(ctx);
        let find = &self.tracks.find;
        // One album's discs, each headed; not while quick-find shows its matches in its order.
        let headed = !all_albums && find.matches().is_none() && tracks.iter().any(|t| t.multi_disc);
        let mut disc = None;
        let rows: Vec<TrackEntry<'_>> = tracks
            .iter()
            .map(|row| {
                let first = disc != Some(row.disc());
                disc = Some(row.disc());
                TrackEntry {
                    row,
                    look: track_look,
                    playing: Some(row.id) == playing,
                    heading: (headed && first).then(|| row.disc()),
                }
            })
            .collect();
        let highlights = |entry: usize| find.highlights(rows[entry].search_text());
        let mut list = RichList::new(&rows, ctx.theme, ctx.icons)
            .focused(self.pane_focused(LibraryPane::Tracks));
        if let Some(shown) = find.matches() {
            list = list.view(shown).highlights(&highlights);
        }
        frame.render_stateful_widget(list, area, &mut self.tracks.list);
    }
}

/// *Stop editing line 1 of "Seventies Rock"?*, over `area`: `d` drops the change (and edits
/// `next`, if it's given), `Esc` keeps editing.
fn render_stopping(
    frame: &mut Frame<'_>,
    area: Rect,
    line: &LineEdit,
    next: Option<&LineEdit>,
    ctx: &ViewCtx<'_>,
) {
    let key = |action| key_label_in(ctx, KeyContext::StopEditing, action);
    let discard = match next {
        None => "Discard the change; the filter stays in the bar".to_owned(),
        Some(next) if next.playlist == line.playlist => {
            format!("Discard the change and edit line {}", next.number)
        }
        Some(next) => format!(
            "Discard the change and edit line {} of \"{}\"",
            next.number, next.name
        ),
    };
    let choices = [
        (key(Action::Discard), discard),
        (key(Action::Cancel), "Keep editing".to_owned()),
    ];
    let key_width = choices.iter().map(|(key, _)| width(key)).max().unwrap_or(0);
    let title = format!("Stop editing line {} of \"{}\"?", line.number, line.name);
    let outer = centered(area, STOPPING_WIDTH, 2 + 1 + 2);
    frame.render_widget(&OverlayFrame::new(&title, ctx.theme), outer);
    let inner = OverlayFrame::inner(outer);
    let theme = ctx.theme;
    let buf = frame.buffer_mut();
    for ((key, about), y) in choices.iter().zip(inner.y + 1..inner.bottom()) {
        let x = inner.x + 2;
        let room = usize::from(inner.right().saturating_sub(x));
        buf.set_stringn(x, y, key, room, theme.style(StyleKey::HelpKey));
        let about_x = x.saturating_add(u16::try_from(key_width + 2).unwrap_or(0));
        let room = usize::from(inner.right().saturating_sub(about_x));
        buf.set_stringn(about_x, y, about, room, theme.style(StyleKey::Text));
    }
}

/// The stop question's width, frame included, as in the mockup.
const STOPPING_WIDTH: u16 = 62;
