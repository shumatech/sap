// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Editing tags from the Library (DESIGN.md §3.6a): `e` on a track opens *Edit track*, on an
//! album *Edit album*, on an artist *Rename artist*, and saving sends the edits to the library
//! service. Once the library has them, the highlight follows the track, album or artist, to
//! where the edit moved it.

use ratatui::Frame;
use ratatui::layout::Rect;
use sap_core::model::{TagField, Track, TrackId};
use sap_core::ports::{ArtistScope, Browse, EditReach, LibraryError, TrackSet};
use sap_core::text::{SHOWN_JOINED, count_noun};

use super::rename::{RenameAnswer, RenameDialog};
use super::{LibraryPane, LibraryView, Reload};
use crate::component::{Handled, ViewCtx};
use crate::intent::{CommandTarget, Intent};
use crate::keymap::{Action, KeyChord, KeyContext};
use crate::views::tilde;
use crate::widgets::{Answer, ConfirmDialog, FormAnswer, Original, Reach, TagForm};

/// An open tag dialog.
#[derive(Debug)]
pub(super) enum TagDialog {
    /// *Edit track* or *Edit album*, and the tracks it edits.
    Form {
        form: TagForm,
        tracks: Vec<TrackId>,
        /// The pane the highlight follows the tracks in.
        pane: LibraryPane,
        /// What `Ctrl-T` runs a command on, when one applies (DESIGN.md §3.6b).
        command: Option<CommandTarget>,
    },
    /// *Rename artist*, and what `Ctrl-T` runs a command on, when one applies.
    Rename(RenameDialog, Option<CommandTarget>),
    /// Whether to run a command more than once.
    Confirm(ConfirmDialog),
}

impl TagDialog {
    fn title(&self) -> &str {
        match self {
            Self::Form { form, .. } => form.title(),
            Self::Rename(dialog, _) => dialog.title(),
            Self::Confirm(dialog) => dialog.title(),
        }
    }

    /// Where its keys are looked up.
    pub(super) const fn context(&self) -> KeyContext {
        match self {
            Self::Form { form, .. } => form.context(),
            // Its own keys, then a prompt's.
            Self::Rename(..) => KeyContext::RenameArtist,
            Self::Confirm(dialog) => dialog.context(),
        }
    }

    /// Whether `Ctrl-T` runs a command here.
    pub(super) const fn runs(&self) -> bool {
        matches!(
            self,
            Self::Form {
                command: Some(_),
                ..
            } | Self::Rename(_, Some(_))
        )
    }

    /// A key no binding takes, typed into the focused field.
    pub(super) fn key(&mut self, chord: KeyChord, ctx: &ViewCtx<'_>) {
        match self {
            Self::Form { form, .. } => form.key(chord),
            Self::Rename(dialog, _) => dialog.key(chord, ctx),
            Self::Confirm(_) => {}
        }
    }

    pub(super) fn render(&self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        match self {
            Self::Form { form, .. } => form.render(frame, area, ctx),
            Self::Rename(dialog, _) => dialog.render(frame, area, ctx),
            Self::Confirm(dialog) => dialog.render(frame, area, ctx),
        }
    }
}

/// What the highlight follows once saved edits are in the library.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    /// The first track edited, with the pane to focus: the album's in the Albums pane, the
    /// track's in the Tracks pane.
    Track { track: TrackId, pane: LibraryPane },
    /// The artist with this name now.
    Artist(String),
}

/// The edits saved, for the highlight to follow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Follow {
    to: Target,
    /// Whether the edits are written, so the library's next change has them.
    written: bool,
}

impl LibraryView {
    /// `e`: *Edit track* in the Tracks pane, *Edit album* in the Albums pane, *Rename artist* in
    /// the Artists pane.
    pub(super) fn edit_tags(&mut self, ctx: &ViewCtx<'_>) -> Handled {
        match self.focus {
            LibraryPane::Tracks => self.edit_track(ctx),
            LibraryPane::Albums => self.edit_album(ctx),
            LibraryPane::Artists => self.rename_artist(ctx),
        }
    }

    /// *Rename artist* for the highlighted artist; nothing on *All artists*. One whose tracks'
    /// sources can't write tags gets a toast.
    fn rename_artist(&mut self, ctx: &ViewCtx<'_>) -> Handled {
        let Some(artist) = self.artists.selected() else {
            return Handled::Ignored;
        };
        let usage = match ctx.library.artist_usage(artist.id) {
            Ok(usage) => usage,
            Err(error) => {
                return Handled::Intent(Intent::Notify(format!(
                    "Can't read this artist's tracks: {error}"
                )));
            }
        };
        if usage.tracks > 0 && !usage.writable {
            return Handled::Intent(Intent::Notify(
                "Can't rename this artist: a source of its tracks can't write tags".to_owned(),
            ));
        }
        let dialog = RenameDialog::new(artist.id, &artist.name, usage, ctx);
        let target = CommandTarget::Artist(self.artist_scope());
        let name = ctx.commands.name(target);
        let dialog = match name {
            Some(name) => dialog.with_run(name),
            None => dialog,
        };
        let command = name.map(|_| target);
        self.tag_dialog = Some(TagDialog::Rename(dialog, command));
        Handled::Consumed
    }

    /// *Edit track* for the highlighted track, unless its source can't write tags.
    fn edit_track(&mut self, ctx: &ViewCtx<'_>) -> Handled {
        let Some(id) = self.tracks.selected().map(|row| row.id) else {
            return Handled::Consumed;
        };
        let (tracks, reach) = match editable(&TrackSet::Tracks(vec![id]), ctx) {
            Ok(Some(read)) => read,
            Ok(None) => return Handled::Consumed,
            Err(why) => {
                return Handled::Intent(Intent::Notify(why.message("this track's", "its source")));
            }
        };
        let track = &tracks[0];
        let heading = track
            .locator
            .as_path()
            .map_or_else(|| track.locator.to_string(), |path| tilde(path, &self.home));
        let fields = track_fields(track);
        self.open_dialog(
            ("Edit track", heading),
            fields,
            &tracks,
            reach,
            (LibraryPane::Tracks, CommandTarget::Track(id)),
            ctx,
        )
    }

    /// *Edit album* for the highlighted album: all of its tracks, whatever the filter shows.
    /// Nothing on *All albums*.
    fn edit_album(&mut self, ctx: &ViewCtx<'_>) -> Handled {
        let Some(album) = self.albums.selected() else {
            return Handled::Ignored;
        };
        let set = TrackSet::Album {
            album: album.id,
            artist: ArtistScope::All,
        };
        let (tracks, reach) = match editable(&set, ctx) {
            Ok(Some(read)) => read,
            Ok(None) => return Handled::Consumed,
            Err(why) => {
                let message = why.message("this album's", "a source of its tracks");
                return Handled::Intent(Intent::Notify(message));
            }
        };
        let count = u64::try_from(tracks.len()).unwrap_or(u64::MAX);
        let heading = [
            album.title.as_str(),
            album.artist.as_str(),
            &count_noun(count, "track", "tracks"),
        ]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
        let fields = album_fields(&tracks);
        let target = CommandTarget::Album(album.id);
        self.open_dialog(
            ("Edit album", heading),
            fields,
            &tracks,
            reach,
            (LibraryPane::Albums, target),
            ctx,
        )
    }

    /// Opens a tag dialog called `title` over `tracks`, `heading` on its first line, the
    /// highlight to follow them in `pane` once saved; `Ctrl-T` runs a command on `target` when
    /// one applies.
    fn open_dialog(
        &mut self,
        (title, heading): (&'static str, String),
        fields: Vec<(TagField, Original)>,
        tracks: &[Track],
        reach: EditReach,
        (pane, target): (LibraryPane, CommandTarget),
        ctx: &ViewCtx<'_>,
    ) -> Handled {
        let tracks: Vec<TrackId> = tracks.iter().filter_map(|track| track.id).collect();
        let form = TagForm::new(
            title,
            heading,
            fields,
            Reach {
                tracks: tracks.len(),
                files: reach.files,
            },
        );
        let name = ctx.commands.name(target);
        let form = match name {
            Some(name) => form.with_run(name),
            None => form,
        };
        let command = name.map(|_| target);
        self.tag_dialog = Some(TagDialog::Form {
            form,
            tracks,
            pane,
            command,
        });
        Handled::Consumed
    }

    /// `Ctrl-T`: closes the dialog and runs the command on what it was on (DESIGN.md §3.6b),
    /// unless something in it changed. Nothing when no command applies.
    fn run_command(&mut self) -> Handled {
        const REFUSED: &str = "Save or discard the changes first";
        let target = match &mut self.tag_dialog {
            Some(TagDialog::Form {
                form,
                command: Some(target),
                ..
            }) => {
                if form.changes() > 0 {
                    form.refuse(REFUSED);
                    return Handled::Consumed;
                }
                *target
            }
            Some(TagDialog::Rename(dialog, Some(target))) => {
                if dialog.changed() {
                    dialog.refuse(REFUSED);
                    return Handled::Consumed;
                }
                *target
            }
            _ => return Handled::Consumed,
        };
        self.tag_dialog = None;
        Handled::Intent(Intent::RunCommand(target))
    }

    /// Asks whether to run a command more than once: `question` says how many.
    pub(super) fn confirm_command(&mut self, question: String) {
        let dialog = ConfirmDialog::new("Run command?", vec![question], "run");
        self.tag_dialog = Some(TagDialog::Confirm(dialog));
    }

    /// An action while the tag dialog is open: saving closes it and sends the edits.
    pub(super) fn handle_tags(&mut self, action: Action, ctx: &ViewCtx<'_>) -> Handled {
        if action == Action::RunCommand && self.tag_dialog.as_ref().is_some_and(TagDialog::runs) {
            return self.run_command();
        }
        let (to, intent) = match &mut self.tag_dialog {
            None => return Handled::Ignored,
            Some(TagDialog::Confirm(dialog)) => match dialog.handle(action) {
                Answer::Open => return Handled::Consumed,
                Answer::Yes(_) => (None, Some(Intent::ConfirmCommand(true))),
                Answer::No => (None, Some(Intent::ConfirmCommand(false))),
            },
            Some(TagDialog::Form {
                form, tracks, pane, ..
            }) => match form.handle(action) {
                FormAnswer::Open => return Handled::Consumed,
                FormAnswer::Cancelled => (None, None),
                FormAnswer::Save(edits) => {
                    let tracks = std::mem::take(tracks);
                    let to = tracks
                        .first()
                        .map(|&track| Target::Track { track, pane: *pane });
                    (to, Some(Intent::EditTags { tracks, edits }))
                }
            },
            Some(TagDialog::Rename(dialog, _)) => match dialog.handle(action, ctx) {
                RenameAnswer::Open => return Handled::Consumed,
                RenameAnswer::Cancelled => (None, None),
                RenameAnswer::Rename(name) => {
                    let artist = dialog.artist;
                    (
                        Some(Target::Artist(name.clone())),
                        Some(Intent::RenameArtist { artist, name }),
                    )
                }
            },
        };
        self.tag_dialog = None;
        let Some(intent) = intent else {
            return Handled::Consumed;
        };
        self.follow = to.map(|to| Follow { to, written: false });
        Handled::Intent(intent)
    }

    /// The edits are written to `written` files: the library's next change has them, and the
    /// highlight follows. None written, nothing moved.
    pub(super) fn tags_written(&mut self, written: usize) {
        match &mut self.follow {
            Some(follow) if written > 0 => follow.written = true,
            _ => self.follow = None,
        }
    }

    /// Now that the library changed, has the next refresh select what the written edits
    /// changed: the track, album or artist, where the library has it now.
    pub(super) fn follow_edits(&mut self, ctx: &ViewCtx<'_>) {
        if !self.follow.as_ref().is_some_and(|follow| follow.written) {
            return;
        }
        let Some(follow) = self.follow.take() else {
            return;
        };
        match follow.to {
            Target::Track { track, pane } => {
                if self.aim_at(track, ctx) {
                    self.focus = pane;
                }
            }
            Target::Artist(name) => {
                if let Ok(Some(artist)) = ctx.library.artist_named(&name) {
                    self.artists.close_find();
                    self.artists.reload = Some(Reload::Reveal(artist.id));
                    self.moved_in(LibraryPane::Artists);
                    self.focus = LibraryPane::Artists;
                }
            }
        }
    }

    /// The tag dialog's title, while it's open.
    #[must_use]
    pub fn tag_dialog(&self) -> Option<&str> {
        self.tag_dialog.as_ref().map(TagDialog::title)
    }
}

/// Why tracks can't be edited.
enum NotEditable {
    /// The library couldn't be read.
    Unread(LibraryError),
    /// A track's source can't write tags.
    ReadOnly,
}

impl NotEditable {
    /// The toast, for `whose` (*this track's*) tags, from `sources` (*its source*).
    fn message(&self, whose: &str, sources: &str) -> String {
        match self {
            Self::Unread(error) => format!("Can't read {whose} tags: {error}"),
            Self::ReadOnly => format!("Can't edit {whose} tags: {sources} can't write them"),
        }
    }
}

/// `set`'s tracks, read without the filter, and what editing them reaches. `None` when there are
/// none.
fn editable(
    set: &TrackSet,
    ctx: &ViewCtx<'_>,
) -> Result<Option<(Vec<Track>, EditReach)>, NotEditable> {
    let tracks = ctx
        .library
        .tracks(set, &Browse::default())
        .map_err(NotEditable::Unread)?;
    if tracks.is_empty() {
        return Ok(None);
    }
    let ids: Vec<TrackId> = tracks.iter().filter_map(|track| track.id).collect();
    let reach = ctx.library.edit_reach(&ids).map_err(NotEditable::Unread)?;
    if !reach.writable {
        return Err(NotEditable::ReadOnly);
    }
    Ok(Some((tracks, reach)))
}

/// *Edit track*'s fields (DESIGN.md §3.6a): Artists only when the credits differ from Artist.
fn track_fields(track: &Track) -> Vec<(TagField, Original)> {
    let text = |value: &Option<String>| Original::Value(value.clone().unwrap_or_default());
    let number =
        |value: Option<u32>| Original::Value(value.map(|n| n.to_string()).unwrap_or_default());
    let artist: Vec<&str> = track
        .artist
        .as_deref()
        .map(|artist| artist.split("; ").collect())
        .unwrap_or_default();
    let mut fields = vec![
        (TagField::Title, text(&track.title)),
        (TagField::Artist, text(&track.artist)),
    ];
    if !track.artists.is_empty() && track.artists != artist {
        fields.push((TagField::Artists, Original::Value(track.artists.join("; "))));
    }
    fields.extend([
        (TagField::AlbumArtist, text(&track.album_artist)),
        (TagField::Album, text(&track.album)),
        (TagField::Edition, text(&track.edition)),
        (TagField::TrackNumber, number(track.track_no)),
        (TagField::TrackTotal, number(track.track_total)),
        (TagField::DiscNumber, number(track.disc_no)),
        (TagField::DiscTotal, number(track.disc_total)),
        (
            TagField::Year,
            Original::Value(track.year.map(|year| year.to_string()).unwrap_or_default()),
        ),
        (TagField::Genre, Original::Value(genre_field(&track.genres))),
    ]);
    fields
}

/// The genres as the Genre field shows them: joined with ` / ` as sap shows them elsewhere, or
/// with `; ` when one has a slash of its own (`Hip-Hop/Rap; Soul`), so each still reads as one.
fn genre_field(genres: &[String]) -> String {
    let joined = if genres.iter().any(|genre| genre.contains('/')) {
        "; "
    } else {
        SHOWN_JOINED
    };
    genres.join(joined)
}

/// *Edit album*'s fields (DESIGN.md §3.6a): each the tracks' common value, or `multiple values`.
fn album_fields(tracks: &[Track]) -> Vec<(TagField, Original)> {
    let common = |value: &dyn Fn(&Track) -> String| {
        let mut values = tracks.iter().map(value);
        let first = values.next().unwrap_or_default();
        if values.all(|other| other == first) {
            Original::Value(first)
        } else {
            Original::Multiple
        }
    };
    let text = |value: &Option<String>| value.clone().unwrap_or_default();
    let number = |value: Option<u32>| value.map(|n| n.to_string()).unwrap_or_default();
    vec![
        (TagField::Album, common(&|track| text(&track.album))),
        (TagField::Edition, common(&|track| text(&track.edition))),
        (
            TagField::AlbumArtist,
            common(&|track| text(&track.album_artist)),
        ),
        (
            TagField::Year,
            common(&|track| track.year.map(|year| year.to_string()).unwrap_or_default()),
        ),
        (TagField::Genre, common(&|track| genre_field(&track.genres))),
        (
            TagField::TrackTotal,
            common(&|track| number(track.track_total)),
        ),
        (
            TagField::DiscTotal,
            common(&|track| number(track.disc_total)),
        ),
    ]
}
