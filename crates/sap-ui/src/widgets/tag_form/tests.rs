// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use ratatui::Terminal;
use ratatui::backend::TestBackend;
use sap_core::model::{TagChange, TagEdit, TagField};

use super::*;
use crate::keymap::{KeyChord, Lookup};
use crate::snapshot::describe;
use crate::testing::World;

fn value(text: &str) -> Original {
    Original::Value(text.to_owned())
}

/// The §3.6a track mockup's fields, its genre in two.
fn track_form() -> TagForm {
    TagForm::new(
        "Edit track",
        "~/Music/Pink Floyd/Animals/02 Dogs.flac",
        vec![
            (TagField::Title, value("Dogs")),
            (TagField::Artist, value("Pink Floyd")),
            (TagField::AlbumArtist, value("")),
            (TagField::Album, value("Animals")),
            (TagField::TrackNumber, value("2")),
            (TagField::TrackTotal, value("")),
            (TagField::DiscNumber, value("1")),
            (TagField::DiscTotal, value("")),
            (TagField::Year, value("1977")),
            (TagField::Genre, value("Progressive Rock / Rock")),
        ],
        Reach {
            tracks: 1,
            files: 2,
        },
    )
}

/// The §3.6a album mockup's fields.
fn album_form() -> TagForm {
    TagForm::new(
        "Edit album",
        "The Wall · Pink Floyd · 26 tracks",
        vec![
            (TagField::Album, value("The Wall")),
            (TagField::AlbumArtist, value("Pink Floyd")),
            (TagField::Year, value("1979")),
            (TagField::Genre, Original::Multiple),
            (TagField::TrackTotal, Original::Multiple),
            (TagField::DiscTotal, value("")),
        ],
        Reach {
            tracks: 26,
            files: 52,
        },
    )
}

/// Presses each key in `keys` (`ctrl-o`, `tab`), as the app does: through the keymap in the
/// form's context, a key no binding takes typed into the field. The last answer.
fn press(form: &mut TagForm, keys: &[&str]) -> FormAnswer {
    let world = World::new();
    let mut answer = FormAnswer::Open;
    for key in keys {
        let chord: KeyChord = key.parse().unwrap();
        let lookup = world.keymap.lookup(form.context(), &mut Vec::new(), chord);
        answer = if let Lookup::Action(action) = lookup {
            form.handle(action)
        } else {
            form.key(chord);
            FormAnswer::Open
        };
    }
    answer
}

/// Types `text` into the focused field.
fn typed(form: &mut TagForm, text: &str) {
    for c in text.chars() {
        form.key(KeyChord::char(c));
    }
}

/// Moves to `tag`'s field.
fn go_to(form: &mut TagForm, tag: TagField) {
    while form.focused() != Some(tag) {
        press(form, &["down"]);
    }
}

/// Empties the focused field.
fn emptied(form: &mut TagForm) {
    press(form, &["ctrl-u"]);
}

fn draw(form: &TagForm, width: u16, height: u16) -> String {
    let world = World::new();
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal
        .draw(|frame| form.render(frame, frame.area(), &world.ctx()))
        .unwrap();
    describe(terminal.backend().buffer())
}

#[test]
fn changed_emptied_and_multiple_fields_are_marked() {
    let mut track = track_form();
    go_to(&mut track, TagField::TrackTotal);
    typed(&mut track, "5");
    go_to(&mut track, TagField::DiscNumber);
    emptied(&mut track);
    go_to(&mut track, TagField::TrackNumber);
    insta::assert_snapshot!("tag_form_track", draw(&track, 70, 18));

    let mut album = album_form();
    go_to(&mut album, TagField::DiscTotal);
    typed(&mut album, "2");
    go_to(&mut album, TagField::Genre);
    typed(&mut album, "Progressive Rock");
    insta::assert_snapshot!("tag_form_album", draw(&album, 70, 14));
}

#[test]
fn ctrl_o_puts_a_field_back() {
    let mut form = album_form();
    typed(&mut form, " (Remastered)");
    assert_eq!(form.changes(), 1);
    press(&mut form, &["ctrl-o"]);
    assert_eq!(form.changes(), 0);

    // A `multiple values` field typed in, then emptied, is a removal until it's put back.
    go_to(&mut form, TagField::Genre);
    typed(&mut form, "Rock");
    emptied(&mut form);
    assert!(form.fields[3].removed());
    press(&mut form, &["ctrl-o"]);
    assert_eq!(form.changes(), 0);
    assert_eq!(form.fields[3].placeholder(), "multiple values");
}

#[test]
fn moving_wraps_around() {
    let mut form = album_form();
    assert_eq!(form.focused(), Some(TagField::Album));
    press(&mut form, &["up"]);
    assert_eq!(form.focused(), Some(TagField::DiscTotal));
    press(&mut form, &["tab"]);
    assert_eq!(form.focused(), Some(TagField::Album));
    press(&mut form, &["shift-tab"]);
    assert_eq!(form.focused(), Some(TagField::DiscTotal));
    press(&mut form, &["down", "down"]);
    assert_eq!(form.focused(), Some(TagField::AlbumArtist));
}

#[test]
fn a_bad_number_is_refused_with_the_cursor_on_it() {
    let mut form = track_form();
    go_to(&mut form, TagField::Year);
    emptied(&mut form);
    typed(&mut form, "10000");
    go_to(&mut form, TagField::TrackTotal);
    typed(&mut form, "twelve");
    go_to(&mut form, TagField::Title);
    assert_eq!(press(&mut form, &["enter"]), FormAnswer::Open);
    assert_eq!(form.focused(), Some(TagField::TrackTotal));
    let out = draw(&form, 70, 18);
    assert!(
        out.contains("Track total must be a whole number from 1, not \"twelve\""),
        "{out}"
    );

    // Editing the field takes the line away; the year is refused next.
    emptied(&mut form);
    typed(&mut form, "0");
    assert!(!draw(&form, 70, 18).contains("must be"));
    assert_eq!(press(&mut form, &["enter"]), FormAnswer::Open);
    assert_eq!(form.focused(), Some(TagField::TrackTotal), "0 is refused");
    emptied(&mut form);
    typed(&mut form, "12");
    assert_eq!(press(&mut form, &["enter"]), FormAnswer::Open);
    assert_eq!(form.focused(), Some(TagField::Year));
    assert!(draw(&form, 70, 18).contains("Year must be a year from 1 to 9999"));
    for bad in ["+12", "1.5", "-3"] {
        go_to(&mut form, TagField::TrackTotal);
        emptied(&mut form);
        typed(&mut form, bad);
        press(&mut form, &["enter"]);
        assert_eq!(form.focused(), Some(TagField::TrackTotal), "{bad}");
    }
}

#[test]
fn only_changed_fields_make_edits() {
    let mut form = album_form();
    // Spacing alone isn't a change.
    go_to(&mut form, TagField::AlbumArtist);
    typed(&mut form, "  ");
    go_to(&mut form, TagField::Year);
    emptied(&mut form);
    go_to(&mut form, TagField::Genre);
    typed(&mut form, "Progressive Rock;Rock ; ");
    go_to(&mut form, TagField::DiscTotal);
    typed(&mut form, " 02");
    assert_eq!(form.changes(), 3);
    assert_eq!(
        press(&mut form, &["enter"]),
        FormAnswer::Save(vec![
            TagEdit::remove(TagField::Year),
            TagEdit::set(TagField::Genre, ["Progressive Rock", "Rock"]),
            TagEdit::set(TagField::DiscTotal, ["2"]),
        ])
    );

    // A genre also splits on a spaced slash, as sap shows genres; an artist doesn't.
    let mut form = track_form();
    go_to(&mut form, TagField::Genre);
    emptied(&mut form);
    typed(&mut form, "Rock / Hip-Hop/Rap; Soul");
    go_to(&mut form, TagField::Artist);
    emptied(&mut form);
    typed(&mut form, "Earth, Wind & Fire / The Emotions");
    let FormAnswer::Save(edits) = press(&mut form, &["enter"]) else {
        panic!("not saved");
    };
    assert_eq!(
        edits,
        [
            TagEdit::set(TagField::Artist, ["Earth, Wind & Fire / The Emotions"]),
            TagEdit::set(TagField::Genre, ["Rock", "Hip-Hop/Rap", "Soul"]),
        ]
    );
    let mut form = track_form();
    go_to(&mut form, TagField::Genre);
    emptied(&mut form);
    typed(&mut form, "Progressive Rock;Rock");
    assert_eq!(form.changes(), 0, "the same genres, written another way");

    // A title isn't split; a track total left `multiple values` makes no edit.
    let mut form = track_form();
    emptied(&mut form);
    typed(&mut form, "Dogs; Live");
    let FormAnswer::Save(edits) = press(&mut form, &["enter"]) else {
        panic!("not saved");
    };
    assert_eq!(edits, [TagEdit::set(TagField::Title, ["Dogs; Live"])]);
    assert_eq!(
        album_form().fields[4].edit(),
        Ok(None),
        "multiple values left alone"
    );

    // Nothing changed: `⏎` just closes.
    assert_eq!(press(&mut album_form(), &["enter"]), FormAnswer::Cancelled);
    let removed = |form: &mut TagForm| {
        emptied(form);
        let FormAnswer::Save(edits) = press(form, &["enter"]) else {
            panic!("not saved");
        };
        edits
    };
    let mut form = album_form();
    go_to(&mut form, TagField::TrackTotal);
    typed(&mut form, "x");
    assert_eq!(
        removed(&mut form)[0].change,
        TagChange::Remove,
        "a multiple field emptied"
    );
}

#[test]
fn esc_asks_only_when_something_changed() {
    assert_eq!(press(&mut track_form(), &["esc"]), FormAnswer::Cancelled);

    let mut form = track_form();
    typed(&mut form, "!");
    go_to(&mut form, TagField::Year);
    typed(&mut form, "0");
    assert_eq!(press(&mut form, &["esc"]), FormAnswer::Open);
    assert_eq!(form.context(), KeyContext::Confirm);
    let out = draw(&form, 70, 18);
    assert!(out.contains("Discard 2 changes?"), "{out}");
    // Typing doesn't reach the fields while it asks; `n` goes back to them as they were.
    form.key(KeyChord::char('x'));
    assert_eq!(press(&mut form, &["n"]), FormAnswer::Open);
    assert_eq!(form.context(), KeyContext::TagForm);
    assert_eq!(form.changes(), 2);
    assert_eq!(form.focused(), Some(TagField::Year));
    assert_eq!(press(&mut form, &["esc", "y"]), FormAnswer::Cancelled);
}

#[test]
fn the_footer_counts_changes_and_files() {
    let reach = |tracks, files| Reach { tracks, files }.describe();
    assert_eq!(reach(1, 1), "writes 1 file");
    assert_eq!(reach(1, 2), "writes 2 files (1 copy)");
    assert_eq!(reach(1, 3), "writes 3 files (2 copies)");
    assert_eq!(reach(26, 26), "writes 26 tracks");
    assert_eq!(reach(26, 52), "writes 26 tracks (52 files)");
    let mut form = track_form();
    assert_eq!(form.footer(), "No changes");
    typed(&mut form, "!");
    assert_eq!(form.footer(), "1 change · writes 2 files (1 copy)");
}

#[test]
fn a_long_heading_keeps_its_end() {
    let out = draw(&track_form(), 40, 18);
    let heading = out.lines().nth(1).unwrap();
    assert!(heading.contains('…'), "{heading}");
    assert!(heading.contains("02 Dogs.flac"), "{heading}");
}
