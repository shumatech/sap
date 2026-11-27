// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::borrow::Cow;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

use lofty::file::TaggedFileExt as _;
use lofty::id3::v1::GENRES;
use lofty::id3::v2::{Frame, FrameId, Id3v2Tag, PrivateFrame};
use lofty::ogg::OggPictureStorage as _;
use lofty::tag::{Accessor as _, ItemValue, TagExt as _, TagItem};
use sap_core::model::Track;
use tempfile::TempDir;

use super::*;
use crate::tags::TagReader;

/// The formats sap plays, each a fixture with every field tagged. `id3-chunk.wav` is a WAV with
/// an ID3v2.3 chunk; `same-song.wav` has RIFF INFO only, so its edits make a new ID3v2 tag.
const FORMATS: [&str; 9] = [
    "audio/same-song.flac",
    "audio/same-song.opus",
    "audio/same-song.ogg",
    "audio/same-song-aac.m4a",
    "audio/same-song-alac.m4a",
    "audio/same-song-320.mp3",
    "audio/same-song.aiff",
    "audio/id3-chunk.wav",
    "audio/same-song.wav",
];

/// A copy of `fixture` in `dir`.
fn copy(dir: &TempDir, fixture: &str) -> PathBuf {
    let path = dir.path().join(fixture.rsplit('/').next().unwrap());
    fs::copy(sap_fixtures::path(fixture), &path).unwrap();
    path
}

fn read(path: &Path) -> Track {
    TagReader::new()
        .read(path)
        .unwrap_or_else(|error| panic!("{}: {error:?}", path.display()))
}

/// `after` as read, checked against `expected`. Opus's bitrate is worked out from the file's
/// size, which a bigger tag changes by a kbps or so.
fn assert_read(path: &Path, mut expected: Track, fixture: &str) {
    let after = read(path);
    if expected.audio.codec == sap_core::model::Codec::Opus {
        let (was, now) = (expected.audio.bitrate_kbps, after.audio.bitrate_kbps);
        assert!(
            was.zip(now)
                .is_some_and(|(was, now)| was.abs_diff(now) <= 2),
            "{fixture}"
        );
        expected.audio.bitrate_kbps = now;
    }
    assert_eq!(after, expected, "{fixture}");
}

fn write(path: &Path, edits: &[TagEdit]) {
    TagWriter::new()
        .write(path, edits)
        .unwrap_or_else(|error| panic!("{}: {error:?}", path.display()));
}

/// Every field set, the artist and genre to two values each.
fn every_field() -> Vec<TagEdit> {
    vec![
        TagEdit::set(TagField::Title, ["Edited Title"]),
        TagEdit::set(TagField::Artist, ["First", "Second"]),
        TagEdit::set(TagField::AlbumArtist, ["Edited Album Artist"]),
        TagEdit::set(TagField::Album, ["Edited Album"]),
        TagEdit::set(TagField::Edition, ["Edited Edition"]),
        TagEdit::set(TagField::Genre, ["Rock", "Blues"]),
        TagEdit::set(TagField::TrackNumber, ["7"]),
        TagEdit::set(TagField::TrackTotal, ["9"]),
        TagEdit::set(TagField::DiscNumber, ["2"]),
        TagEdit::set(TagField::DiscTotal, ["3"]),
    ]
}

#[test]
fn every_field_is_written_in_every_format() {
    let dir = tempfile::tempdir().unwrap();
    for fixture in FORMATS {
        let path = copy(&dir, fixture);
        let mut expected = read(&path);
        write(&path, &every_field());
        expected.title = Some("Edited Title".to_owned());
        expected.artist = Some("First; Second".to_owned());
        expected.artists = vec!["First".to_owned(), "Second".to_owned()];
        expected.album_artist = Some("Edited Album Artist".to_owned());
        expected.album = Some("Edited Album".to_owned());
        expected.edition = Some("Edited Edition".to_owned());
        expected.genres = vec!["Rock".to_owned(), "Blues".to_owned()];
        (expected.track_no, expected.track_total) = (Some(7), Some(9));
        (expected.disc_no, expected.disc_total) = (Some(2), Some(3));
        assert_read(&path, expected, fixture);
    }
}

#[test]
fn every_field_is_removed_in_every_format() {
    let dir = tempfile::tempdir().unwrap();
    // `same-song.aiff`'s text chunk and `same-song.wav`'s RIFF INFO go too, or the reader would
    // fall back to them.
    for fixture in FORMATS {
        let path = copy(&dir, fixture);
        let mut expected = read(&path);
        let fields = every_field().into_iter().map(|edit| edit.field);
        write(&path, &fields.map(TagEdit::remove).collect::<Vec<_>>());
        expected.title = None;
        expected.artist = None;
        expected.artists = Vec::new();
        expected.album_artist = None;
        expected.album = None;
        expected.edition = None;
        expected.genres = Vec::new();
        (expected.track_no, expected.track_total) = (None, None);
        (expected.disc_no, expected.disc_total) = (None, None);
        assert_read(&path, expected, fixture);
    }
}

#[test]
fn a_number_and_its_total_are_removed_apart() {
    let dir = tempfile::tempdir().unwrap();
    for fixture in &FORMATS[..8] {
        let path = copy(&dir, fixture);
        write(
            &path,
            &[
                TagEdit::set(TagField::TrackNumber, ["4"]),
                TagEdit::set(TagField::TrackTotal, ["5"]),
                TagEdit::set(TagField::DiscNumber, ["2"]),
                TagEdit::set(TagField::DiscTotal, ["3"]),
            ],
        );
        write(
            &path,
            &[
                TagEdit::remove(TagField::TrackNumber),
                TagEdit::remove(TagField::DiscTotal),
            ],
        );
        let track = read(&path);
        assert_eq!(
            (track.track_no, track.track_total),
            (None, Some(5)),
            "{fixture}"
        );
        assert_eq!(
            (track.disc_no, track.disc_total),
            (Some(2), None),
            "{fixture}"
        );
    }
}

#[test]
fn a_file_without_tags_gets_them() {
    let dir = tempfile::tempdir().unwrap();
    for fixture in ["audio/no-tags.mp3", "audio/no-tags.flac"] {
        let path = copy(&dir, fixture);
        write(&path, &[TagEdit::set(TagField::Title, ["New"])]);
        assert_eq!(read(&path).title.as_deref(), Some("New"), "{fixture}");
    }
}

#[test]
fn comments_composers_pictures_and_unknown_frames_survive() {
    let dir = tempfile::tempdir().unwrap();
    for fixture in [
        "audio/same-song-320.mp3",
        "audio/same-song.flac",
        "audio/same-song-aac.m4a",
        "audio/same-song.opus",
    ] {
        let path = copy(&dir, fixture);
        let mut file = lofty::read_from_path(&path).unwrap();
        let tag = file.primary_tag_mut().unwrap();
        tag.set_comment("A comment".to_owned());
        assert!(tag.insert_text(ItemKey::Composer, "A composer".to_owned()));
        let pictures = tag.pictures().to_vec();
        // Every one but the Opus file has a cover.
        assert_eq!(
            pictures.is_empty(),
            fixture == "audio/same-song.opus",
            "{fixture}"
        );
        file.save_to_path(&path, WriteOptions::default()).unwrap();

        write(&path, &[TagEdit::set(TagField::Title, ["Edited"])]);
        let file = lofty::read_from_path(&path).unwrap();
        let tag = file.primary_tag().unwrap();
        assert_eq!(tag.title().as_deref(), Some("Edited"), "{fixture}");
        assert_eq!(tag.comment().as_deref(), Some("A comment"), "{fixture}");
        assert_eq!(
            tag.get_string(ItemKey::Composer),
            Some("A composer"),
            "{fixture}"
        );
        assert_eq!(tag.pictures(), pictures.as_slice(), "{fixture}");
    }

    // A frame lofty's generic tag has no key for.
    let path = copy(&dir, "audio/same-song-128.mp3");
    let private = || {
        Frame::Private(PrivateFrame::new(
            "sap.example",
            Cow::Borrowed(&b"\x00\x01\x02"[..]),
        ))
    };
    let mut audio =
        MpegFile::read_from(&mut File::open(&path).unwrap(), ParseOptions::new()).unwrap();
    let mut tag = audio.remove_id3v2().unwrap_or_default();
    tag.insert(private());
    audio.set_id3v2(tag);
    audio.save_to_path(&path, WriteOptions::default()).unwrap();
    write(&path, &[TagEdit::set(TagField::Title, ["Edited"])]);
    let tag = id3v2(&path);
    assert_eq!(
        tag.get(&FrameId::Valid(Cow::Borrowed("PRIV"))),
        Some(&private())
    );
}

/// The ID3v2 tag of an MP3 or WAV file.
fn id3v2(path: &Path) -> Id3v2Tag {
    let mut file = File::open(path).unwrap();
    let tag = if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"))
    {
        WavFile::read_from(&mut file, ParseOptions::new())
            .unwrap()
            .remove_id3v2()
    } else {
        MpegFile::read_from(&mut file, ParseOptions::new())
            .unwrap()
            .remove_id3v2()
    };
    tag.unwrap()
}

#[test]
fn an_id3v2_tag_keeps_its_version() {
    let dir = tempfile::tempdir().unwrap();
    // A 2.3 chunk, as most taggers write one in a WAV.
    let wav = copy(&dir, "audio/id3-chunk.wav");
    assert_eq!(id3v2(&wav).original_version(), Id3v2Version::V3);
    write(&wav, &[TagEdit::set(TagField::Title, ["Edited"])]);
    assert_eq!(id3v2(&wav).original_version(), Id3v2Version::V3);
    assert_eq!(read(&wav).title.as_deref(), Some("Edited"));

    // An MP3 saved as 2.3, and one left at 2.4.
    let mp3 = copy(&dir, "audio/same-song-320.mp3");
    let file = lofty::read_from_path(&mp3).unwrap();
    file.save_to_path(&mp3, WriteOptions::new().use_id3v23(true))
        .unwrap();
    let modern = copy(&dir, "audio/same-song-128.mp3");
    for (path, version) in [(mp3, Id3v2Version::V3), (modern, Id3v2Version::V4)] {
        assert_eq!(id3v2(&path).original_version(), version);
        write(&path, &every_field());
        assert_eq!(id3v2(&path).original_version(), version);
        let track = read(&path);
        assert_eq!(track.title.as_deref(), Some("Edited Title"));
        assert_eq!((track.track_no, track.track_total), (Some(7), Some(9)));
    }
}

#[test]
fn credits_in_step_with_the_artist_follow_it() {
    let dir = tempfile::tempdir().unwrap();
    let credit = |path: &Path, artists: &[&str]| {
        let mut file = lofty::read_from_path(path).unwrap();
        let tag = file.primary_tag_mut().unwrap();
        tag.remove_key(ItemKey::TrackArtists);
        for artist in artists {
            tag.push(TagItem::new(
                ItemKey::TrackArtists,
                ItemValue::Text((*artist).to_owned()),
            ));
        }
        file.save_to_path(path, WriteOptions::default()).unwrap();
    };
    // `multi-value.flac` has two ARTIST values; credit the same two.
    let same = copy(&dir, "audio/multi-value.flac");
    let artists = read(&same).artists;
    credit(
        &same,
        &artists.iter().map(String::as_str).collect::<Vec<_>>(),
    );
    write(&same, &[TagEdit::set(TagField::Artist, ["Solo"])]);
    let track = read(&same);
    assert_eq!(track.artist.as_deref(), Some("Solo"));
    assert_eq!(track.artists, ["Solo"]);

    // Credits of their own stay.
    let apart = copy(&dir, "audio/same-song.flac");
    credit(&apart, &["Fixture Artist", "Guest"]);
    write(&apart, &[TagEdit::set(TagField::Artist, ["Renamed"])]);
    let track = read(&apart);
    assert_eq!(track.artist.as_deref(), Some("Renamed"));
    assert_eq!(track.artists, ["Fixture Artist", "Guest"]);

    // And can be edited.
    write(
        &apart,
        &[TagEdit::set(TagField::Artists, ["Renamed", "Guest"])],
    );
    assert_eq!(read(&apart).artists, ["Renamed", "Guest"]);
}

#[test]
fn a_failed_write_leaves_the_file_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let path = copy(&dir, "audio/same-song.flac");
    let bytes = fs::read(&path).unwrap();
    let edits = [TagEdit::set(TagField::Title, ["Edited"])];
    let set_mode = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };
    let listing = || {
        let mut names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        names
    };

    // A read-only file: its copy is read-only too.
    set_mode(&path, 0o444);
    let error = TagWriter::new().write(&path, &edits).unwrap_err();
    assert!(
        matches!(&error, TagWriteError::Io { path: at, .. } if at == &path),
        "{error:?}"
    );
    set_mode(&path, 0o644);
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(listing(), ["same-song.flac"], "no copy left behind");

    // A read-only directory: a tag that doesn't fit can't be written, since no copy can be made.
    // One that fits can.
    set_mode(dir.path(), 0o555);
    let too_big = [TagEdit::set(TagField::Title, ["x".repeat(10_000)])];
    let result = TagWriter::new().write(&path, &too_big);
    let fits = TagWriter::new().write(&path, &edits);
    set_mode(dir.path(), 0o755);
    assert!(
        matches!(&result, Err(TagWriteError::Io { path: at, .. }) if at == &path),
        "{result:?}"
    );
    fits.unwrap();
    assert_eq!(read(&path).title.as_deref(), Some("Edited"));
    assert_eq!(listing(), ["same-song.flac"]);
    fs::write(&path, &bytes).unwrap();

    // Not audio.
    let text = dir.path().join("notes.flac");
    fs::write(&text, "not audio").unwrap();
    let result = TagWriter::new().write(&text, &edits);
    assert!(
        matches!(result, Err(TagWriteError::Unsupported { .. })),
        "{result:?}"
    );
    assert_eq!(fs::read(&text).unwrap(), b"not audio");
    assert_eq!(listing(), ["notes.flac", "same-song.flac"]);
}

#[test]
fn no_edits_write_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = copy(&dir, "audio/same-song.flac");
    let before = fs::metadata(&path).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(10));
    write(&path, &[]);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
}

#[test]
fn the_copy_keeps_the_files_permissions() {
    let dir = tempfile::tempdir().unwrap();
    let path = copy(&dir, "audio/same-song.flac");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    // Too big for its padding, so it's written through a copy.
    let ino = fs::metadata(&path).unwrap().ino();
    write(
        &path,
        &[TagEdit::set(TagField::Title, ["x".repeat(10_000)])],
    );
    assert_ne!(fs::metadata(&path).unwrap().ino(), ino);
    let mode = fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o640);
}

/// How the writer reads a file: as written, strictly.
fn as_written() -> ParseOptions {
    ParseOptions::new()
        .parsing_mode(ParsingMode::Strict)
        .implicit_conversions(false)
}

/// Every item of every tag in a file, one string each: ID3v2 frames and MP4 atoms sorted (their
/// order means nothing), Vorbis comments in order, other tags whole.
fn items(path: &Path) -> Vec<String> {
    let mut file = File::open(path).unwrap();
    let file_type = Probe::new(BufReader::new(&mut file))
        .guess_file_type()
        .unwrap()
        .file_type();
    file.rewind().unwrap();
    let mut reader = BufReader::new(file);
    let options = as_written();
    let id3v2 = |tag: Option<&Id3v2Tag>| -> Vec<String> {
        let mut frames: Vec<String> = tag
            .into_iter()
            .flat_map(|tag| tag.iter())
            .map(|frame| format!("{frame:?}"))
            .collect();
        frames.sort();
        frames.extend(tag.map(|tag| format!("version {:?}", tag.original_version())));
        frames
    };
    let vorbis = |tag: &lofty::ogg::tag::VorbisComments| -> Vec<String> {
        let mut items = vec![format!("vendor {:?}", tag.vendor())];
        items.extend(tag.items().map(|item| format!("{item:?}")));
        items.extend(tag.pictures().iter().map(|picture| format!("{picture:?}")));
        items
    };
    match file_type {
        Some(FileType::Mpeg) => {
            let audio = MpegFile::read_from(&mut reader, options).unwrap();
            let mut items = id3v2(audio.id3v2());
            items.push(format!("{:?} {:?}", audio.id3v1(), audio.ape()));
            items
        }
        Some(FileType::Wav) => {
            let audio = WavFile::read_from(&mut reader, options).unwrap();
            let mut items = id3v2(audio.id3v2());
            items.push(format!("{:?}", audio.riff_info()));
            items
        }
        Some(FileType::Aiff) => {
            let audio = AiffFile::read_from(&mut reader, options).unwrap();
            let mut items = id3v2(audio.id3v2());
            items.push(format!("{:?}", audio.text_chunks()));
            items
        }
        Some(FileType::Flac) => {
            let audio = FlacFile::read_from(&mut reader, options).unwrap();
            let mut items = id3v2(audio.id3v2());
            items.extend(audio.vorbis_comments().map(vorbis).unwrap_or_default());
            items.extend(
                audio
                    .pictures()
                    .iter()
                    .map(|picture| format!("{picture:?}")),
            );
            items
        }
        Some(FileType::Opus) => vorbis(
            OpusFile::read_from(&mut reader, options)
                .unwrap()
                .vorbis_comments(),
        ),
        Some(FileType::Vorbis) => vorbis(
            VorbisFile::read_from(&mut reader, options)
                .unwrap()
                .vorbis_comments(),
        ),
        Some(FileType::Mp4) => {
            let audio = Mp4File::read_from(&mut reader, options).unwrap();
            let mut atoms: Vec<String> = audio
                .ilst()
                .into_iter()
                .flat_map(IntoIterator::into_iter)
                .map(|atom| format!("{atom:?}"))
                .collect();
            atoms.sort();
            atoms
        }
        other => panic!("{}: {other:?}", path.display()),
    }
}

#[test]
fn an_edit_that_changes_nothing_leaves_every_item_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let mut fixtures: Vec<PathBuf> = fs::read_dir(sap_fixtures::path("audio"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    fixtures.sort();
    assert!(fixtures.len() > 20);
    for fixture in fixtures {
        let name = fixture.file_name().unwrap().to_string_lossy().into_owned();
        if name == "same-song.wav" {
            // Its tags are RIFF INFO only, so any edit makes the ID3v2 tag (step 53c).
            continue;
        }
        let path = copy(&dir, &format!("audio/{name}"));
        let before = items(&path);
        let track = read(&path);
        let same = |field, value: Option<&str>| match value {
            Some(value) => TagEdit::set(field, [value]),
            None => TagEdit::remove(field),
        };
        write(
            &path,
            &[
                same(TagField::Title, track.title.as_deref()),
                same(TagField::Album, track.album.as_deref()),
            ],
        );
        let after = items(&path);
        // lofty writes no Vorbis comment block for no comments, so a block that held only the
        // encoder's name (`no-tags.flac`'s) goes.
        let vendor_only = before.len() == 1 && before[0].starts_with("vendor ");
        if !(vendor_only && after.is_empty()) {
            assert_eq!(after, before, "{name}");
        }
    }
}

#[test]
fn a_vorbis_number_with_its_total_keeps_its_form_until_edited() {
    let dir = tempfile::tempdir().unwrap();
    // `TRACKNUMBER=1/3` and `DISCNUMBER=1/1`, as ffmpeg writes them.
    let path = copy(&dir, "audio/same-song.ogg");
    let comments = |path: &Path| -> Vec<(String, String)> {
        let audio = VorbisFile::read_from(&mut File::open(path).unwrap(), as_written()).unwrap();
        audio
            .vorbis_comments()
            .items()
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect()
    };
    let has = |path: &Path, key: &str, value: &str| {
        comments(path)
            .iter()
            .any(|(k, v)| k.eq_ignore_ascii_case(key) && v == value)
    };
    assert!(has(&path, "TRACKNUMBER", "1/3"));
    write(&path, &[TagEdit::set(TagField::Title, ["Edited"])]);
    assert!(has(&path, "TRACKNUMBER", "1/3"), "{:?}", comments(&path));
    assert!(has(&path, "title", "Edited"), "the name keeps its spelling");

    write(&path, &[TagEdit::set(TagField::TrackTotal, ["5"])]);
    let track = read(&path);
    assert_eq!((track.track_no, track.track_total), (Some(1), Some(5)));
    write(&path, &[TagEdit::remove(TagField::DiscTotal)]);
    let track = read(&path);
    assert_eq!(
        (track.disc_no, track.disc_total),
        (Some(1), None),
        "{:?}",
        comments(&path)
    );
}

#[test]
fn a_new_genre_replaces_an_mp4_numbered_genre() {
    use lofty::mp4::{Atom, AtomData, AtomIdent};

    let dir = tempfile::tempdir().unwrap();
    let path = copy(&dir, "audio/same-song-aac.m4a");
    // Genre 18 of the ID3 list, Rock, in the old numbered atom, with no `©gen`.
    let mut audio = Mp4File::read_from(&mut File::open(&path).unwrap(), as_written()).unwrap();
    let mut ilst = audio.remove_ilst().unwrap();
    ilst.remove(&AtomIdent::Fourcc(*b"\xa9gen")).for_each(drop);
    ilst.insert(Atom::new(
        AtomIdent::Fourcc(*b"gnre"),
        AtomData::Unknown {
            code: lofty::mp4::DataType::Reserved,
            data: vec![0, 18],
        },
    ));
    audio.set_ilst(ilst);
    audio.save_to_path(&path, WriteOptions::default()).unwrap();
    assert_eq!(read(&path).genres, ["Rock"]);

    let numbered = |path: &Path| {
        let audio = Mp4File::read_from(&mut File::open(path).unwrap(), as_written()).unwrap();
        audio
            .ilst()
            .is_some_and(|ilst| ilst.get(&AtomIdent::Fourcc(*b"gnre")).is_some())
    };
    assert!(numbered(&path));
    let removed = dir.path().join("removed.m4a");
    fs::copy(&path, &removed).unwrap();

    write(&path, &[TagEdit::set(TagField::Genre, ["Jazz"])]);
    assert_eq!(read(&path).genres, ["Jazz"]);
    assert!(!numbered(&path));
    // Removing the genre removes the numbered one too, or it would read as Rock again.
    write(&removed, &[TagEdit::remove(TagField::Genre)]);
    assert_eq!(read(&removed).genres, Vec::<String>::new());
    assert!(!numbered(&removed));
}

/// An MP3 with `tag` (an ID3v2 tag's bytes) in front of `no-tags.mp3`'s audio.
fn mp3_with(dir: &TempDir, name: &str, tag: &[u8]) -> PathBuf {
    let path = dir.path().join(name);
    let mut bytes = tag.to_vec();
    bytes.extend(fs::read(sap_fixtures::path("audio/no-tags.mp3")).unwrap());
    fs::write(&path, bytes).unwrap();
    path
}

/// An ID3v2 header for `version` and a body of `size` bytes (synchsafe).
fn id3_header(version: u8, size: usize) -> Vec<u8> {
    let size = u32::try_from(size).unwrap();
    let mut header = vec![b'I', b'D', b'3', version, 0, 0];
    header.extend(
        (0..4)
            .rev()
            .map(|shift| u8::try_from((size >> (7 * shift)) & 0x7F).unwrap()),
    );
    header
}

#[test]
fn an_id3v2_2_tag_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    // `TT2`, a 2.2 title frame: a three-letter id and a three-byte size.
    let mut frame = b"TT2\x00\x00\x05\x00Old!".to_vec();
    frame.truncate(11);
    let mut tag = id3_header(2, frame.len());
    tag.extend(&frame);
    let path = mp3_with(&dir, "old.mp3", &tag);
    let bytes = fs::read(&path).unwrap();
    let result = TagWriter::new().write(&path, &[TagEdit::set(TagField::Title, ["New"])]);
    assert!(
        matches!(result, Err(TagWriteError::Unsupported { .. })),
        "{result:?}"
    );
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn a_file_read_only_by_skipping_whats_broken_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    // A 2.4 frame whose id isn't one (`T!T2`) before a good title: lofty skips it unless strict.
    let mut body = Vec::new();
    for (id, text) in [
        (b"T!T2", b"\x03bad".as_slice()),
        (b"TIT2", b"\x03Good".as_slice()),
    ] {
        body.extend(id);
        body.extend(id3_header(4, text.len())[6..].iter());
        body.extend([0, 0]);
        body.extend(text);
    }
    let mut tag = id3_header(4, body.len());
    tag.extend(&body);
    let path = mp3_with(&dir, "broken.mp3", &tag);
    assert_eq!(
        read(&path).title.as_deref(),
        Some("Good"),
        "the reader takes what it can"
    );
    let bytes = fs::read(&path).unwrap();
    let result = TagWriter::new().write(&path, &[TagEdit::set(TagField::Title, ["New"])]);
    assert!(
        matches!(result, Err(TagWriteError::Parse { .. })),
        "{result:?}"
    );
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn a_number_that_isnt_one_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = copy(&dir, "audio/same-song.flac");
    let bytes = fs::read(&path).unwrap();
    let result = TagWriter::new().write(&path, &[TagEdit::set(TagField::TrackNumber, ["A1"])]);
    assert!(
        matches!(&result, Err(TagWriteError::NotANumber { field: TagField::TrackNumber, value, .. }) if value == "A1"),
        "{result:?}"
    );
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

/// A copy of `fixture` with `change` made to it through lofty, as another tagger would.
fn tagged(
    dir: &TempDir,
    fixture: &str,
    change: impl FnOnce(&mut lofty::file::TaggedFile),
) -> PathBuf {
    let path = copy(dir, fixture);
    let mut file = lofty::read_from_path(&path).unwrap();
    change(&mut file);
    file.save_to_path(&path, WriteOptions::default()).unwrap();
    path
}

#[test]
fn a_year_is_written_and_removed_in_every_format() {
    let dir = tempfile::tempdir().unwrap();
    for fixture in FORMATS {
        let path = copy(&dir, fixture);
        write(&path, &[TagEdit::set(TagField::Year, ["1999"])]);
        assert_eq!(read(&path).year, Some(1999), "{fixture}");
        write(&path, &[TagEdit::remove(TagField::Year)]);
        assert_eq!(read(&path).year, None, "{fixture}");
    }
    for fixture in ["audio/no-tags.mp3", "audio/no-tags.flac"] {
        let path = copy(&dir, fixture);
        write(&path, &[TagEdit::set(TagField::Year, ["1977"])]);
        assert_eq!(
            read(&path).year,
            Some(1977),
            "{fixture}: a new recording date"
        );
    }
    let path = copy(&dir, "audio/same-song.flac");
    let result = TagWriter::new().write(&path, &[TagEdit::set(TagField::Year, ["10000"])]);
    assert!(
        matches!(result, Err(TagWriteError::NotANumber { .. })),
        "{result:?}"
    );
}

#[test]
fn a_full_date_keeps_its_day_unless_its_year_changes() {
    let dir = tempfile::tempdir().unwrap();
    let date = |path: &Path| -> Vec<String> {
        let audio = FlacFile::read_from(&mut File::open(path).unwrap(), as_written()).unwrap();
        audio
            .vorbis_comments()
            .unwrap()
            .items()
            .filter(|(key, _)| key.eq_ignore_ascii_case("DATE"))
            .map(|(_, value)| value.to_owned())
            .collect()
    };
    // `date=2001-08-27`.
    let path = copy(&dir, "audio/unicode.flac");
    write(&path, &[TagEdit::set(TagField::Year, ["2001"])]);
    assert_eq!(date(&path), ["2001-08-27"]);
    write(&path, &[TagEdit::set(TagField::Year, ["1999"])]);
    assert_eq!(date(&path), ["1999"]);
}

#[test]
fn only_the_date_the_year_is_read_from_gets_it() {
    let dir = tempfile::tempdir().unwrap();
    let dates = |path: &Path| -> [Option<String>; 2] {
        let file = lofty::read_from_path(path).unwrap();
        let tag = file.primary_tag().unwrap();
        [ItemKey::OriginalReleaseDate, ItemKey::RecordingDate]
            .map(|key| tag.get_string(key).map(str::to_owned))
    };
    for fixture in [
        "audio/same-song.flac",
        "audio/same-song-320.mp3",
        "audio/same-song-aac.m4a",
    ] {
        // An original release date, which the reader takes before the recording date.
        let path = tagged(&dir, fixture, |file| {
            let tag = file.primary_tag_mut().unwrap();
            assert!(tag.insert_text(ItemKey::OriginalReleaseDate, "1970".to_owned()));
        });
        let [_, recorded] = dates(&path);
        assert!(recorded.is_some(), "{fixture}");
        assert_eq!(read(&path).year, Some(1970), "{fixture}");

        write(&path, &[TagEdit::set(TagField::Year, ["1999"])]);
        let [original, after] = dates(&path);
        assert!(
            original
                .as_deref()
                .is_some_and(|date| date.starts_with("1999")),
            "{fixture}: {original:?}"
        );
        assert_eq!(after, recorded, "{fixture}: the recording date stays");
        assert_eq!(read(&path).year, Some(1999), "{fixture}");

        write(&path, &[TagEdit::remove(TagField::Year)]);
        assert_eq!(dates(&path), [None, None], "{fixture}");
        assert_eq!(read(&path).year, None, "{fixture}");
    }
}

/// The ID3v2 tag of a WAV file as the writer reads it, 2.3 frames as they are.
fn id3v2_as_written(path: &Path) -> Id3v2Tag {
    WavFile::read_from(&mut File::open(path).unwrap(), as_written())
        .unwrap()
        .remove_id3v2()
        .unwrap()
}

#[test]
fn an_id3v2_3_year_stays_a_2_3_frame() {
    let dir = tempfile::tempdir().unwrap();
    let path = copy(&dir, "audio/id3-chunk.wav");
    let ids = |path: &Path| -> Vec<String> {
        id3v2_as_written(path)
            .iter()
            .map(|frame| frame.id_str().to_owned())
            .collect()
    };
    assert!(ids(&path).contains(&"TYER".to_owned()), "{:?}", ids(&path));
    write(&path, &[TagEdit::set(TagField::Year, ["1999"])]);
    let after = ids(&path);
    assert!(
        after.contains(&"TYER".to_owned()) && !after.contains(&"TDRC".to_owned()),
        "{after:?}"
    );
    assert_eq!(id3v2(&path).original_version(), Id3v2Version::V3);
    assert_eq!(read(&path).year, Some(1999));

    // A full 2.3 date is `TYER` and `TDAT` (day and month): the day stays with its year only.
    let file = lofty::read_from_path(&path).unwrap();
    let mut tag = file.primary_tag().unwrap().clone();
    tag.insert_text(ItemKey::RecordingDate, "1977-01-23".to_owned());
    tag.save_to_path(&path, WriteOptions::new().use_id3v23(true))
        .unwrap();
    assert!(ids(&path).contains(&"TDAT".to_owned()), "{:?}", ids(&path));
    write(&path, &[TagEdit::set(TagField::Year, ["1977"])]);
    assert!(ids(&path).contains(&"TDAT".to_owned()), "{:?}", ids(&path));
    write(&path, &[TagEdit::set(TagField::Year, ["1999"])]);
    let after = ids(&path);
    assert!(
        after.contains(&"TYER".to_owned()) && !after.contains(&"TDAT".to_owned()),
        "{after:?}"
    );
}

#[test]
fn an_id3v1_tag_beside_id3v2_gets_the_fields_it_holds() {
    use lofty::id3::v1::Id3v1Tag;

    let dir = tempfile::tempdir().unwrap();
    let path = copy(&dir, "audio/same-song-128.mp3");
    let id3v1 = |path: &Path| {
        MpegFile::read_from(&mut File::open(path).unwrap(), as_written())
            .unwrap()
            .remove_id3v1()
            .unwrap()
    };
    let mut audio = MpegFile::read_from(&mut File::open(&path).unwrap(), as_written()).unwrap();
    audio.set_id3v1(Id3v1Tag {
        title: Some("Old Title".to_owned()),
        year: Some(1980),
        genre: Some(17),
        track_number: Some(1),
        ..Id3v1Tag::default()
    });
    audio.save_to_path(&path, WriteOptions::default()).unwrap();

    write(
        &path,
        &[
            TagEdit::set(TagField::Title, ["New Title"]),
            TagEdit::set(TagField::Album, ["New Album"]),
            TagEdit::set(TagField::Year, ["1999"]),
            TagEdit::set(TagField::Genre, ["Jazz"]),
            TagEdit::set(TagField::TrackNumber, ["4"]),
        ],
    );
    let tag = id3v1(&path);
    assert_eq!(tag.title.as_deref(), Some("New Title"));
    assert_eq!(tag.album, None, "ID3v1 gets no field it didn't hold");
    assert_eq!(tag.year, Some(1999));
    assert_eq!(
        tag.genre.map(|genre| GENRES[usize::from(genre)]),
        Some("Jazz")
    );
    assert_eq!(tag.track_number, Some(4));

    // Removed from both, so the reader can't fall back to ID3v1's.
    write(
        &path,
        &[
            TagEdit::remove(TagField::Title),
            TagEdit::remove(TagField::Genre),
        ],
    );
    let track = read(&path);
    assert_eq!((track.title, track.genres), (None, Vec::new()));
    let tag = id3v1(&path);
    assert_eq!((tag.title, tag.genre), (None, None));
}

#[test]
fn riff_info_and_aiff_text_chunks_get_the_fields_they_hold() {
    let dir = tempfile::tempdir().unwrap();
    // RIFF INFO only: the edit goes to a new ID3v2 tag and to INFO.
    let wav = copy(&dir, "audio/same-song.wav");
    write(
        &wav,
        &[
            TagEdit::set(TagField::Title, ["New Title"]),
            TagEdit::set(TagField::TrackTotal, ["9"]),
            TagEdit::set(TagField::AlbumArtist, ["New Album Artist"]),
        ],
    );
    let audio = WavFile::read_from(&mut File::open(&wav).unwrap(), as_written()).unwrap();
    let info = audio.riff_info().unwrap();
    assert_eq!(info.get("INAM"), Some("New Title"));
    assert_eq!(info.get("IPRT"), Some("1"), "the pair in INFO's own keys");
    assert_eq!(info.get("IFRM"), Some("9"));
    let title = audio
        .id3v2()
        .and_then(|tag| tag.get_text(&FrameId::Valid(Cow::Borrowed("TIT2"))));
    assert_eq!(title, Some("New Title"));
    let track = read(&wav);
    assert_eq!((track.track_no, track.track_total), (Some(1), Some(9)));
    assert_eq!(track.album_artist.as_deref(), Some("New Album Artist"));

    let aiff = copy(&dir, "audio/same-song.aiff");
    write(&aiff, &[TagEdit::set(TagField::Title, ["New Title"])]);
    let audio = AiffFile::read_from(&mut File::open(&aiff).unwrap(), as_written()).unwrap();
    let name = audio
        .text_chunks()
        .and_then(|chunks| chunks.name.as_deref());
    assert_eq!(name, Some("New Title"));
    write(&aiff, &[TagEdit::remove(TagField::Title)]);
    assert_eq!(read(&aiff).title, None);
}

#[test]
fn an_ape_tag_beside_id3v2_gets_the_fields_it_holds() {
    use lofty::ape::{ApeItem, ApeTag};

    let dir = tempfile::tempdir().unwrap();
    let path = copy(&dir, "audio/same-song-128.mp3");
    let mut audio = MpegFile::read_from(&mut File::open(&path).unwrap(), as_written()).unwrap();
    let mut ape = ApeTag::default();
    for (key, value) in [("Title", "Old Title"), ("Track", "1/3")] {
        ape.insert(ApeItem::new(key.to_owned(), ItemValue::Text(value.to_owned())).unwrap());
    }
    audio.set_ape(ape);
    audio.save_to_path(&path, WriteOptions::default()).unwrap();

    let ino = fs::metadata(&path).unwrap().ino();
    write(
        &path,
        &[
            TagEdit::set(TagField::Title, ["New Title"]),
            TagEdit::set(TagField::TrackTotal, ["5"]),
            TagEdit::set(TagField::Album, ["New Album"]),
        ],
    );
    assert_ne!(
        fs::metadata(&path).unwrap().ino(),
        ino,
        "lofty rewrites the file for an APE tag, so it's written through a copy"
    );
    let audio = MpegFile::read_from(&mut File::open(&path).unwrap(), as_written()).unwrap();
    let ape = audio.ape().unwrap();
    let text = |key| ape.get(key).and_then(|item| item.value().text());
    assert_eq!(text("Title"), Some("New Title"));
    assert_eq!(text("Track"), Some("1/5"), "APE keeps both in one item");
    assert_eq!(text("Album"), None);
}

mod in_place;

#[test]
fn a_joined_genre_is_left_alone_until_the_genre_is_edited() {
    let dir = tempfile::tempdir().unwrap();
    let path = copy(&dir, "audio/same-song.flac");
    let mut file = lofty::read_from_path(&path).unwrap();
    file.primary_tag_mut()
        .unwrap()
        .insert_text(ItemKey::Genre, "Rock;Blues".to_owned());
    file.save_to_path(&path, WriteOptions::default()).unwrap();
    let genres = |path: &Path| -> Vec<String> {
        let audio = FlacFile::read_from(&mut File::open(path).unwrap(), as_written()).unwrap();
        audio
            .vorbis_comments()
            .into_iter()
            .flat_map(|comments| comments.get_all("GENRE"))
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(read(&path).genres, ["Rock", "Blues"]);

    write(&path, &[TagEdit::set(TagField::Title, ["Edited"])]);
    assert_eq!(genres(&path), ["Rock;Blues"], "not edited");
    write(
        &path,
        &[TagEdit::set(TagField::Genre, ["Rock", "Blues", "Jazz"])],
    );
    assert_eq!(genres(&path), ["Rock", "Blues", "Jazz"], "separate values");
}

#[test]
fn several_genres_in_id3v2_3_are_joined_with_semicolons() {
    let dir = tempfile::tempdir().unwrap();
    let path = copy(&dir, "audio/id3-chunk.wav");
    assert_eq!(id3v2(&path).original_version(), Id3v2Version::V3);
    let genre = |path: &Path| -> Option<String> {
        id3v2_as_written(path)
            .get_text(&FrameId::Valid(Cow::Borrowed("TCON")))
            .map(str::to_owned)
    };
    write(
        &path,
        &[TagEdit::set(TagField::Genre, ["Rock", "Hip-Hop/Rap"])],
    );
    assert_eq!(genre(&path).as_deref(), Some("Rock; Hip-Hop/Rap"));
    assert_eq!(read(&path).genres, ["Rock", "Hip-Hop/Rap"]);

    // 2.4 keeps them separate values.
    let modern = copy(&dir, "audio/same-song-128.mp3");
    write(&modern, &[TagEdit::set(TagField::Genre, ["Rock", "Blues"])]);
    let tcon = id3v2(&modern)
        .get_text(&FrameId::Valid(Cow::Borrowed("TCON")))
        .map(str::to_owned);
    assert_eq!(tcon.as_deref(), Some("Rock\0Blues"));
}

#[test]
fn the_edition_keeps_its_place_and_spelling_and_an_ape_tag_holding_it_follows() {
    use lofty::ape::{ApeItem, ApeTag};
    use lofty::ogg::VorbisFile;

    let dir = tempfile::tempdir().unwrap();
    // A Vorbis comment named in lowercase stays where it was, as spelled.
    let ogg = copy(&dir, "audio/same-song.ogg");
    let mut audio = VorbisFile::read_from(&mut File::open(&ogg).unwrap(), as_written()).unwrap();
    let comments = audio.vorbis_comments_mut();
    comments.insert("edition".to_owned(), "Old".to_owned());
    comments.push("MOOD".to_owned(), "Dark".to_owned());
    audio.save_to_path(&ogg, WriteOptions::default()).unwrap();
    let before = items(&ogg);
    write(&ogg, &[TagEdit::set(TagField::Edition, ["2015 Remaster"])]);
    let after = items(&ogg);
    let at =
        |items: &[String], prefix: &str| items.iter().position(|item| item.starts_with(prefix));
    let edition = r#"("edition""#;
    assert!(
        at(&before, edition) < at(&before, r#"("MOOD""#),
        "{before:?}"
    );
    assert_eq!(at(&after, edition), at(&before, edition), "{after:?}");
    assert!(
        after.contains(&r#"("edition", "2015 Remaster")"#.to_owned()),
        "{after:?}"
    );

    // An MP3's APE tag gets it when it holds one; an ID3v2.3 tag stays 2.3.
    let mp3 = copy(&dir, "audio/same-song-128.mp3");
    let mut audio = MpegFile::read_from(&mut File::open(&mp3).unwrap(), as_written()).unwrap();
    let mut ape = ApeTag::default();
    ape.insert(ApeItem::new("Edition".to_owned(), ItemValue::Text("Old".to_owned())).unwrap());
    audio.set_ape(ape);
    audio
        .save_to_path(&mp3, WriteOptions::new().use_id3v23(true))
        .unwrap();
    write(&mp3, &[TagEdit::set(TagField::Edition, ["2015 Remaster"])]);
    let audio = MpegFile::read_from(&mut File::open(&mp3).unwrap(), as_written()).unwrap();
    let ape = audio.ape().unwrap();
    assert_eq!(
        ape.get("Edition").and_then(|item| item.value().text()),
        Some("2015 Remaster")
    );
    let id3v2 = audio.id3v2().unwrap();
    assert_eq!(id3v2.original_version(), lofty::id3::v2::Id3v2Version::V3);
    assert_eq!(
        id3v2.get_user_text("EDITION"),
        Some("2015 Remaster"),
        "a TXXX frame"
    );

    write(&mp3, &[TagEdit::remove(TagField::Edition)]);
    let audio = MpegFile::read_from(&mut File::open(&mp3).unwrap(), as_written()).unwrap();
    assert_eq!(audio.id3v2().unwrap().get_user_text("EDITION"), None);
    assert!(
        audio.ape().is_none_or(|ape| ape.get("Edition").is_none()),
        "gone from both, or the reader would fall back to the APE tag"
    );
    assert_eq!(read(&mp3).edition, None);
}

#[test]
fn a_tag_beside_the_main_one_without_an_edition_gets_none() {
    use lofty::ape::{ApeItem, ApeTag};

    let dir = tempfile::tempdir().unwrap();
    let mp3 = copy(&dir, "audio/same-song-128.mp3");
    let mut audio = MpegFile::read_from(&mut File::open(&mp3).unwrap(), as_written()).unwrap();
    let mut ape = ApeTag::default();
    ape.insert(ApeItem::new("Title".to_owned(), ItemValue::Text("T".to_owned())).unwrap());
    audio.set_ape(ape);
    audio.save_to_path(&mp3, WriteOptions::default()).unwrap();
    write(&mp3, &[TagEdit::set(TagField::Edition, ["Deluxe Edition"])]);
    let audio = MpegFile::read_from(&mut File::open(&mp3).unwrap(), as_written()).unwrap();
    assert_eq!(audio.ape().unwrap().get("Edition"), None);
    assert_eq!(read(&mp3).edition.as_deref(), Some("Deluxe Edition"));
}
