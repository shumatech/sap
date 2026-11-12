// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Toasts (DESIGN.md §3.2): a short message in the tab bar's status area for about four seconds,
//! such as *Added 12 tracks to the queue*, or *Couldn't play foo.mp3 — skipped*.
//!
//! One shows at a time, and a new one replaces it. Its time starts at the end of the update that
//! made it ([`Toasts::tick`]), so a slow update doesn't eat into it.

use std::time::{Duration, Instant};

/// How long a toast shows.
pub const TOAST_FOR: Duration = Duration::from_secs(4);

/// A message to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toast {
    /// What it says.
    pub text: String,
    /// Whether it reports an error.
    pub error: bool,
}

/// The toast showing, if any.
#[derive(Debug, Clone, Default)]
pub struct Toasts {
    /// The toast, and when its time started (`None` until the end of its update).
    shown: Option<(Toast, Option<Instant>)>,
}

impl Toasts {
    /// Shows `text`, replacing what's showing.
    pub fn info(&mut self, text: impl Into<String>) {
        self.show(text.into(), false);
    }

    /// Shows `text` as an error, replacing what's showing.
    pub fn error(&mut self, text: impl Into<String>) {
        self.show(text.into(), true);
    }

    fn show(&mut self, text: String, error: bool) {
        self.shown = Some((Toast { text, error }, None));
    }

    /// After an update: starts a new toast's time at `now`, and drops one whose time is up, so
    /// [`Toasts::expires_at`] doesn't keep waking the run loop.
    pub fn tick(&mut self, now: Instant) {
        match &mut self.shown {
            Some((_, since @ None)) => *since = Some(now),
            Some((_, Some(since))) if now >= *since + TOAST_FOR => self.shown = None,
            _ => {}
        }
    }

    /// The toast showing at `now`: one whose time hasn't started, or started less than
    /// [`TOAST_FOR`] ago.
    #[must_use]
    pub fn current(&self, now: Instant) -> Option<&Toast> {
        match &self.shown {
            Some((toast, None)) => Some(toast),
            Some((toast, Some(since))) if now < *since + TOAST_FOR => Some(toast),
            _ => None,
        }
    }

    /// When the toast showing goes, once its time has started.
    #[must_use]
    pub fn expires_at(&self) -> Option<Instant> {
        let (_, since) = self.shown.as_ref()?;
        since.map(|since| since + TOAST_FOR)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_toast_shows_for_its_time_from_the_end_of_its_update() {
        let start = Instant::now();
        let mut toasts = Toasts::default();
        assert_eq!(toasts.current(start), None);
        toasts.info("Added 3 tracks to the queue");
        // Its time hasn't started: it shows, however late it is, and has no end.
        let later = start + Duration::from_secs(60);
        assert_eq!(
            toasts.current(later).map(|toast| toast.text.as_str()),
            Some("Added 3 tracks to the queue")
        );
        assert_eq!(toasts.expires_at(), None);

        toasts.tick(later);
        assert_eq!(toasts.expires_at(), Some(later + TOAST_FOR));
        // Another update doesn't start it again.
        toasts.tick(later + Duration::from_secs(3));
        assert_eq!(toasts.expires_at(), Some(later + TOAST_FOR));
        assert!(
            toasts
                .current(later + Duration::from_millis(3_999))
                .is_some()
        );
        assert_eq!(toasts.current(later + TOAST_FOR), None);
        // The update after it's gone forgets it.
        toasts.tick(later + TOAST_FOR);
        assert_eq!(toasts.expires_at(), None);
    }

    #[test]
    fn a_new_toast_replaces_the_one_showing() {
        let start = Instant::now();
        let mut toasts = Toasts::default();
        toasts.info("Saved Running");
        toasts.tick(start);
        toasts.error("Couldn't play a.flac — skipped");
        let now = start + Duration::from_secs(3);
        assert_eq!(
            toasts.current(now),
            Some(&Toast {
                text: "Couldn't play a.flac — skipped".into(),
                error: true,
            })
        );
        // Its own four seconds, from the end of its own update.
        toasts.tick(now);
        assert!(toasts.current(now + Duration::from_secs(3)).is_some());
    }
}
