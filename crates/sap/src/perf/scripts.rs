// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! The UI workloads' scripts (DESIGN.md §7.7, *Workloads*). Each starts on the Library, with
//! its first frame drawn.

use std::time::Duration;

use sap_core::model::{Track, TrackId};
use sap_core::ports::{Browse, LibraryRead as _, TrackSet};

use super::driver::Driver;

/// How far apart someone typing presses keys.
const TYPING: Duration = Duration::from_millis(60);

/// Long enough for the filter bar to apply what was typed.
const PAUSE: Duration = Duration::from_millis(200);

/// The first `count` tracks of the library, by id: read by id, so setting up a queue doesn't
/// read and sort the whole library.
pub(super) fn tracks(driver: &mut Driver, count: usize) -> Vec<Track> {
    let reader = driver.harness().library().reader();
    let ids = (1..=i64::try_from(count).unwrap_or(i64::MAX))
        .map(TrackId)
        .collect();
    reader
        .tracks(&TrackSet::Tracks(ids), &Browse::default())
        .unwrap_or_else(|error| panic!("reading the library: {error}"))
}

/// Nothing more: making the app and its first frame is the workload.
pub(super) fn startup(_: &mut Driver) {}

pub(super) fn browse(driver: &mut Driver) {
    driver.step("artists down").repeat("down", 40);
    driver.step("to albums").keys("right");
    driver.step("albums down").repeat("down", 20);
    driver.step("to tracks").keys("right");
    driver.step("tracks down").repeat("down", 30);
    driver.step("page down").repeat("pgdn", 10);
    driver.step("to artists").keys("left left");
    driver.step("entry style").keys("v v");
    driver.step("artists down (3)").repeat("down", 40);
    driver.step("end, home").keys("end home");
}

pub(super) fn filter(driver: &mut Driver) {
    driver.step("to the filter").keys("tab");
    for word in ["genre=rock ", "year>=1990 ", "ka"] {
        driver.step("typing").type_text(word, TYPING);
        driver.step("applying").wait(PAUSE);
    }
    driver.step("clearing").keys("ctrl-u").wait(PAUSE);
    driver.step("to the panes").keys("tab");
}

pub(super) fn quick_find(driver: &mut Driver) {
    // The Library starts on the first artist and album: *All artists* and *All albums* make
    // the Tracks pane every track.
    driver.step("to all tracks").keys("home right home right");
    driver.step("open").keys("/");
    driver.step("typing").type_text("karon", TYPING);
    driver.step("close").keys("esc");
}

pub(super) fn playing(driver: &mut Driver) {
    let tracks = tracks(driver, 12);
    driver.harness().playing(tracks, Duration::ZERO);
    driver.step("start").wait(Duration::ZERO);
    driver.step("add (toast)").keys("a");
    driver.step("ticks");
    for second in 1..=60 {
        driver.harness().player().set_status(|status| {
            status.position = Duration::from_secs(second);
        });
        driver.wait(Duration::from_secs(1));
    }
}

pub(super) fn queue(driver: &mut Driver) {
    let tracks = tracks(driver, 5_000);
    driver.harness().queue(tracks);
    driver.step("to the queue").keys("2");
    driver.step("down").repeat("down", 50);
    driver.step("select").repeat("ctrl-down", 20);
    driver.step("move down").repeat("J", 10);
    driver.step("to the top").keys("T");
    driver.step("undo").repeat("u", 5);
    driver.step("sort by artist").keys("s a");
    driver.step("undo the sort").keys("u");
    driver.step("page down").repeat("pgdn", 10);
    driver.step("entry style").keys("v");
    driver.step("down (2)").repeat("down", 20);
}

pub(super) fn display(driver: &mut Driver) {
    driver.step("resize");
    for (width, height) in [(40, 12), (80, 24), (200, 60), (120, 40)] {
        driver.resize(width, height);
    }
    for _ in 0..3 {
        driver.step("to inline").keys("ctrl-f");
        driver.step("to full screen").keys("ctrl-f");
    }
    driver.step("player layout").keys("ctrl-p ctrl-p");
}
