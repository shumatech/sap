// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Carries out intents (DESIGN.md §4.4 `executor`): state changes, service commands, and effects
//! on the terminal for the run loop. The only place that knows every service.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::Arc;
use std::time::Duration;

use sap_audio::engine::{PlayerCommand, PlayerEvent};

use sap_core::model::{GainMode, Locator, PlaylistId, PlaylistKind, Track, TrackId};
use sap_core::ports::{LibraryError, LibraryRead, PlaylistRead, PreviewLine, SkippedLine};
use sap_core::queue::{EntryId, QueueOp, SortKey, SortSpec};
use sap_core::status::PlayerStatus;
use sap_library::scanner::ScanMode;
use sap_library::{LibraryCommand, SourceSpec, TrackEdits};
use sap_ui::component::ViewCommand;
use sap_ui::intent::{
    Intent, LibraryTracks, LineEdit, ManagerMode, PickerPurpose, QueueEdit, QueueSelect, QueueSort,
    SaveInto, SaveTo, Transport, Where,
};
use sap_ui::screen::Arrangement;
use sap_ui::terminal::DisplayMode;
use sap_ui::widgets::PlayerLayout;

use super::library::LibraryControl;
use super::playback::PlaybackController;
use super::player::Player;
use super::playlists::Playlists;
use super::{AppState, Effect};
use crate::config::Config;
use sap_library::playlists::PlaylistError;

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
    /// Which ReplayGain values are applied (`playback.replaygain`).
    pub replay_gain: GainMode,
}

impl PlaybackOptions {
    /// From `[playback]`.
    #[must_use]
    pub fn new(config: &Config) -> Self {
        Self {
            seek_small: config.playback.seek_small,
            seek_large: config.playback.seek_large,
            gapless: config.playback.gapless,
            replay_gain: GainMode::from(config.playback.replaygain),
        }
    }
}

/// Where shuffles get their seeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seeds {
    /// A new random seed each time.
    Random,
    /// Always this one, so tests know the order.
    Fixed(u64),
}

impl Seeds {
    /// A seed.
    fn next(self) -> u64 {
        match self {
            // Each `RandomState` has new random keys.
            Self::Random => RandomState::new().build_hasher().finish(),
            Self::Fixed(seed) => seed,
        }
    }
}

/// What the executor is configured with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutorOptions {
    /// How playback keys behave.
    pub playback: PlaybackOptions,
    /// Leading words skipped when sorting the queue by name (`library.ignore_articles`).
    pub ignore_articles: Vec<String>,
    /// Where shuffles get their seeds.
    pub seeds: Seeds,
}

impl ExecutorOptions {
    /// From `config`, with random shuffles.
    #[must_use]
    pub fn new(config: &Config) -> Self {
        Self {
            playback: PlaybackOptions::new(config),
            ignore_articles: config.library.ignore_articles.clone(),
            seeds: Seeds::Random,
        }
    }
}

/// A playlist added to the queue.
struct Enqueued {
    /// The entries added, each with its index in the playlist's tracks.
    added: Vec<(usize, EntryId)>,
    /// Where the tracks of the preview's entry asked for start, if one was.
    from: Option<usize>,
    /// A filter playlist's lines that don't parse.
    skipped: Vec<SkippedLine>,
}

/// Intents to state changes and service commands.
pub struct IntentExecutor {
    player: Arc<dyn Player>,
    library: Arc<dyn LibraryControl>,
    playback: PlaybackController,
    options: PlaybackOptions,
    ignore_articles: Vec<String>,
    seeds: Seeds,
}

impl IntentExecutor {
    /// An executor driving `player` and `library`.
    #[must_use]
    pub fn new(
        player: Arc<dyn Player>,
        library: Arc<dyn LibraryControl>,
        options: ExecutorOptions,
    ) -> Self {
        let ExecutorOptions {
            playback,
            ignore_articles,
            seeds,
        } = options;
        Self {
            playback: PlaybackController::new(
                Arc::clone(&player),
                playback.gapless,
                playback.replay_gain,
            ),
            player,
            library,
            options: playback,
            ignore_articles,
            seeds,
        }
    }

    /// The sort `sort` asks for.
    fn sort_spec(&self, sort: QueueSort) -> SortSpec {
        let (key, descending) = match sort {
            QueueSort::By { key, descending } => (key, descending),
            QueueSort::Shuffle => (SortKey::Random(self.seeds.next()), false),
        };
        SortSpec {
            key,
            descending,
            ignore_articles: self.ignore_articles.clone(),
        }
    }

    /// Sorts the whole queue as the sort menu does, as a queue edit of its own.
    pub fn sort_queue(&mut self, sort: QueueSort, state: &mut AppState) {
        state.queue.clear_selection();
        state.queue.apply(QueueOp::Sort(self.sort_spec(sort)));
        self.playback.refresh_next(&state.queue, state.ui.repeat);
    }

    /// How far the seek keys move from now on (`playback.seek_small`, `seek_large`).
    pub const fn set_seek_steps(&mut self, small: Duration, large: Duration) {
        self.options.seek_small = small;
        self.options.seek_large = large;
    }

    /// ReplayGain in `mode` from now on, for the playing track and the next one too.
    pub fn set_replay_gain(&mut self, mode: GainMode, state: &AppState) {
        self.options.replay_gain = mode;
        self.playback.set_gain_mode(mode, &state.queue);
    }

    /// The entries the engine has: the current one, and the next.
    #[must_use]
    pub fn loaded(&self, state: &AppState) -> Vec<EntryId> {
        self.playback.loaded(&state.queue)
    }

    /// Sends `entry`'s gain to the engine again: its ReplayGain tags changed.
    pub fn refresh_gain(&self, entry: EntryId, state: &AppState) {
        self.playback.refresh_gain(entry, &state.queue);
    }

    /// Reads `locators` again, after a track or album command (DESIGN.md §3.6b).
    pub fn reread(&self, locators: Vec<Locator>) {
        self.library.send(LibraryCommand::Reread(locators));
    }

    /// With or without gapless playback from now on: the track after the current one is
    /// loaded early, or no longer.
    pub fn set_gapless(&mut self, gapless: bool, state: &AppState) {
        self.playback.set_gapless(gapless);
        self.playback.refresh_next(&state.queue, state.ui.repeat);
    }

    /// Plays `entry` from its start.
    pub fn play(&mut self, entry: EntryId, state: &mut AppState) {
        self.playback.play(&mut state.queue, entry, false);
    }

    /// Loads `entry` at `at`, playing or held paused: the last session's position.
    pub fn resume(&mut self, entry: EntryId, at: Duration, paused: bool, state: &mut AppState) {
        self.playback.play_at(&mut state.queue, entry, at, paused);
    }

    /// Follows what the engine reports. Returns a message worth showing, if any.
    pub fn on_player_event(&mut self, event: PlayerEvent, state: &mut AppState) -> Option<String> {
        self.playback
            .on_event(event, &mut state.queue, state.ui.repeat)
    }

    /// Adds `tracks`, read from `library`, to the queue at `at`; the entries added are the
    /// answer.
    fn enqueue(
        &mut self,
        tracks: &LibraryTracks,
        at: Where,
        library: &dyn LibraryRead,
        state: &mut AppState,
    ) -> Result<Vec<(EntryId, Option<TrackId>)>, LibraryError> {
        let read = library.tracks(&tracks.set, &tracks.browse)?;
        if read.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<Option<TrackId>> = read.iter().map(|track| track.id).collect();
        let entries = self.add(read, at, state);
        Ok(entries.into_iter().zip(ids).collect())
    }

    /// Adds `playlist`, read from `playlists`, to the queue at `at`, saying where the tracks of
    /// its preview's entry `from` start.
    fn enqueue_playlist(
        &mut self,
        playlist: PlaylistId,
        at: Where,
        from: Option<usize>,
        playlists: &dyn PlaylistRead,
        state: &mut AppState,
    ) -> Result<Enqueued, LibraryError> {
        let read = playlists.tracks(playlist)?;
        let from = from.map(|entry| read.starts.get(entry).copied().unwrap_or(read.tracks.len()));
        let (indices, tracks): (Vec<usize>, Vec<Track>) = read
            .tracks
            .into_iter()
            .enumerate()
            .filter_map(|(index, track)| Some((index, track?)))
            .unzip();
        let added = if tracks.is_empty() {
            Vec::new()
        } else {
            let entries = self.add(tracks, at, state);
            indices.into_iter().zip(entries).collect()
        };
        Ok(Enqueued {
            added,
            from,
            skipped: read.skipped,
        })
    }

    /// Adds `tracks` to the queue at `at`, undoably.
    fn add(&mut self, tracks: Vec<Track>, at: Where, state: &mut AppState) -> Vec<EntryId> {
        let tracks = tracks.into_iter().map(Arc::new).collect();
        let op = match at {
            Where::End => QueueOp::Append(tracks),
            Where::Start => QueueOp::Prepend(tracks),
            Where::Next => QueueOp::InsertNext(tracks),
            Where::Replace => QueueOp::Replace(tracks),
        };
        let entries = state.queue.apply(op);
        self.playback.refresh_next(&state.queue, state.ui.repeat);
        entries
    }

    /// Carries out `intent`, reading tracks from `library` and `playlists`, and returns what the
    /// terminal has to do.
    pub fn execute(
        &mut self,
        intent: Intent,
        library: &dyn LibraryRead,
        playlists: &dyn Playlists,
        state: &mut AppState,
    ) -> Vec<Effect> {
        match intent {
            Intent::Quit => {
                state.quit = true;
                vec![Effect::Quit]
            }
            Intent::Notify(text) => {
                state.toasts.info(text);
                Vec::new()
            }
            // The app makes these itself (`App::edit_setting`).
            // The app's own.
            Intent::Setting(_)
            | Intent::RunCommand(_)
            | Intent::ConfirmCommand(_)
            | Intent::Inspect(_) => Vec::new(),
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
            Intent::QueueSelect(_) | Intent::QueueEdit(_) => {
                self.queue_intent(&intent, state);
                Vec::new()
            }
            Intent::PlayEntry(entry) => {
                self.play(entry, state);
                Vec::new()
            }
            Intent::Picked {
                purpose: PickerPurpose::OpenPlaylist,
                ..
            }
            | Intent::RenamePlaylist { .. }
            | Intent::RemovePlaylist(_)
            | Intent::SaveQueue(_)
            | Intent::SaveFilter { .. }
            | Intent::DeleteEntry { .. }
            | Intent::WriteHeld(_)
            | Intent::UndoLineChange(_)
            | Intent::EnqueuePlaylist { .. }
            | Intent::PlayPlaylist { .. } => {
                self.playlist_intent(intent, playlists, state);
                Vec::new()
            }
            Intent::Picked { .. }
            | Intent::OpenPicker(_)
            | Intent::Browse(_)
            | Intent::EditFilterLine(_)
            | Intent::Rescan { .. }
            | Intent::CancelScan
            | Intent::AddSource { .. }
            | Intent::RemoveSource(_)
            | Intent::RenameSource(..)
            | Intent::ReorderSources(_)
            | Intent::RememberFilter(_)
            | Intent::EditTags { .. }
            | Intent::RenameArtist { .. }
            | Intent::Enqueue { .. }
            | Intent::Play { .. } => {
                self.library_intent(intent, library, state);
                Vec::new()
            }
        }
    }

    /// The intents that select in the queue or edit it.
    fn queue_intent(&mut self, intent: &Intent, state: &mut AppState) {
        let queue = &mut state.queue;
        match intent {
            Intent::QueueSelect(select) => match *select {
                QueueSelect::To(index) => queue.set_cursor(index),
                QueueSelect::Extend(delta) => queue.extend_selection(delta),
                QueueSelect::All => queue.select_all(),
                QueueSelect::Clear => queue.clear_selection(),
            },
            Intent::QueueEdit(edit) => {
                match *edit {
                    QueueEdit::Sort(sort) => {
                        queue.apply(QueueOp::Sort(self.sort_spec(sort)));
                    }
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
            }
            _ => {}
        }
    }

    /// The intents for playlists: opening, renaming and removing them, and loading their
    /// tracks.
    fn playlist_intent(&mut self, intent: Intent, playlists: &dyn Playlists, state: &mut AppState) {
        let (playlist, at, play, from) = match intent {
            Intent::EnqueuePlaylist { playlist, at } => (playlist, at, false, None),
            Intent::PlayPlaylist { playlist, at, from } => (playlist, at, true, from),
            Intent::Picked { path, .. } => {
                self.library.send(LibraryCommand::AddPlaylists(path));
                return;
            }
            Intent::RenamePlaylist { playlist, name } => {
                self.rename_playlist(playlist, &name, playlists, state);
                return;
            }
            Intent::RemovePlaylist(playlist) => {
                // Its held changes are the file's: they're written first. Its history ends.
                write_held(playlist, playlists, state);
                if let Err(error) = playlists.end_line_history(playlist) {
                    tracing::warn!(%playlist, "can't end the line history: {error}");
                }
                self.library.send(LibraryCommand::RemovePlaylist(playlist));
                return;
            }
            Intent::DeleteEntry {
                playlist,
                index,
                was,
            } => {
                delete_entry(playlist, index, &was, playlists, state);
                return;
            }
            Intent::WriteHeld(playlist) => {
                write_held(playlist, playlists, state);
                return;
            }
            Intent::UndoLineChange(playlist) => {
                undo_line_change(playlist, playlists, state);
                return;
            }
            Intent::SaveQueue(to) => {
                self.save_queue(to, playlists, state);
                return;
            }
            Intent::SaveFilter { filter, to } => {
                self.save_filter(&filter, to, playlists, state);
                return;
            }
            _ => return,
        };
        match self.enqueue_playlist(playlist, at, from, playlists, state) {
            Ok(enqueued) => {
                let added = &enqueued.added;
                if play {
                    // The entry asked for, or the next that could be queued.
                    let start = added
                        .iter()
                        .find(|&&(index, _)| enqueued.from.is_some_and(|from| index >= from))
                        .or_else(|| added.first());
                    if let Some(&(_, entry)) = start {
                        self.play(entry, state);
                    }
                } else if !added.is_empty() {
                    state.toasts.info(added_text(added.len(), at));
                }
                report_playlist(playlist, &enqueued, playlists, state);
            }
            Err(error) => {
                tracing::warn!(%playlist, "can't read the playlist: {error}");
                state
                    .toasts
                    .error(format!("Couldn't read the playlist: {error}"));
            }
        }
    }

    /// Saves the queue's tracks `to` a playlist: one that wasn't listed is once it's written,
    /// and a listed one is read again.
    fn save_queue(&self, to: SaveTo, playlists: &dyn Playlists, state: &mut AppState) {
        let tracks: Vec<Track> = state
            .queue
            .entries()
            .iter()
            .map(|entry| entry.track.as_ref().clone())
            .collect();
        let count = tracks_text(tracks.len());
        let saved = match to {
            // Only a filter is saved over a line.
            SaveTo::Line(_) => return,
            SaveTo::New(name) => playlists.save_new(&name, &tracks).map(|path| {
                self.library.send(LibraryCommand::AddPlaylists(path));
                format!("Saved {count} as {name}")
            }),
            SaveTo::Update {
                into: SaveInto::Playlist(playlist),
                append,
            } => playlists.update(playlist, &tracks, append).map(|()| {
                let name = playlists
                    .list()
                    .ok()
                    .and_then(|list| list.into_iter().find(|info| info.id == playlist))
                    .map_or_else(|| "the playlist".to_owned(), |info| info.name);
                saved_text(&count, &name, append)
            }),
            // A file asked about that isn't listed yet: it is now.
            SaveTo::Update {
                into: SaveInto::File(path),
                append,
            } => playlists.update_file(&path, &tracks, append).map(|()| {
                let name = path
                    .file_stem()
                    .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
                self.library.send(LibraryCommand::AddPlaylists(path));
                saved_text(&count, &name, append)
            }),
        };
        match saved {
            Ok(text) => {
                state.playlists_version += 1;
                state.toasts.info(text);
            }
            Err(error) => {
                tracing::warn!("can't save the queue: {error}");
                state
                    .toasts
                    .error(format!("Couldn't save the queue: {error}"));
            }
        }
    }

    /// Saves `filter` `to` a filter playlist: one that wasn't listed is once it's written, and a
    /// listed one is read again. Appending a filter it already has changes nothing.
    fn save_filter(
        &self,
        filter: &str,
        to: SaveTo,
        playlists: &dyn Playlists,
        state: &mut AppState,
    ) {
        let saved = match to {
            SaveTo::Line(line) => {
                save_line(filter, &line, playlists, state);
                return;
            }
            SaveTo::New(name) => playlists.save_filters_new(&name, filter).map(|path| {
                self.library.send(LibraryCommand::AddPlaylists(path));
                (format!("Saved the filter as {name}"), true)
            }),
            SaveTo::Update {
                into: SaveInto::Playlist(playlist),
                append,
            } => playlists
                .update_filters(playlist, filter, append)
                .map(|changed| {
                    let name = playlists
                        .list()
                        .ok()
                        .and_then(|list| list.into_iter().find(|info| info.id == playlist))
                        .map_or_else(|| "the playlist".to_owned(), |info| info.name);
                    filter_saved_text(&name, append, changed)
                }),
            // A file asked about that isn't listed yet: it is now.
            SaveTo::Update {
                into: SaveInto::File(path),
                append,
            } => playlists
                .update_filters_file(&path, filter, append)
                .map(|changed| {
                    let name = path
                        .file_stem()
                        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
                    self.library.send(LibraryCommand::AddPlaylists(path));
                    filter_saved_text(&name, append, changed)
                }),
        };
        match saved {
            Ok((text, changed)) => {
                if changed {
                    state.playlists_version += 1;
                }
                state.toasts.info(text);
            }
            Err(error) => {
                tracing::warn!("can't save the filter: {error}");
                state
                    .toasts
                    .error(format!("Couldn't save the filter: {error}"));
            }
        }
    }

    /// Renames `playlist`'s file to `name`; its row follows it.
    fn rename_playlist(
        &self,
        playlist: PlaylistId,
        name: &str,
        playlists: &dyn Playlists,
        state: &mut AppState,
    ) {
        match playlists.rename(playlist, name) {
            Ok(path) => {
                self.library
                    .send(LibraryCommand::MovePlaylist { playlist, path });
                state.playlists_version += 1;
            }
            Err(error) => {
                tracing::warn!(%playlist, "can't rename the playlist: {error}");
                state
                    .toasts
                    .error(format!("Couldn't rename the playlist: {error}"));
            }
        }
    }

    /// The intents that go to the library, or take tracks from it.
    fn library_intent(&mut self, intent: Intent, library: &dyn LibraryRead, state: &mut AppState) {
        match intent {
            Intent::Picked {
                purpose: PickerPurpose::AddSource,
                path,
            } => {
                self.library.send(LibraryCommand::AddSource {
                    spec: SourceSpec::Folder(path),
                    merge: false,
                });
            }
            Intent::RememberFilter(query) => {
                self.library.send(LibraryCommand::RememberFilter(query));
            }
            Intent::Rescan { source, full } => {
                let mode = if full {
                    ScanMode::Full
                } else {
                    ScanMode::Incremental
                };
                self.library.send(LibraryCommand::Rescan { source, mode });
            }
            Intent::CancelScan => self.library.send(LibraryCommand::Cancel),
            Intent::EditTags { tracks, edits } => {
                let edits = tracks
                    .into_iter()
                    .map(|track| TrackEdits::Track {
                        track,
                        edits: edits.clone(),
                    })
                    .collect();
                self.library.send(LibraryCommand::WriteTags(edits));
            }
            Intent::RenameArtist { artist, name } => {
                let rename = TrackEdits::Rename { artist, name };
                self.library.send(LibraryCommand::WriteTags(vec![rename]));
            }
            Intent::AddSource { path, merge } => self.library.send(LibraryCommand::AddSource {
                spec: SourceSpec::Folder(path),
                merge,
            }),
            Intent::RemoveSource(source) => {
                self.library.send(LibraryCommand::RemoveSource(source));
            }
            Intent::RenameSource(source, name) => {
                self.library
                    .send(LibraryCommand::RenameSource(source, name));
            }
            Intent::ReorderSources(order) => {
                self.library.send(LibraryCommand::ReorderSources(order));
            }
            Intent::Enqueue { tracks, at } => match self.enqueue(&tracks, at, library, state) {
                Ok(added) if added.is_empty() => {}
                Ok(added) => state.toasts.info(added_text(added.len(), at)),
                Err(error) => {
                    tracing::warn!("can't read the tracks to add: {error}");
                    state
                        .toasts
                        .error(format!("Couldn't read the tracks to add: {error}"));
                }
            },
            Intent::Play { tracks, at, from } => match self.enqueue(&tracks, at, library, state) {
                Ok(added) => {
                    let start = added
                        .iter()
                        .find(|(_, track)| from.is_some() && *track == from)
                        .or_else(|| added.first());
                    if let Some(&(entry, _)) = start {
                        self.play(entry, state);
                    }
                }
                Err(error) => {
                    tracing::warn!("can't read the tracks to play: {error}");
                    state
                        .toasts
                        .error(format!("Couldn't read the tracks to play: {error}"));
                }
            },
            // The screen opens the picker; the rest aren't library intents.
            _ => {}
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
            Transport::SeekTo(to) if loaded => {
                PlayerCommand::Seek(status.duration.map_or(to, |duration| to.min(duration)))
            }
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
            Transport::SetRepeat(repeat) => {
                state.ui.repeat = repeat;
                self.playback.refresh_next(&state.queue, state.ui.repeat);
                return;
            }
            Transport::SetVolume(volume) => PlayerCommand::SetVolume(volume.min(100)),
            // Nothing loaded: nothing to stop or seek.
            Transport::Stop
            | Transport::SeekForward
            | Transport::SeekBack
            | Transport::SeekForwardLarge
            | Transport::SeekBackLarge
            | Transport::SeekTo(_) => return,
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

/// *12 tracks*, or *1 track*.
fn tracks_text(count: usize) -> String {
    if count == 1 {
        "1 track".to_owned()
    } else {
        format!("{count} tracks")
    }
}

/// Saves `filter` over the filter playlist's `line` being edited: the editing ends, and the
/// Playlists view shows the line in its preview. When the line isn't what it was, nothing is
/// written and the editing goes on.
fn save_line(filter: &str, line: &LineEdit, playlists: &dyn Playlists, state: &mut AppState) {
    match playlists.replace_filter_line(line.playlist, line.line, &line.text, filter) {
        Ok(()) => {
            state.playlists_version += 1;
            state
                .toasts
                .info(format!("Saved line {} of {}", line.number, line.name));
            state
                .view_commands
                .push((ManagerMode::Library, ViewCommand::LineSaved));
            state.view_commands.push((
                ManagerMode::Playlists,
                ViewCommand::ShowLine {
                    playlist: line.playlist,
                    index: line.number - 1,
                },
            ));
            state.ui.mode = ManagerMode::Playlists;
        }
        Err(error) => {
            tracing::warn!(playlist = %line.playlist, "can't save the line: {error}");
            state.toasts.error(format!(
                "Couldn't save line {} of {}: {error}",
                line.number, line.name
            ));
        }
    }
}

/// Deletes `playlist`'s entry `index`, shown as `was`, saying what went: *Deleted 4 Tom Sawyer —
/// Rush from Road Trip Classics*. A filter's tells the Library, whose line being edited may
/// follow it.
fn delete_entry(
    playlist: PlaylistId,
    index: usize,
    was: &PreviewLine,
    playlists: &dyn Playlists,
    state: &mut AppState,
) {
    let name = playlist_name(playlist, playlists);
    let deleted = playlists.delete_entry(playlist, index, was);
    // Read again either way: the preview was out of date if it failed.
    state.playlists_version += 1;
    if let Err(error) = deleted {
        tracing::warn!(%playlist, "can't delete the entry: {error}");
        state
            .toasts
            .error(format!("Couldn't delete it from {name}: {error}"));
        return;
    }
    if let PreviewLine::Filter { line, .. } = was {
        state.view_commands.push((
            ManagerMode::Library,
            ViewCommand::LineDeleted {
                playlist,
                number: index + 1,
                line: *line,
            },
        ));
    }
    state.toasts.info(format!(
        "Deleted {} {} from {name} · u undo",
        index + 1,
        line_text(was)
    ));
}

/// Undoes `playlist`'s last line change, saying what came back (*Restored 4 Tom Sawyer — Rush ·
/// u undo* while there's more) and putting the preview's cursor on it.
fn undo_line_change(playlist: PlaylistId, playlists: &dyn Playlists, state: &mut AppState) {
    match playlists.undo_line_change(playlist) {
        Ok(Some(undone)) => {
            state.playlists_version += 1;
            let more = if undone.more { " · u undo" } else { "" };
            state.toasts.info(format!(
                "Restored {} {}{more}",
                undone.index + 1,
                line_text(&undone.line)
            ));
            state.view_commands.push((
                ManagerMode::Playlists,
                ViewCommand::ShowLine {
                    playlist,
                    index: undone.index,
                },
            ));
        }
        Ok(None) => state.toasts.info("Nothing to undo".to_owned()),
        Err(error) => {
            state.playlists_version += 1;
            tracing::warn!(%playlist, "can't undo the line change: {error}");
            state.toasts.error(match error {
                PlaylistError::HistoryGone(_) => error.to_string(),
                _ => format!("Couldn't undo: {error}"),
            });
        }
    }
}

/// A preview line as a toast names it: *Tom Sawyer — Rush*, or a filter.
fn line_text(line: &PreviewLine) -> String {
    match line {
        PreviewLine::Track(entry) => match &entry.artist {
            Some(artist) => format!("{} — {artist}", entry.title),
            None => entry.title.clone(),
        },
        PreviewLine::Filter { text, .. } => text.clone(),
    }
}

/// Writes `playlist`'s held changes, saying so when they couldn't be.
fn write_held(playlist: PlaylistId, playlists: &dyn Playlists, state: &mut AppState) {
    match playlists.write_held(playlist) {
        Ok(true) => state.playlists_version += 1,
        Ok(false) => {}
        Err(error) => {
            state.playlists_version += 1;
            held_failed(&error, state);
        }
    }
}

/// Says why held changes weren't written.
pub(super) fn held_failed(error: &PlaylistError, state: &mut AppState) {
    tracing::warn!("can't write a playlist's changes: {error}");
    let text = match error {
        PlaylistError::ChangedOnDisk { .. } => error.to_string(),
        _ => format!("Couldn't save the playlist's changes: {error}"),
    };
    state.toasts.error(text);
}

/// `playlist`'s name, as listed.
fn playlist_name(playlist: PlaylistId, playlists: &dyn PlaylistRead) -> String {
    playlists
        .list()
        .ok()
        .and_then(|list| list.into_iter().find(|info| info.id == playlist))
        .map_or_else(|| "the playlist".to_owned(), |info| info.name)
}

/// Says what loading `playlist` left out: each of a filter playlist's lines that doesn't parse,
/// as an error (*Seventies Rock: line 4 skipped: unknown field 'yeer'*), and that a filter
/// playlist matched nothing.
fn report_playlist(
    playlist: PlaylistId,
    enqueued: &Enqueued,
    playlists: &dyn PlaylistRead,
    state: &mut AppState,
) {
    if enqueued.skipped.is_empty() && !enqueued.added.is_empty() {
        return;
    }
    let info = playlists
        .list()
        .ok()
        .and_then(|list| list.into_iter().find(|info| info.id == playlist));
    let Some(info) = info.filter(|info| info.kind == PlaylistKind::Filter) else {
        return;
    };
    if enqueued.added.is_empty() {
        state
            .toasts
            .info(format!("{} matches no tracks", info.name));
    }
    for skipped in &enqueued.skipped {
        state.toasts.error(format!(
            "{}: line {} skipped: {}",
            info.name, skipped.number, skipped.error
        ));
    }
}

/// What adding `count` tracks `at` a place in the queue did, for its toast.
fn added_text(count: usize, at: Where) -> String {
    let tracks = tracks_text(count);
    match at {
        Where::End => format!("Added {tracks} to the queue"),
        Where::Start => format!("Added {tracks} to the start of the queue"),
        Where::Next => format!("Added {tracks} to play next"),
        Where::Replace => format!("Replaced the queue with {tracks}"),
    }
}

/// What saving `tracks` over `name`, or after its own if `append`, did, for its toast.
/// What saving a filter into `name` says, and whether it changed the file: appending a filter
/// `name` already has doesn't.
fn filter_saved_text(name: &str, append: bool, changed: bool) -> (String, bool) {
    let text = match (append, changed) {
        (true, true) => format!("Added the filter to {name}"),
        (true, false) => format!("{name} already has that filter"),
        (false, _) => format!("Saved the filter to {name}"),
    };
    (text, changed)
}

fn saved_text(tracks: &str, name: &str, append: bool) -> String {
    if append {
        format!("Added {tracks} to {name}")
    } else {
        format!("Saved {tracks} to {name}")
    }
}
