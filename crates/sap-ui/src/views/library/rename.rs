// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! *Rename artist* (DESIGN.md §3.6a): a prompt holding the artist's name. The hint under it counts
//! the tracks the rename changes and says when the new name is another artist's, so the two
//! merge. An artist no tag names can't be renamed: the field is only shown.

use ratatui::Frame;
use ratatui::layout::Rect;
use sap_core::model::ArtistId;
use sap_core::ports::{ArtistNamed, ArtistUsage};
use sap_core::text::count_noun;

use crate::component::ViewCtx;
use crate::keymap::{Action, KeyChord, KeyContext};
use crate::widgets::{Answer, PromptDialog};

/// What an action did to the dialog.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum RenameAnswer {
    /// Still open.
    Open,
    /// Closed without renaming.
    Cancelled,
    /// Rename the artist to this.
    Rename(String),
}

/// An open *Rename artist*.
#[derive(Debug)]
pub(super) struct RenameDialog {
    prompt: PromptDialog,
    /// The artist renamed.
    pub(super) artist: ArtistId,
    /// Its name as it was.
    name: String,
    usage: ArtistUsage,
}

impl RenameDialog {
    /// The dialog for `artist`, called `name`, whose tags `usage` counts.
    pub(super) fn new(artist: ArtistId, name: &str, usage: ArtistUsage, ctx: &ViewCtx<'_>) -> Self {
        let prompt = PromptDialog::new("Rename artist", "Name", name, "", "rename");
        let prompt = if usage.tracks == 0 {
            prompt.read_only()
        } else {
            prompt
        };
        let mut dialog = Self {
            prompt,
            artist,
            name: name.to_owned(),
            usage,
        };
        dialog.update_hint(ctx);
        dialog
    }

    /// Its title.
    pub(super) fn title(&self) -> &str {
        self.prompt.title()
    }

    /// The dialog with `Ctrl-T` among its keys, running `name` (DESIGN.md §3.6b).
    pub(super) fn with_run(mut self, name: &str) -> Self {
        self.prompt = self.prompt.with_key(
            Action::RunCommand,
            KeyContext::RenameArtist,
            format!("run {name}"),
        );
        self
    }

    /// Whether a name other than the artist's has been typed.
    pub(super) fn changed(&self) -> bool {
        self.prompt.value().trim() != self.name
    }

    /// Says why a key was refused, under the field, until the name is edited.
    pub(super) fn refuse(&mut self, why: &str) {
        self.prompt.refuse(why);
    }

    /// What `action` answers. An empty name is refused; the name as it was just closes.
    pub(super) fn handle(&mut self, action: Action, ctx: &ViewCtx<'_>) -> RenameAnswer {
        match self.prompt.handle(action) {
            Answer::Open => {
                self.update_hint(ctx);
                RenameAnswer::Open
            }
            Answer::No => RenameAnswer::Cancelled,
            Answer::Yes(name) => {
                let name = name.trim();
                if name.is_empty() {
                    self.prompt.refuse("The name can't be empty");
                    RenameAnswer::Open
                } else if name == self.name {
                    RenameAnswer::Cancelled
                } else {
                    RenameAnswer::Rename(name.to_owned())
                }
            }
        }
    }

    /// A key typed into the field.
    pub(super) fn key(&mut self, chord: KeyChord, ctx: &ViewCtx<'_>) {
        self.prompt.key(chord);
        self.update_hint(ctx);
    }

    pub(super) fn render(&self, frame: &mut Frame<'_>, area: Rect, ctx: &ViewCtx<'_>) {
        self.prompt.render(frame, area, ctx);
    }

    /// The hint for the name typed so far.
    fn update_hint(&mut self, ctx: &ViewCtx<'_>) {
        let typed = self.prompt.value().trim();
        let other = if typed.is_empty() {
            None
        } else {
            ctx.library
                .artist_named(typed)
                .ok()
                .flatten()
                .filter(|found| found.id != self.artist)
        };
        self.prompt.set_hint(hint(self.usage, other.as_ref()));
    }
}

/// What renaming changes, and the artist it merges with when the name is `other`'s.
fn hint(usage: ArtistUsage, other: Option<&ArtistNamed>) -> String {
    if usage.tracks == 0 {
        return "No tag holds this name, so it can't be renamed. Edit its albums instead."
            .to_owned();
    }
    let count = |n: usize, one: &str, many: &str| {
        count_noun(u64::try_from(n).unwrap_or(u64::MAX), one, many)
    };
    let tracks = count(usage.tracks, "track", "tracks");
    let mut hint = if usage.files == usage.tracks {
        format!("Changes {tracks}.")
    } else {
        format!(
            "Changes {tracks} ({}).",
            count(usage.files, "file", "files")
        )
    };
    if let Some(other) = other {
        let with = if other.albums == 0 {
            String::new()
        } else {
            format!(" with {}", count(other.albums, "album", "albums"))
        };
        hint = format!(
            "{hint} {} is already an artist{with}, so the two merge.",
            other.name
        );
    }
    hint
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hint_counts_tracks_and_files_and_says_when_two_merge() {
        let usage = |tracks, files| ArtistUsage {
            tracks,
            files,
            writable: true,
        };
        assert_eq!(hint(usage(87, 87), None), "Changes 87 tracks.");
        assert_eq!(hint(usage(1, 2), None), "Changes 1 track (2 files).");
        let beyonce = ArtistNamed {
            id: ArtistId(2),
            name: "Beyoncé".to_owned(),
            albums: 3,
        };
        assert_eq!(
            hint(usage(87, 87), Some(&beyonce)),
            "Changes 87 tracks. Beyoncé is already an artist with 3 albums, so the two merge."
        );
        let credited = ArtistNamed {
            albums: 0,
            ..beyonce
        };
        assert_eq!(
            hint(usage(1, 1), Some(&credited)),
            "Changes 1 track. Beyoncé is already an artist, so the two merge."
        );
        assert!(hint(usage(0, 0), None).contains("can't be renamed"));
    }
}
