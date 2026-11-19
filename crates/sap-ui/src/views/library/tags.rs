// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Editing tags from the Library (DESIGN.md §3.6a): `e` on a track opens *Edit track*, on an
//! album *Edit album*, and saving sends the edits to the library service. Once the library has
//! them, the highlight follows the track or album, to its new album and artist if the edit moved
//! it.

use sap_core::model::{TagField, Track, TrackId};
use sap_core::ports::{ArtistScope, Browse, EditReach, LibraryError, TrackSet};
use sap_core::text::count_noun;

use super::{LibraryPane, LibraryView};
use crate::component::{Handled, ViewCtx};
use crate::intent::Intent;
use crate::keymap::Action;
use crate::views::tilde;
use crate::widgets::{FormAnswer, Original, Reach, TagForm};

/// An open tag dialog and the tracks it edits.
#[derive(Debug)]
pub(super) struct TagDialog {
    pub(super) form: TagForm,
    tracks: Vec<TrackId>,
    /// The pane the highlight follows the tracks in.
    pane: LibraryPane,
}

/// The track whose edits were saved, for the highlight to follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Follow {
    /// The first track edited.
    track: TrackId,
    /// The pane to focus: the album's in the Albums pane, the track's in the Tracks pane.
    pane: LibraryPane,
    /// Whether the edits are written, so the library's next change has them.
    written: bool,
}

impl LibraryView {
    /// `e`: *Edit track* in the Tracks pane, *Edit album* in the Albums pane.
    pub(super) fn edit_tags(&mut self, ctx: &ViewCtx<'_>) -> Handled {
        match self.focus {
            LibraryPane::Tracks => self.edit_track(ctx),
            LibraryPane::Albums => self.edit_album(ctx),
            LibraryPane::Artists => Handled::Ignored,
        }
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
            "Edit track",
            heading,
            fields,
            &tracks,
            reach,
            LibraryPane::Tracks,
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
        self.open_dialog(
            "Edit album",
            heading,
            fields,
            &tracks,
            reach,
            LibraryPane::Albums,
        )
    }

    /// Opens a tag dialog over `tracks`, the highlight to follow them in `pane` once saved.
    fn open_dialog(
        &mut self,
        title: &'static str,
        heading: String,
        fields: Vec<(TagField, Original)>,
        tracks: &[Track],
        reach: EditReach,
        pane: LibraryPane,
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
        self.tag_dialog = Some(TagDialog { form, tracks, pane });
        Handled::Consumed
    }

    /// An action while the tag dialog is open: saving closes it and sends the edits.
    pub(super) fn handle_tags(&mut self, action: Action) -> Handled {
        let Some(dialog) = &mut self.tag_dialog else {
            return Handled::Ignored;
        };
        match dialog.form.handle(action) {
            FormAnswer::Open => Handled::Consumed,
            FormAnswer::Cancelled => {
                self.tag_dialog = None;
                Handled::Consumed
            }
            FormAnswer::Save(edits) => {
                let tracks = std::mem::take(&mut dialog.tracks);
                let pane = dialog.pane;
                self.tag_dialog = None;
                self.follow = tracks.first().map(|&track| Follow {
                    track,
                    pane,
                    written: false,
                });
                Handled::Intent(Intent::EditTags { tracks, edits })
            }
        }
    }

    /// The edits are written to `written` files: the library's next change has them, and the
    /// highlight follows. None written, nothing moved.
    pub(super) fn tags_written(&mut self, written: usize) {
        match &mut self.follow {
            Some(follow) if written > 0 => follow.written = true,
            _ => self.follow = None,
        }
    }

    /// The track to reveal now that the library changed, if its edits are written, and the
    /// pane to focus.
    pub(super) fn followed(&mut self) -> Option<(TrackId, LibraryPane)> {
        let follow = self.follow.filter(|follow| follow.written)?;
        self.follow = None;
        Some((follow.track, follow.pane))
    }

    /// The tag dialog's title, while it's open.
    #[must_use]
    pub fn tag_dialog(&self) -> Option<&str> {
        self.tag_dialog.as_ref().map(|dialog| dialog.form.title())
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
        (TagField::TrackNumber, number(track.track_no)),
        (TagField::TrackTotal, number(track.track_total)),
        (TagField::DiscNumber, number(track.disc_no)),
        (TagField::DiscTotal, number(track.disc_total)),
        (
            TagField::Year,
            Original::Value(track.year.map(|year| year.to_string()).unwrap_or_default()),
        ),
        (TagField::Genre, text(&track.genre)),
    ]);
    fields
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
        (
            TagField::AlbumArtist,
            common(&|track| text(&track.album_artist)),
        ),
        (
            TagField::Year,
            common(&|track| track.year.map(|year| year.to_string()).unwrap_or_default()),
        ),
        (TagField::Genre, common(&|track| text(&track.genre))),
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
