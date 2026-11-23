// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! MPRIS (DESIGN.md §3.18): sap on the session bus as `org.mpris.MediaPlayer2.sap`, or
//! `…sap.instance<pid>` when another sap has that name, for desktop widgets, `playerctl` and
//! the media keys.
//!
//! The `sap-mpris` thread owns the server. It waits on a channel for what to signal, so it does
//! nothing until there's something to send, and zbus serves controllers' calls in between. The
//! properties are read from state the UI thread shares with it ([`Shared`]); the position is an
//! atomic, stored after every update. A controller's call becomes an [`AppEvent::Media`] on the
//! app's channel. Without a session bus sap runs without media controls, saying why in the log.

#[cfg(test)]
mod tests;

use std::fmt::Write as _;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use mpris_server::zbus::{self, fdo};
use mpris_server::{
    LoopStatus, Metadata, PlaybackRate, PlaybackStatus, PlayerInterface, Property, RootInterface,
    Server, Signal, Time, TrackId, Volume,
};
use sap_core::model::{ArtKey, Locator};
use sap_core::ports::ArtProvider;
use sap_core::queue::{EntryId, RepeatMode};

use super::{MediaControls, MediaEvent, MediaState, MediaStatus, MediaTrack};
use crate::app::AppEvent;

/// The bus name's suffix: `org.mpris.MediaPlayer2.sap`.
const NAME: &str = "sap";

/// The track id when there's no track (the MPRIS spec's).
const NO_TRACK: &str = "/org/mpris/MediaPlayer2/TrackList/NoTrack";

/// What the thread sends.
#[derive(Debug)]
enum Command {
    /// The properties that changed from what was shown.
    Publish(MediaState),
    /// `Seeked`.
    Seeked(Duration),
}

/// What the UI thread tells the server, for controllers' reads.
#[derive(Debug, Default)]
struct Shared {
    state: Mutex<MediaState>,
    /// The position, in microseconds.
    position: AtomicU64,
    /// The cover's URL, and the entry it's for: the thread looks it up when the track changes.
    art: Mutex<Option<(EntryId, String)>>,
}

impl Shared {
    fn state(&self) -> MediaState {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The metadata for the state now, with its cover once it's been looked up.
    fn metadata(&self) -> Metadata {
        let state = self.state();
        let art = self.art.lock().unwrap_or_else(PoisonError::into_inner);
        let url = art
            .as_ref()
            .filter(|(entry, _)| state.track.as_ref().map(|track| track.entry) == Some(*entry))
            .map(|(_, url)| url.as_str());
        metadata(&state, url)
    }
}

/// sap's media controls over MPRIS.
#[derive(Debug)]
pub struct MprisControls {
    commands: Sender<Command>,
    shared: Arc<Shared>,
}

impl MprisControls {
    /// Starts the server on its own thread, sending controllers' calls to `events` and finding
    /// covers with `art`. It goes on without one if there's no session bus.
    #[must_use]
    pub fn start(events: Sender<AppEvent>, art: Arc<dyn ArtProvider>) -> Self {
        let (commands, receiver) = mpsc::channel();
        let shared = Arc::new(Shared::default());
        let sap = Sap {
            events,
            shared: Arc::clone(&shared),
        };
        let spawned = thread::Builder::new()
            .name("sap-mpris".into())
            .spawn(move || serve(&sap, art.as_ref(), &receiver));
        if let Err(error) = spawned {
            tracing::warn!(%error, "can't start the media controls");
        }
        Self { commands, shared }
    }
}

impl MediaControls for MprisControls {
    fn publish(&mut self, state: &MediaState) {
        state.clone_into(
            &mut self
                .shared
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        // Gone only if the thread stopped, which it logged.
        let _ = self.commands.send(Command::Publish(state.clone()));
    }

    fn position(&mut self, position: Duration) {
        let micros = u64::try_from(position.as_micros()).unwrap_or(u64::MAX);
        self.shared.position.store(micros, Ordering::Relaxed);
    }

    fn seeked(&mut self, position: Duration) {
        let _ = self.commands.send(Command::Seeked(position));
    }
}

/// The thread: connects, then signals what it's sent until the controls are dropped. A new
/// track's cover is looked up here, off the UI thread.
fn serve(sap: &Sap, art: &dyn ArtProvider, commands: &Receiver<Command>) {
    let Some(server) = zbus::block_on(connect(sap)) else {
        return;
    };
    let mut shown = MediaState::default();
    for command in commands {
        let sent = match command {
            Command::Publish(state) => {
                if let Some(track) = &state.track
                    && shown.track.as_ref().map(|shown| shown.entry) != Some(track.entry)
                {
                    let url = cover_url(art, track).map(|url| (track.entry, url));
                    *sap.shared
                        .art
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner) = url;
                }
                let changed = changes(&shown, &state, &sap.shared.metadata());
                shown = state;
                if changed.is_empty() {
                    Ok(())
                } else {
                    zbus::block_on(server.properties_changed(changed))
                }
            }
            Command::Seeked(position) => zbus::block_on(server.emit(Signal::Seeked {
                position: time(position),
            })),
        };
        if let Err(error) = sent {
            tracing::debug!(%error, "couldn't signal the media controls");
        }
    }
}

/// The server, under sap's name or, when another sap has it, one for this process.
///
/// zbus asks for a name allowing it to be taken over and taking it over, so a second sap would
/// take the first one's name rather than be refused it: it asks the bus whether the name is
/// taken first. Two saps starting at the same moment could still both try for it.
async fn connect(sap: &Sap) -> Option<Server<Sap>> {
    let instance = format!("{NAME}.instance{}", std::process::id());
    let taken = match name_taken(&format!("org.mpris.MediaPlayer2.{NAME}")).await {
        Ok(taken) => taken,
        Err(error) => {
            tracing::warn!(%error, "no media controls: can't reach the session bus");
            return None;
        }
    };
    let name = if taken { instance.as_str() } else { NAME };
    match Server::new(name, sap.clone()).await {
        Ok(server) => {
            tracing::info!("media controls on the session bus as org.mpris.MediaPlayer2.{name}");
            Some(server)
        }
        Err(error) => {
            tracing::warn!(%error, "no media controls: can't take a name on the session bus");
            None
        }
    }
}

/// Whether `name` has an owner on the session bus.
async fn name_taken(name: &str) -> zbus::Result<bool> {
    let connection = zbus::Connection::session().await?;
    let bus = fdo::DBusProxy::new(&connection).await?;
    let name = zbus::names::BusName::try_from(name)?;
    Ok(bus.name_has_owner(name).await?)
}

/// The properties that differ between what was shown and `state`, whose metadata is `metadata`.
fn changes(shown: &MediaState, state: &MediaState, metadata: &Metadata) -> Vec<Property> {
    let mut changed = Vec::new();
    if shown.status != state.status {
        changed.push(Property::PlaybackStatus(playback_status(state.status)));
        changed.push(Property::CanPause(can_pause(state)));
    }
    if shown.track != state.track {
        changed.push(Property::Metadata(metadata.clone()));
    }
    if shown.volume != state.volume {
        changed.push(Property::Volume(volume(state.volume)));
    }
    if shown.repeat != state.repeat {
        changed.push(Property::LoopStatus(loop_status(state.repeat)));
    }
    if shown.can_play != state.can_play {
        changed.push(Property::CanPlay(state.can_play));
        changed.push(Property::CanGoNext(state.can_play));
        changed.push(Property::CanGoPrevious(state.can_play));
    }
    if shown.can_seek != state.can_seek {
        changed.push(Property::CanSeek(state.can_seek));
    }
    changed
}

const fn playback_status(status: MediaStatus) -> PlaybackStatus {
    match status {
        MediaStatus::Stopped => PlaybackStatus::Stopped,
        MediaStatus::Playing => PlaybackStatus::Playing,
        MediaStatus::Paused => PlaybackStatus::Paused,
    }
}

const fn loop_status(repeat: RepeatMode) -> LoopStatus {
    match repeat {
        RepeatMode::Off => LoopStatus::None,
        RepeatMode::All => LoopStatus::Playlist,
        RepeatMode::One => LoopStatus::Track,
    }
}

const fn repeat_mode(status: LoopStatus) -> RepeatMode {
    match status {
        LoopStatus::None => RepeatMode::Off,
        LoopStatus::Playlist => RepeatMode::All,
        LoopStatus::Track => RepeatMode::One,
    }
}

fn can_pause(state: &MediaState) -> bool {
    state.status != MediaStatus::Stopped
}

fn volume(percent: u8) -> Volume {
    f64::from(percent) / 100.0
}

/// MPRIS's 0–1 (or more) as 0–100 %.
fn percent(volume: Volume) -> u8 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0–100 first"
    )]
    let percent = (volume.clamp(0.0, 1.0) * 100.0).round() as u8;
    percent
}

fn time(duration: Duration) -> Time {
    Time::from_micros(i64::try_from(duration.as_micros()).unwrap_or(i64::MAX))
}

/// An entry's track id: `/org/sap/track/<n>`.
fn track_id(entry: EntryId) -> String {
    format!("/org/sap/track/{}", entry.get())
}

/// The cover of `track` as a `file://` URL, if it has one.
fn cover_url(art: &dyn ArtProvider, track: &MediaTrack) -> Option<String> {
    let key = ArtKey::File(Locator::File(track.file.clone()?));
    match art.file(&key) {
        Ok(file) => file.as_deref().map(file_url),
        Err(error) => {
            tracing::debug!(%error, "no cover for the media controls");
            None
        }
    }
}

/// The track's metadata with its cover at `art_url`, or just the no-track id.
fn metadata(state: &MediaState, art_url: Option<&str>) -> Metadata {
    let mut metadata = Metadata::new();
    let Some(track) = &state.track else {
        metadata.set_trackid(TrackId::try_from(NO_TRACK).ok());
        return metadata;
    };
    metadata.set_trackid(TrackId::try_from(track_id(track.entry)).ok());
    metadata.set_title(Some(track.title.clone()));
    if !track.artists.is_empty() {
        metadata.set_artist(Some(track.artists.clone()));
    }
    metadata.set_album(track.album.clone());
    metadata.set_album_artist(track.album_artist.clone().map(|artist| [artist]));
    metadata.set_track_number(track.track_no.and_then(|number| i32::try_from(number).ok()));
    metadata.set_disc_number(track.disc_no.and_then(|number| i32::try_from(number).ok()));
    metadata.set_genre((!track.genres.is_empty()).then(|| track.genres.clone()));
    metadata.set_length(track.length.map(time));
    metadata.set_url(track.file.as_deref().map(file_url));
    metadata.set_art_url(art_url);
    metadata
}

/// `path` as a `file://` URL, with what a URL can't hold percent-encoded.
fn file_url(path: &Path) -> String {
    let mut url = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            url.push(char::from(byte));
        } else {
            let _ = write!(url, "%{byte:02X}");
        }
    }
    url
}

/// What controllers call: sap's side of the two interfaces.
#[derive(Debug, Clone)]
struct Sap {
    events: Sender<AppEvent>,
    shared: Arc<Shared>,
}

impl Sap {
    fn send(&self, event: MediaEvent) -> fdo::Result<()> {
        self.events
            .send(AppEvent::Media(event))
            .map_err(|_| fdo::Error::Failed("sap is exiting".to_owned()))
    }
}

#[expect(
    clippy::unused_async_trait_impl,
    reason = "the interfaces are async; sap answers at once"
)]
impl RootInterface for Sap {
    async fn raise(&self) -> fdo::Result<()> {
        self.send(MediaEvent::Raise)
    }

    async fn quit(&self) -> fdo::Result<()> {
        self.send(MediaEvent::Quit)
    }

    async fn can_quit(&self) -> fdo::Result<bool> {
        Ok(true)
    }

    async fn fullscreen(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn set_fullscreen(&self, _fullscreen: bool) -> zbus::Result<()> {
        Ok(())
    }

    async fn can_set_fullscreen(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn can_raise(&self) -> fdo::Result<bool> {
        Ok(true)
    }

    async fn has_track_list(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn identity(&self) -> fdo::Result<String> {
        Ok("sap".to_owned())
    }

    async fn desktop_entry(&self) -> fdo::Result<String> {
        Ok("sap".to_owned())
    }

    async fn supported_uri_schemes(&self) -> fdo::Result<Vec<String>> {
        Ok(Vec::new())
    }

    async fn supported_mime_types(&self) -> fdo::Result<Vec<String>> {
        Ok(Vec::new())
    }
}

#[expect(
    clippy::unused_async_trait_impl,
    reason = "the interfaces are async; sap answers at once"
)]
impl PlayerInterface for Sap {
    async fn next(&self) -> fdo::Result<()> {
        self.send(MediaEvent::Next)
    }

    async fn previous(&self) -> fdo::Result<()> {
        self.send(MediaEvent::Previous)
    }

    async fn pause(&self) -> fdo::Result<()> {
        self.send(MediaEvent::Pause)
    }

    async fn play_pause(&self) -> fdo::Result<()> {
        self.send(MediaEvent::PlayPause)
    }

    async fn stop(&self) -> fdo::Result<()> {
        self.send(MediaEvent::Stop)
    }

    async fn play(&self) -> fdo::Result<()> {
        self.send(MediaEvent::Play)
    }

    async fn seek(&self, offset: Time) -> fdo::Result<()> {
        let micros = offset.as_micros();
        self.send(MediaEvent::SeekBy {
            forward: micros >= 0,
            by: Duration::from_micros(micros.unsigned_abs()),
        })
    }

    async fn set_position(&self, track_id: TrackId, position: Time) -> fdo::Result<()> {
        // Only for the track shown, and not before its start.
        let shown = self.shared.state().track;
        let Some(track) = shown.filter(|track| track_id.as_str() == self::track_id(track.entry))
        else {
            return Ok(());
        };
        let Ok(micros) = u64::try_from(position.as_micros()) else {
            return Ok(());
        };
        self.send(MediaEvent::SetPosition {
            entry: track.entry,
            to: Duration::from_micros(micros),
        })
    }

    async fn open_uri(&self, _uri: String) -> fdo::Result<()> {
        Err(fdo::Error::NotSupported(
            "sap doesn't open URIs: run `sap path`".to_owned(),
        ))
    }

    async fn playback_status(&self) -> fdo::Result<PlaybackStatus> {
        Ok(playback_status(self.shared.state().status))
    }

    async fn loop_status(&self) -> fdo::Result<LoopStatus> {
        Ok(loop_status(self.shared.state().repeat))
    }

    async fn set_loop_status(&self, loop_status: LoopStatus) -> zbus::Result<()> {
        self.send(MediaEvent::SetRepeat(repeat_mode(loop_status)))
            .map_err(zbus::Error::from)
    }

    async fn rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }

    async fn set_rate(&self, _rate: PlaybackRate) -> zbus::Result<()> {
        Ok(())
    }

    async fn shuffle(&self) -> fdo::Result<bool> {
        Ok(false)
    }

    async fn set_shuffle(&self, _shuffle: bool) -> zbus::Result<()> {
        Ok(())
    }

    async fn metadata(&self) -> fdo::Result<Metadata> {
        Ok(self.shared.metadata())
    }

    async fn volume(&self) -> fdo::Result<Volume> {
        Ok(volume(self.shared.state().volume))
    }

    async fn set_volume(&self, volume: Volume) -> zbus::Result<()> {
        self.send(MediaEvent::SetVolume(percent(volume)))
            .map_err(zbus::Error::from)
    }

    async fn position(&self) -> fdo::Result<Time> {
        let micros = self.shared.position.load(Ordering::Relaxed);
        Ok(Time::from_micros(i64::try_from(micros).unwrap_or(i64::MAX)))
    }

    async fn minimum_rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }

    async fn maximum_rate(&self) -> fdo::Result<PlaybackRate> {
        Ok(1.0)
    }

    async fn can_go_next(&self) -> fdo::Result<bool> {
        Ok(self.shared.state().can_play)
    }

    async fn can_go_previous(&self) -> fdo::Result<bool> {
        Ok(self.shared.state().can_play)
    }

    async fn can_play(&self) -> fdo::Result<bool> {
        Ok(self.shared.state().can_play)
    }

    async fn can_pause(&self) -> fdo::Result<bool> {
        Ok(can_pause(&self.shared.state()))
    }

    async fn can_seek(&self) -> fdo::Result<bool> {
        Ok(self.shared.state().can_seek)
    }

    async fn can_control(&self) -> fdo::Result<bool> {
        Ok(true)
    }
}
