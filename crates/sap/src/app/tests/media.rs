// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Media controls (DESIGN.md §3.18): what a controller's events do, and what it's told.

use std::cell::RefCell;
use std::rc::Rc;

use crate::media::{MediaControls, MediaEvent, MediaState, MediaStatus};

use super::*;

/// What the controls were told.
#[derive(Debug, Default)]
struct Told {
    published: Vec<MediaState>,
    position: Option<Duration>,
    seeked: Vec<Duration>,
}

struct Recorder(Rc<RefCell<Told>>);

impl MediaControls for Recorder {
    fn publish(&mut self, state: &MediaState) {
        self.0.borrow_mut().published.push(state.clone());
    }

    fn position(&mut self, position: Duration) {
        self.0.borrow_mut().position = Some(position);
    }

    fn seeked(&mut self, position: Duration) {
        self.0.borrow_mut().seeked.push(position);
    }
}

fn recorded(harness: &mut AppHarness) -> Rc<RefCell<Told>> {
    let told = Rc::new(RefCell::new(Told::default()));
    harness
        .app_mut()
        .set_media_controls(Box::new(Recorder(Rc::clone(&told))));
    told
}

fn media(harness: &mut AppHarness, event: MediaEvent) -> Vec<Effect> {
    harness.event(AppEvent::Media(event));
    harness.take_effects()
}

#[test]
fn the_controls_are_told_what_plays_only_when_it_changes() {
    let mut harness = AppHarness::new();
    let told = recorded(&mut harness);
    assert_eq!(told.borrow().published.len(), 1, "at once");
    assert_eq!(told.borrow().published[0].track, None);
    harness.playing(vec![track("Tom Sawyer", 276), track("YYZ", 264)], secs(10));
    let last = |told: &Rc<RefCell<Told>>| told.borrow().published.last().cloned().unwrap();
    let shown = last(&told);
    assert_eq!(shown.status, MediaStatus::Playing);
    assert_eq!(shown.track.unwrap().title, "Tom Sawyer");
    let count = told.borrow().published.len();
    harness.advance(secs(1));
    harness
        .player()
        .set_status(|status| status.position = secs(11));
    harness.event(AppEvent::Tick);
    assert_eq!(
        told.borrow().published.len(),
        count,
        "the position isn't a change"
    );
    assert_eq!(told.borrow().position, Some(secs(11)));
    assert_eq!(
        told.borrow().seeked,
        Vec::<Duration>::new(),
        "nor is playing on"
    );
    harness.keys("space");
    assert_eq!(last(&told).status, MediaStatus::Paused);
    harness.keys("ctrl-r");
    assert_eq!(last(&told).repeat, RepeatMode::All);
}

#[test]
fn a_controllers_events_drive_the_player() {
    let mut harness = AppHarness::new();
    let told = recorded(&mut harness);
    harness.playing(vec![track("Tom Sawyer", 276), track("YYZ", 264)], secs(60));
    harness.take_commands();
    media(&mut harness, MediaEvent::Pause);
    assert_eq!(harness.take_commands(), [PlayerCommand::Toggle]);
    media(&mut harness, MediaEvent::Pause);
    assert_eq!(harness.take_commands(), [], "already paused");
    media(&mut harness, MediaEvent::Play);
    assert_eq!(harness.take_commands(), [PlayerCommand::Toggle]);
    media(
        &mut harness,
        MediaEvent::SeekBy {
            forward: true,
            by: secs(30),
        },
    );
    assert_eq!(harness.take_commands(), [PlayerCommand::Seek(secs(90))]);
    assert_eq!(told.borrow().seeked, [secs(90)], "a seek is told");
    let entry = harness.app().state().status.entry.unwrap();
    media(&mut harness, MediaEvent::SetPosition { entry, to: secs(5) });
    assert_eq!(harness.take_commands(), [PlayerCommand::Seek(secs(5))]);
    assert_eq!(told.borrow().seeked, [secs(90), secs(5)]);
    // Keys' seeks are told too: `]` is 10 s on.
    harness.keys("]");
    assert_eq!(told.borrow().seeked.last(), Some(&secs(15)));
    harness.take_commands();
    media(&mut harness, MediaEvent::SetVolume(40));
    assert_eq!(harness.take_commands(), [PlayerCommand::SetVolume(40)]);
    assert_eq!(told.borrow().published.last().unwrap().volume, 40);
    media(&mut harness, MediaEvent::SetRepeat(RepeatMode::One));
    assert_eq!(harness.app().state().ui.repeat, RepeatMode::One);
    media(&mut harness, MediaEvent::Next);
    assert!(
        harness
            .take_commands()
            .iter()
            .any(|command| matches!(command, PlayerCommand::Load { .. }))
    );
    assert_eq!(media(&mut harness, MediaEvent::Quit), [Effect::Quit]);
}

#[test]
fn raise_shows_the_full_screen() {
    let mut harness = AppHarness::new();
    harness.app_mut().state_mut().ui.inline = true;
    let effects = media(&mut harness, MediaEvent::Raise);
    assert!(!harness.app().state().ui.inline);
    assert_eq!(effects, [Effect::Display(DisplayMode::FullScreen)]);
    assert_eq!(
        media(&mut harness, MediaEvent::Raise),
        [],
        "already full screen"
    );
}
