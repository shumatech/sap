// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! [`LibraryService`]: the thread that changes the library (DESIGN.md §4.3). Commands go in
//! through a [`LibraryHandle`]; what happens comes back as [`LibraryEvent`]s.
//!
//! The service thread carries out source commands on its own connection, and runs jobs (scans and
//! tag writes) one at a time on a job thread with another. Jobs are queued, so a source command
//! doesn't wait for a scan to finish: their transactions take turns (each waits up to the busy
//! timeout). A tag write never runs beside a scan, which could write back an older reading of a
//! file it just edited.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::SystemTime;

use sap_core::model::{Locator, PlaylistId, SourceId, SourceRow};
use sap_core::ports::{CancelToken, LibraryRead as _, SourceError, SourceProvider};

use crate::db::{DbError, LibraryDb, columns};
use crate::edit::{self, RereadReport, TagsProgress, TagsReport, TrackEdits};
use crate::playlists::playlist_files;
use crate::read::ReadConn;
use crate::scanner::{ScanError, ScanMode, ScanProgress, ScanReport, Scanner};
use crate::sources::{self, FOLDER_KIND, Placement, place_folder};

/// What to add as a source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceSpec {
    /// A local folder. A relative path is taken from the current directory.
    Folder(PathBuf),
}

/// What the service is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryCommand {
    /// Adds a source at the bottom of the priority order and scans it. A folder containing
    /// existing sources is refused unless `merge` is set, when they're merged into it (DESIGN.md
    /// §3.9).
    AddSource {
        /// The source.
        spec: SourceSpec,
        /// Whether to merge the sources it contains.
        merge: bool,
    },
    /// Removes a source and its tracks, cancelling its scan. Files are never touched.
    RemoveSource(SourceId),
    /// Renames a source; an empty name goes back to its location.
    RenameSource(SourceId, String),
    /// Puts the sources in this priority order; those left out follow in their current order.
    ReorderSources(Vec<SourceId>),
    /// Scans one source, or every source in priority order.
    Rescan {
        /// The source, or `None` for all.
        source: Option<SourceId>,
        /// Incremental or full.
        mode: ScanMode,
    },
    /// Remembers a filter the Library used (`filter_history`). Not a library change: no
    /// [`LibraryEvent::Changed`] follows.
    RememberFilter(String),
    /// Lists the playlist file at this path, wherever it is, or every playlist file in this
    /// folder and its subfolders, skipping those already listed (DESIGN.md §3.8).
    /// [`LibraryEvent::PlaylistsAdded`] says what was found.
    AddPlaylists(PathBuf),
    /// A playlist's file was renamed: its row follows it.
    MovePlaylist {
        /// The playlist.
        playlist: PlaylistId,
        /// Its file's new path.
        path: PathBuf,
    },
    /// Takes a playlist off the list. Its file stays.
    RemovePlaylist(PlaylistId),
    /// Writes tag edits to their files and updates the library (DESIGN.md §4.11), after the
    /// jobs queued before it. [`LibraryEvent::TagsProgress`] and [`LibraryEvent::TagsWritten`]
    /// say how it goes.
    WriteTags(Vec<TrackEdits>),
    /// Reads these files again, after a track or album command may have changed them (DESIGN.md
    /// §3.6b), and updates the library as a tag write does, their art to be found again; after
    /// the jobs queued before it. [`LibraryEvent::Reread`] says how it went.
    Reread(Vec<Locator>),
    /// Cancels the running scan and those queued, but not a tag write or a reread. [`LibraryHandle::cancel`]
    /// also stops the running scan at once rather than when the command is reached.
    Cancel,
}

/// Why a source wasn't added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddRefusal {
    /// The path isn't a directory that can be reached.
    NotADirectory,
    /// It's already a source.
    AlreadyAdded(SourceId),
    /// It's inside a source that already covers it.
    Inside {
        /// The source covering it.
        source: SourceId,
        /// That source's location, for the message.
        location: String,
    },
    /// It contains these sources: send the command again with `merge` to merge them into it.
    WouldMerge(Vec<SourceId>),
}

impl fmt::Display for AddRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotADirectory => f.write_str("it isn't a folder"),
            Self::AlreadyAdded(_) => f.write_str("it's already a source"),
            Self::Inside { location, .. } => write!(f, "it's already covered by {location}"),
            Self::WouldMerge(sources) => write!(
                f,
                "it contains {} existing source{}, which would be merged into it",
                sources.len(),
                if sources.len() == 1 { "" } else { "s" }
            ),
        }
    }
}

/// What the service did. Scan events come from the scan thread, so they can interleave with
/// those of source commands.
#[derive(Debug)]
pub enum LibraryEvent {
    /// A source was added (its scan is queued), with the sources merged into it.
    SourceAdded {
        /// The new source.
        source: SourceId,
        /// The sources merged into it, now removed.
        merged: Vec<SourceId>,
    },
    /// A source wasn't added.
    AddRefused {
        /// The path asked for.
        path: PathBuf,
        /// Why.
        reason: AddRefusal,
    },
    /// A source was removed.
    SourceRemoved(SourceId),
    /// A scan started.
    ScanStarted {
        /// The source.
        source: SourceId,
        /// Incremental or full.
        mode: ScanMode,
    },
    /// How a scan is going.
    ScanProgress {
        /// The source.
        source: SourceId,
        /// The counts.
        progress: ScanProgress,
    },
    /// A scan ended. A cancelled or failed scan keeps what it wrote.
    ScanFinished {
        /// The source.
        source: SourceId,
        /// What it did, or why it stopped.
        result: Result<ScanReport, ScanError>,
    },
    /// How a tag write is going.
    TagsProgress(TagsProgress),
    /// A tag write ended: what was written, and what wasn't and why. A
    /// [`LibraryEvent::Changed`] follows when anything was.
    TagsWritten(TagsReport),
    /// Files were read again: how many, and which weren't and why. A [`LibraryEvent::Changed`]
    /// follows when any were.
    Reread(RereadReport),
    /// The library changed: views query it again.
    Changed,
    /// The playlists found at `from` are listed, after the [`LibraryEvent::Changed`] that lists
    /// them.
    PlaylistsAdded {
        /// The file or folder asked for.
        from: PathBuf,
        /// The playlists found there, in natural order by path.
        playlists: Vec<PlaylistId>,
        /// How many weren't listed before.
        new: usize,
    },
    /// A command couldn't be carried out.
    Failed {
        /// What went wrong.
        error: String,
    },
}

/// Receives the service's events, on the service and scan threads.
pub type EventSink = Arc<dyn Fn(LibraryEvent) + Send + Sync>;

/// Makes the provider for a source's kind and location: [`sources::provider`], or a fake in
/// tests.
pub type ProviderFactory = Arc<dyn Fn(&str, &str) -> Option<Box<dyn SourceProvider>> + Send + Sync>;

/// How the service scans.
#[derive(Clone)]
pub struct ServiceOptions {
    /// The scanner.
    pub scanner: Scanner,
    /// Where providers come from.
    pub providers: ProviderFactory,
}

impl Default for ServiceOptions {
    fn default() -> Self {
        Self {
            scanner: Scanner::new(),
            providers: Arc::new(sources::provider),
        }
    }
}

impl fmt::Debug for ServiceOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServiceOptions")
            .field("scanner", &self.scanner)
            .finish_non_exhaustive()
    }
}

/// What the service thread receives.
enum Message {
    Command(LibraryCommand),
    /// The job with this number ended.
    JobDone(u64),
    Shutdown,
}

/// Why the service didn't start.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    /// The library can't be opened.
    #[error(transparent)]
    Db(#[from] DbError),
    /// The thread can't be started.
    #[error("can't start the library service: {0}")]
    Thread(#[source] io::Error),
}

/// The service has stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the library service has stopped")]
pub struct Stopped;

/// Sends commands to the [`LibraryService`]. Cheap to clone.
#[derive(Debug, Clone)]
pub struct LibraryHandle {
    sender: Sender<Message>,
    /// The running scan's token, so cancelling doesn't wait behind queued commands.
    running: Arc<Mutex<Option<CancelToken>>>,
}

impl LibraryHandle {
    /// Sends a command.
    ///
    /// # Errors
    ///
    /// The service has stopped.
    pub fn send(&self, command: LibraryCommand) -> Result<(), Stopped> {
        self.sender
            .send(Message::Command(command))
            .map_err(|_| Stopped)
    }

    /// Cancels the running scan now, and the queued ones when the command is reached.
    ///
    /// # Errors
    ///
    /// The service has stopped.
    pub fn cancel(&self) -> Result<(), Stopped> {
        if let Some(token) = &*self.running.lock().unwrap_or_else(PoisonError::into_inner) {
            token.cancel();
        }
        self.send(LibraryCommand::Cancel)
    }
}

/// The library service thread. Dropping it cancels the running scan and waits for the thread.
#[derive(Debug)]
pub struct LibraryService {
    handle: LibraryHandle,
    thread: Option<JoinHandle<()>>,
}

impl LibraryService {
    /// Starts the service on the library at `db`, sending events to `sink`. Sources still
    /// marked `scanning`, by a sap that was killed mid-scan, are reset to `ok`.
    ///
    /// # Errors
    ///
    /// The library can't be opened, or the thread can't be started.
    pub fn spawn(db: &Path, sink: EventSink) -> Result<Self, StartError> {
        Self::spawn_with(db, ServiceOptions::default(), sink)
    }

    /// [`LibraryService::spawn`] with other scanning options.
    ///
    /// # Errors
    ///
    /// The library can't be opened, or the thread can't be started.
    pub fn spawn_with(
        db: &Path,
        options: ServiceOptions,
        sink: EventSink,
    ) -> Result<Self, StartError> {
        let mut conn = LibraryDb::open(db)?;
        let write = conn.write()?;
        let reset = write.reset_interrupted_scans()?;
        write.commit()?;
        if reset > 0 {
            tracing::info!(sources = reset, "reset sources whose scan was interrupted");
        }
        let reader = ReadConn::open(db, Vec::new())?;
        let (sender, receiver) = mpsc::channel();
        let handle = LibraryHandle {
            sender: sender.clone(),
            running: Arc::new(Mutex::new(None)),
        };
        let worker = Worker {
            conn,
            reader,
            path: db.to_owned(),
            options,
            sink,
            sender,
            running_token: Arc::clone(&handle.running),
            queue: VecDeque::new(),
            running: None,
            jobs: 0,
        };
        let thread = thread::Builder::new()
            .name("sap-library".to_owned())
            .spawn(move || worker.run(&receiver))
            .map_err(StartError::Thread)?;
        Ok(Self {
            handle,
            thread: Some(thread),
        })
    }

    /// A handle for sending commands.
    #[must_use]
    pub fn handle(&self) -> LibraryHandle {
        self.handle.clone()
    }
}

impl Drop for LibraryService {
    fn drop(&mut self) {
        if let Some(token) = &*self
            .handle
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
        {
            token.cancel();
        }
        let _ = self.handle.sender.send(Message::Shutdown);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("the library service panicked");
        }
    }
}

/// What the job thread does next.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Job {
    /// Scan a source.
    Scan(SourceId, ScanMode),
    /// Write tag edits, or read files again.
    Tags(TagWork),
}

/// What a tag job does.
#[derive(Debug, Clone, PartialEq, Eq)]
enum TagWork {
    /// Writes edits.
    Write(Vec<TrackEdits>),
    /// Reads files again.
    Reread(Vec<Locator>),
}

/// A job in progress.
struct Running {
    number: u64,
    /// The source a scan is of; `None` for a tag write.
    source: Option<SourceId>,
    cancel: CancelToken,
    thread: JoinHandle<()>,
}

/// The service thread's state.
struct Worker {
    conn: LibraryDb,
    reader: ReadConn,
    path: PathBuf,
    options: ServiceOptions,
    sink: EventSink,
    /// For job threads to say they're done.
    sender: Sender<Message>,
    /// The running scan's token: a tag write's isn't here, so cancelling doesn't stop it.
    running_token: Arc<Mutex<Option<CancelToken>>>,
    queue: VecDeque<Job>,
    running: Option<Running>,
    /// Jobs started, which numbers them.
    jobs: u64,
}

impl Worker {
    fn run(mut self, receiver: &Receiver<Message>) {
        while let Ok(message) = receiver.recv() {
            match message {
                Message::Command(command) => self.command(command),
                Message::JobDone(number) => {
                    if self
                        .running
                        .as_ref()
                        .is_some_and(|job| job.number == number)
                    {
                        self.finish_job();
                    }
                }
                Message::Shutdown => break,
            }
            self.start_next_job();
        }
        self.queue.clear();
        if let Some(job) = &self.running {
            job.cancel.cancel();
            self.finish_job();
        }
    }

    fn emit(&self, event: LibraryEvent) {
        (self.sink)(event);
    }

    fn fail(&self, what: &str, error: &dyn fmt::Display) {
        tracing::warn!(%error, "can't {what}");
        self.emit(LibraryEvent::Failed {
            error: format!("can't {what}: {error}"),
        });
    }

    fn command(&mut self, command: LibraryCommand) {
        match command {
            LibraryCommand::AddSource {
                spec: SourceSpec::Folder(path),
                merge,
            } => {
                if let Err(error) = self.add_folder(&path, merge) {
                    self.fail("add the source", &error);
                }
            }
            LibraryCommand::RemoveSource(source) => {
                self.drop_scans(source);
                match self.change(|write| write.remove_source(source)) {
                    Ok(()) => {
                        self.emit(LibraryEvent::SourceRemoved(source));
                        self.emit(LibraryEvent::Changed);
                    }
                    Err(error) => self.fail("remove the source", &error),
                }
            }
            LibraryCommand::RenameSource(source, name) => {
                match self.change(|write| write.rename_source(source, &name)) {
                    Ok(()) => self.emit(LibraryEvent::Changed),
                    Err(error) => self.fail("rename the source", &error),
                }
            }
            LibraryCommand::ReorderSources(order) => {
                match self.change(|write| write.reorder_sources(&order)) {
                    Ok(()) => self.emit(LibraryEvent::Changed),
                    Err(error) => self.fail("reorder the sources", &error),
                }
            }
            LibraryCommand::Rescan {
                source: Some(source),
                mode,
            } => self.queue_scan(source, mode),
            LibraryCommand::Rescan { source: None, mode } => match self.sources() {
                Ok(sources) => {
                    for source in sources {
                        self.queue_scan(source.id, mode);
                    }
                }
                Err(error) => self.fail("list the sources", &error),
            },
            LibraryCommand::RememberFilter(query) => {
                if let Err(error) =
                    self.change(|write| write.remember_filter(&query, SystemTime::now()))
                {
                    self.fail("remember the filter", &error);
                }
            }
            LibraryCommand::AddPlaylists(path) => self.add_playlists(path),
            LibraryCommand::MovePlaylist { playlist, path } => {
                match self.change(|write| write.move_playlist_file(playlist, &path)) {
                    Ok(()) => self.emit(LibraryEvent::Changed),
                    Err(error) => self.fail("follow the renamed playlist", &error),
                }
            }
            LibraryCommand::RemovePlaylist(playlist) => {
                match self.change(|write| write.remove_playlist(playlist)) {
                    Ok(()) => self.emit(LibraryEvent::Changed),
                    Err(error) => self.fail("remove the playlist", &error),
                }
            }
            LibraryCommand::WriteTags(edits) => {
                if !edits.is_empty() {
                    self.queue.push_back(Job::Tags(TagWork::Write(edits)));
                }
            }
            LibraryCommand::Reread(locators) => {
                if !locators.is_empty() {
                    self.queue.push_back(Job::Tags(TagWork::Reread(locators)));
                }
            }
            LibraryCommand::Cancel => {
                self.queue.retain(|job| matches!(job, Job::Tags(_)));
                if let Some(job) = &self.running
                    && job.source.is_some()
                {
                    job.cancel.cancel();
                }
            }
        }
    }

    /// Runs `change` in a transaction and commits it.
    fn change(
        &mut self,
        change: impl FnOnce(&crate::WriteConn<'_>) -> Result<(), DbError>,
    ) -> Result<(), DbError> {
        let write = self.conn.write()?;
        change(&write)?;
        write.commit()
    }

    /// Lists the playlist file at `path`, or those under the folder at `path`.
    fn add_playlists(&mut self, path: PathBuf) {
        let files = if path.is_dir() {
            playlist_files(&path)
        } else {
            vec![path.clone()]
        };
        let now = SystemTime::now();
        let mut added = Vec::with_capacity(files.len());
        let add = |write: &crate::WriteConn<'_>| {
            for file in &files {
                added.push(write.add_playlist_file(file, now)?);
            }
            Ok(())
        };
        if let Err(error) = self.change(add) {
            self.fail("add the playlists", &error);
            return;
        }
        let new = added.iter().filter(|(_, new)| *new).count();
        if new > 0 {
            self.emit(LibraryEvent::Changed);
        }
        self.emit(LibraryEvent::PlaylistsAdded {
            from: path,
            playlists: added.into_iter().map(|(id, _)| id).collect(),
            new,
        });
    }

    fn sources(&self) -> Result<Vec<SourceRow>, sap_core::ports::LibraryError> {
        self.reader.sources()
    }

    /// Adds a folder source (DESIGN.md §3.9), merging the sources it contains when allowed.
    fn add_folder(&mut self, path: &Path, merge: bool) -> Result<(), AddError> {
        let path = clean(&std::path::absolute(path).map_err(AddError::Io)?);
        let refuse = |reason| LibraryEvent::AddRefused {
            path: path.clone(),
            reason,
        };
        if !path.is_dir() {
            self.emit(refuse(AddRefusal::NotADirectory));
            return Ok(());
        }
        let location = columns::path_text(&path)?.to_owned();
        let sources = self
            .sources()
            .map_err(|error| AddError::Read(error.to_string()))?;
        let merged = match place_folder(&path, &sources) {
            Placement::New => Vec::new(),
            Placement::Same(source) => {
                self.emit(refuse(AddRefusal::AlreadyAdded(source)));
                return Ok(());
            }
            Placement::Inside { source, location } => {
                self.emit(refuse(AddRefusal::Inside { source, location }));
                return Ok(());
            }
            Placement::Contains(contained) if !merge => {
                self.emit(refuse(AddRefusal::WouldMerge(contained)));
                return Ok(());
            }
            Placement::Contains(contained) => contained,
        };
        for &source in &merged {
            self.drop_scans(source);
        }
        let write = self.conn.write()?;
        let source = write.add_source(FOLDER_KIND, &location, &location, SystemTime::now())?;
        if !merged.is_empty() {
            write.merge_sources(source, &merged)?;
        }
        write.commit()?;
        tracing::info!(%location, merged = merged.len(), "added a source");
        let changed = !merged.is_empty();
        self.emit(LibraryEvent::SourceAdded { source, merged });
        if changed {
            self.emit(LibraryEvent::Changed);
        }
        self.queue_scan(source, ScanMode::Incremental);
        Ok(())
    }

    /// Queues a scan, unless the same one is already queued.
    fn queue_scan(&mut self, source: SourceId, mode: ScanMode) {
        let job = Job::Scan(source, mode);
        if !self.queue.contains(&job) {
            self.queue.push_back(job);
        }
    }

    /// Unqueues `source`'s scans, and cancels and waits for its running one.
    fn drop_scans(&mut self, source: SourceId) {
        self.queue
            .retain(|job| !matches!(job, Job::Scan(queued, _) if *queued == source));
        if let Some(job) = &self.running
            && job.source == Some(source)
        {
            job.cancel.cancel();
            self.finish_job();
        }
    }

    /// Waits for the running job's thread.
    fn finish_job(&mut self) {
        *self
            .running_token
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
        if let Some(job) = self.running.take()
            && job.thread.join().is_err()
        {
            tracing::error!("a library job panicked");
        }
    }

    /// Starts the next queued job if none is running.
    fn start_next_job(&mut self) {
        if self.running.is_some() {
            return;
        }
        match self.queue.pop_front() {
            None => {}
            Some(Job::Scan(source, mode)) => self.start_scan(source, mode),
            Some(Job::Tags(work)) => self.start_tags(work),
        }
    }

    /// Starts a tag write or a reread on the job thread.
    fn start_tags(&mut self, work: TagWork) {
        let sources = match self.sources() {
            Ok(sources) => sources,
            Err(error) => {
                self.fail("list the sources", &error);
                return self.start_next_job();
            }
        };
        let write = WriteJob {
            path: self.path.clone(),
            work,
            sources: sources
                .into_iter()
                .map(|row| (row.id, (row.kind, row.location)))
                .collect(),
            providers: Arc::clone(&self.options.providers),
            sink: Arc::clone(&self.sink),
        };
        let cancel = CancelToken::new();
        let token = cancel.clone();
        self.spawn_job(None, cancel, "sap-tags", move || write.run(&token));
    }

    /// Runs `job` on a job thread, which says when it's done.
    fn spawn_job(
        &mut self,
        source: Option<SourceId>,
        cancel: CancelToken,
        name: &str,
        job: impl FnOnce() + Send + 'static,
    ) {
        self.jobs += 1;
        let number = self.jobs;
        let sender = self.sender.clone();
        let spawned = thread::Builder::new().name(name.to_owned()).spawn(move || {
            job();
            let _ = sender.send(Message::JobDone(number));
        });
        match spawned {
            Ok(thread) => {
                self.running = Some(Running {
                    number,
                    source,
                    cancel,
                    thread,
                });
            }
            Err(error) => self.fail("start a library job", &error),
        }
    }

    /// Starts a scan on the job thread.
    fn start_scan(&mut self, source: SourceId, mode: ScanMode) {
        let row = match self.sources() {
            Ok(sources) => sources.into_iter().find(|row| row.id == source),
            Err(error) => {
                self.fail("list the sources", &error);
                return;
            }
        };
        let Some(row) = row else {
            // Removed since it was queued.
            return self.start_next_job();
        };
        let cancel = CancelToken::new();
        *self
            .running_token
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(cancel.clone());
        self.emit(LibraryEvent::ScanStarted { source, mode });
        let scan = Scan {
            path: self.path.clone(),
            source,
            kind: row.kind,
            location: row.location,
            mode,
            cancel: cancel.clone(),
            options: self.options.clone(),
            sink: Arc::clone(&self.sink),
        };
        self.spawn_job(Some(source), cancel, "sap-scan", move || scan.run());
    }
}

/// `path` with `.` and `..` resolved by name, as the user wrote it: symlinks are kept, so a
/// source added as `~/Music` is shown as that even when it's a link.
fn clean(path: &Path) -> PathBuf {
    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                clean.pop();
            }
            other => clean.push(other),
        }
    }
    clean
}

/// Why adding a source failed.
#[derive(Debug, thiserror::Error)]
enum AddError {
    #[error(transparent)]
    Io(io::Error),
    #[error(transparent)]
    Db(#[from] DbError),
    #[error("{0}")]
    Read(String),
}

/// One tag write or reread, on the job thread with its own connection.
struct WriteJob {
    path: PathBuf,
    work: TagWork,
    /// Each source's kind and location, for its provider.
    sources: HashMap<SourceId, (String, String)>,
    providers: ProviderFactory,
    sink: EventSink,
}

impl WriteJob {
    fn run(self, cancel: &CancelToken) {
        match &self.work {
            TagWork::Write(edits) => self.write(edits, cancel),
            TagWork::Reread(locators) => self.reread(locators, cancel),
        }
    }

    /// The provider for `source`.
    fn provider(&self, source: SourceId) -> Option<Box<dyn SourceProvider>> {
        let (kind, location) = self.sources.get(&source)?;
        (self.providers)(kind, location)
    }

    fn reread(&self, locators: &[Locator], cancel: &CancelToken) {
        let readable = |source: SourceId| self.provider(source);
        let result = LibraryDb::open(&self.path)
            .and_then(|mut db| edit::reread(&mut db, locators, &readable, cancel));
        match result {
            Ok(report) => {
                let read = report.read > 0;
                (self.sink)(LibraryEvent::Reread(report));
                if read {
                    (self.sink)(LibraryEvent::Changed);
                }
            }
            Err(error) => {
                tracing::warn!(%error, "couldn't read the files again");
                (self.sink)(LibraryEvent::Failed {
                    error: format!("can't read the files again: {error}"),
                });
            }
        }
    }

    fn write(&self, edits: &[TrackEdits], cancel: &CancelToken) {
        let writable = |source: SourceId| {
            let provider = self.provider(source)?;
            provider
                .info()
                .capabilities
                .can_write_tags
                .then_some(provider)
        };
        let mut progress = |progress| (self.sink)(LibraryEvent::TagsProgress(progress));
        let result = LibraryDb::open(&self.path)
            .and_then(|mut db| edit::write_tags(&mut db, edits, &writable, cancel, &mut progress));
        match result {
            Ok(report) => {
                let written = report.written > 0;
                (self.sink)(LibraryEvent::TagsWritten(report));
                if written {
                    (self.sink)(LibraryEvent::Changed);
                }
            }
            Err(error) => {
                tracing::warn!(%error, "couldn't write the tags");
                (self.sink)(LibraryEvent::Failed {
                    error: format!("can't write the tags: {error}"),
                });
            }
        }
    }
}

/// One scan, on its own thread and connection.
struct Scan {
    path: PathBuf,
    source: SourceId,
    kind: String,
    location: String,
    mode: ScanMode,
    cancel: CancelToken,
    options: ServiceOptions,
    sink: EventSink,
}

impl Scan {
    fn run(self) {
        let source = self.source;
        let result = self.scan();
        if let Err(error) = &result {
            tracing::warn!(location = %self.location, %error, "scan stopped");
        }
        (self.sink)(LibraryEvent::ScanFinished { source, result });
        // A scan that stopped early keeps what it wrote.
        (self.sink)(LibraryEvent::Changed);
    }

    fn scan(&self) -> Result<ScanReport, ScanError> {
        let Some(provider) = (self.options.providers)(&self.kind, &self.location) else {
            return Err(ScanError::Source(SourceError::Unavailable {
                location: self.location.clone(),
                source: io::Error::new(
                    io::ErrorKind::Unsupported,
                    format!("this sap can't read {} sources", self.kind),
                ),
            }));
        };
        let mut db = LibraryDb::open(&self.path)?;
        let source = self.source;
        self.options.scanner.scan(
            &mut db,
            source,
            provider.as_ref(),
            self.mode,
            &self.cancel,
            &mut |progress| {
                (self.sink)(LibraryEvent::ScanProgress {
                    source,
                    progress: *progress,
                });
            },
        )
    }
}

#[cfg(test)]
mod tests;
