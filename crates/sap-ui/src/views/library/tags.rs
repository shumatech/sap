// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Editing tags from the Library (DESIGN.md §3.6a): `e` on a track opens *Edit track*, and
//! saving sends the edits to the library service. Once the library has them, the highlight
//! follows the track, to its new album and artist if the edit moved it.

use sap_core::model::{TagField, Track, TrackId};
use sap_core::ports::TrackSet;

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
}

/// The track whose edits were saved, for the highlight to follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Follow {
    track: TrackId,
    /// Whether the edits are written, so the library's next change has them.
    written: bool,
}

impl LibraryView {
    /// `e` in the Tracks pane: *Edit track* for the highlighted track, unless its source can't
    /// write tags.
    pub(super) fn edit_tags(&mut self, ctx: &ViewCtx<'_>) -> Handled {
        if self.focus != LibraryPane::Tracks {
            return Handled::Ignored;
        }
        let Some(id) = self.tracks.selected().map(|row| row.id) else {
            return Handled::Consumed;
        };
        let read = ctx
            .library
            .tracks(&TrackSet::Tracks(vec![id]), &self.browse)
            .map(|tracks| tracks.into_iter().next());
        let reach = ctx.library.edit_reach(&[id]);
        let (track, reach) = match (read, reach) {
            (Ok(Some(track)), Ok(reach)) => (track, reach),
            (Err(error), _) | (_, Err(error)) => {
                return Handled::Intent(Intent::Notify(format!(
                    "Can't read the track's tags: {error}"
                )));
            }
            (Ok(None), _) => return Handled::Consumed,
        };
        if !reach.writable {
            return Handled::Intent(Intent::Notify(
                "Can't edit this track's tags: its source can't write them".to_owned(),
            ));
        }
        let heading = track
            .locator
            .as_path()
            .map_or_else(|| track.locator.to_string(), |path| tilde(path, &self.home));
        let form = TagForm::new(
            "Edit track",
            heading,
            track_fields(&track),
            Reach {
                tracks: 1,
                files: reach.files,
            },
        );
        self.tag_dialog = Some(TagDialog {
            form,
            tracks: vec![id],
        });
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
                self.tag_dialog = None;
                self.follow = tracks.first().map(|&track| Follow {
                    track,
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

    /// The track to reveal now that the library changed, if its edits are written.
    pub(super) fn followed(&mut self) -> Option<TrackId> {
        let follow = self.follow.filter(|follow| follow.written)?;
        self.follow = None;
        Some(follow.track)
    }

    /// The tag dialog's title, while it's open.
    #[must_use]
    pub fn tag_dialog(&self) -> Option<&str> {
        self.tag_dialog.as_ref().map(|dialog| dialog.form.title())
    }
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
