// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Tags written where they are when they fit, through a copy when they don't (DESIGN.md §4.11).
//! A write in place keeps the file's inode; a copy renamed over it is a new one.

use std::ops::Range;

use super::*;

fn inode(path: &Path) -> u64 {
    fs::metadata(path).unwrap().ino()
}

fn title(text: &str) -> [TagEdit; 1] {
    [TagEdit::set(TagField::Title, [text])]
}

/// The FLAC metadata blocks: type and range, header included.
fn flac_blocks(bytes: &[u8]) -> Vec<(u8, Range<usize>)> {
    let mut at = 4;
    let mut blocks = Vec::new();
    loop {
        let header = bytes[at];
        let length = usize::from(bytes[at + 1]) << 16
            | usize::from(bytes[at + 2]) << 8
            | usize::from(bytes[at + 3]);
        blocks.push((header & 0x7F, at..at + 4 + length));
        at += 4 + length;
        if header & 0x80 != 0 {
            return blocks;
        }
    }
}

/// Where a FLAC file's audio frames start.
fn flac_audio(bytes: &[u8]) -> usize {
    flac_blocks(bytes).last().unwrap().1.end
}

/// The length of a FLAC file's padding block's body.
fn flac_padding(bytes: &[u8]) -> usize {
    let (_, block) = flac_blocks(bytes)
        .into_iter()
        .find(|(kind, _)| *kind == 1)
        .unwrap();
    block.len() - 4
}

/// Where an MP3's audio starts: after its ID3v2 tag.
fn mp3_audio(bytes: &[u8]) -> usize {
    10 + bytes[6..10]
        .iter()
        .fold(0, |size, byte| size << 7 | usize::from(byte & 0x7F))
}

/// The zero bytes at the end of an MP3's ID3v2 tag: its padding.
fn mp3_padding(bytes: &[u8]) -> usize {
    bytes[..mp3_audio(bytes)]
        .iter()
        .rev()
        .take_while(|byte| **byte == 0)
        .count()
}

/// The atoms in `bytes[range]`: name and range, header included.
fn atoms(bytes: &[u8], range: Range<usize>) -> Vec<([u8; 4], Range<usize>)> {
    let mut at = range.start;
    let mut atoms = Vec::new();
    while at + 8 <= range.end {
        let size = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
        let name: [u8; 4] = bytes[at + 4..at + 8].try_into().unwrap();
        let size = match size {
            0 => range.end - at,
            1 => usize::try_from(u64::from_be_bytes(
                bytes[at + 8..at + 16].try_into().unwrap(),
            ))
            .unwrap(),
            size => usize::try_from(size).unwrap(),
        };
        atoms.push((name, at..at + size));
        at += size;
    }
    atoms
}

/// The atoms inside the atom at `range` (`meta` has 4 bytes of its own first).
fn children(bytes: &[u8], range: &Range<usize>) -> Vec<([u8; 4], Range<usize>)> {
    let skip = if &bytes[range.start + 4..range.start + 8] == b"meta" {
        12
    } else {
        8
    };
    atoms(bytes, range.start + skip..range.end)
}

/// Every atom reached by `path` from the top level.
fn find(bytes: &[u8], path: &[&[u8; 4]]) -> Vec<Range<usize>> {
    let mut found: Vec<Range<usize>> = std::iter::once(0..bytes.len()).collect();
    for (depth, name) in path.iter().enumerate() {
        found = found
            .iter()
            .flat_map(|range| {
                if depth == 0 {
                    atoms(bytes, range.clone())
                } else {
                    children(bytes, range)
                }
            })
            .filter(|(atom, _)| atom == *name)
            .map(|(_, range)| range)
            .collect();
    }
    found
}

fn top_level(bytes: &[u8], name: [u8; 4]) -> Range<usize> {
    find(bytes, &[&name]).pop().unwrap()
}

/// Where each `stco` chunk offset is in an MP4 file.
fn chunk_offset_fields(bytes: &[u8]) -> Vec<usize> {
    let tables = find(
        bytes,
        &[b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stco"],
    );
    tables
        .into_iter()
        .flat_map(|table| {
            let count = u32::from_be_bytes(
                bytes[table.start + 12..table.start + 16]
                    .try_into()
                    .unwrap(),
            );
            (0..usize::try_from(count).unwrap()).map(move |entry| table.start + 16 + 4 * entry)
        })
        .collect()
}

fn chunk_offsets(bytes: &[u8]) -> Vec<u32> {
    chunk_offset_fields(bytes)
        .into_iter()
        .map(|at| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()))
        .collect()
}

/// The `free` atom after `ilst`: the MP4 tag's padding.
fn mp4_padding(bytes: &[u8]) -> Option<usize> {
    let meta = find(bytes, &[b"moov", b"udta", b"meta"]).pop().unwrap();
    let inside = children(bytes, &meta);
    let ilst = inside.iter().position(|(name, _)| name == b"ilst").unwrap();
    inside
        .get(ilst + 1)
        .filter(|(name, _)| name == b"free")
        .map(|(_, range)| range.len())
}

/// `same-song-aac.m4a` with `moov` moved in front of its `mdat`, its chunk offsets moved with it,
/// as a player streaming the file wants it.
fn moov_first(dir: &TempDir) -> PathBuf {
    let bytes = fs::read(sap_fixtures::path("audio/same-song-aac.m4a")).unwrap();
    let moov = top_level(&bytes, *b"moov");
    assert_eq!(moov.end, bytes.len(), "the fixture's moov is last");
    let mut moved = bytes[moov.clone()].to_vec();
    for at in chunk_offset_fields(&bytes) {
        let field = at - moov.start..at - moov.start + 4;
        let offset = u32::from_be_bytes(moved[field.clone()].try_into().unwrap());
        let offset = offset + u32::try_from(moov.len()).unwrap();
        moved[field].copy_from_slice(&offset.to_be_bytes());
    }
    let ftyp = top_level(&bytes, *b"ftyp");
    let mut file = bytes[ftyp.clone()].to_vec();
    file.extend(moved);
    file.extend(&bytes[ftyp.end..moov.start]);
    let path = dir.path().join("moov-first.m4a");
    fs::write(&path, file).unwrap();
    path
}

#[test]
fn a_tag_that_fits_is_written_in_place() {
    let dir = tempfile::tempdir().unwrap();
    for (fixture, audio) in [
        ("audio/same-song.flac", flac_audio as fn(&[u8]) -> usize),
        // Its ID3v2 tag has a few bytes of padding, enough for a shorter title.
        ("audio/same-song-320.mp3", mp3_audio),
    ] {
        let path = copy(&dir, fixture);
        let (before, was) = (fs::read(&path).unwrap(), inode(&path));
        write(&path, &title("Edited"));
        let after = fs::read(&path).unwrap();
        assert_eq!(inode(&path), was, "{fixture}");
        assert_eq!(after.len(), before.len(), "{fixture}");
        assert_eq!(audio(&after), audio(&before), "{fixture}");
        assert_eq!(
            after[audio(&after)..],
            before[audio(&before)..],
            "{fixture}"
        );
        assert_eq!(read(&path).title.as_deref(), Some("Edited"), "{fixture}");
    }
}

#[test]
fn a_tag_that_doesnt_fit_is_rewritten_with_padding_and_the_next_edit_fits() {
    let dir = tempfile::tempdir().unwrap();
    // `same-song.flac` has 8 KiB of padding; the MP3's tag only a few bytes.
    let long = "x".repeat(10_000);
    for (fixture, audio, padding) in [
        (
            "audio/same-song.flac",
            flac_audio as fn(&[u8]) -> usize,
            flac_padding as fn(&[u8]) -> usize,
        ),
        ("audio/same-song-320.mp3", mp3_audio, mp3_padding),
    ] {
        let path = copy(&dir, fixture);
        let (before, was) = (fs::read(&path).unwrap(), inode(&path));
        write(&path, &title(&long));
        let after = fs::read(&path).unwrap();
        assert_ne!(inode(&path), was, "{fixture}: rewritten");
        assert_eq!(
            after[audio(&after)..],
            before[audio(&before)..],
            "{fixture}"
        );
        let rule = 1024 + before.len() / 1000;
        assert_eq!(padding(&after), rule, "{fixture}");
        assert_eq!(
            read(&path).title.as_deref(),
            Some(long.as_str()),
            "{fixture}"
        );

        let was = inode(&path);
        write(&path, &title("Edited"));
        assert_eq!(inode(&path), was, "{fixture}: in place");
        assert_eq!(fs::read(&path).unwrap().len(), after.len(), "{fixture}");
        assert_eq!(read(&path).title.as_deref(), Some("Edited"), "{fixture}");
    }
    assert_eq!(
        fs::read_dir(dir.path()).unwrap().count(),
        2,
        "no copy left behind"
    );
}

#[test]
fn an_mp4_tag_after_the_audio_grows_in_place_with_padding() {
    let dir = tempfile::tempdir().unwrap();
    let path = copy(&dir, "audio/same-song-aac.m4a");
    let (before, was) = (fs::read(&path).unwrap(), inode(&path));
    assert_eq!(mp4_padding(&before), None);
    let moov = top_level(&before, *b"moov");
    write(&path, &title("A Longer Title Than Before"));
    let after = fs::read(&path).unwrap();
    assert_eq!(inode(&path), was);
    assert_eq!(
        after[..moov.start],
        before[..moov.start],
        "the audio as it was"
    );
    assert_eq!(chunk_offsets(&after), chunk_offsets(&before));
    assert_eq!(mp4_padding(&after), Some(1024 + before.len() / 1000));

    write(&path, &title("Fits in the padding"));
    assert_eq!(inode(&path), was);
    assert_eq!(fs::read(&path).unwrap().len(), after.len());
    assert_eq!(read(&path).title.as_deref(), Some("Fits in the padding"));
}

#[test]
fn an_mp4_tag_before_the_audio_that_grows_is_rewritten_with_its_offsets_moved() {
    let dir = tempfile::tempdir().unwrap();
    let path = moov_first(&dir);
    let expected = read(&path);
    let before = fs::read(&path).unwrap();
    let was = inode(&path);
    write(&path, &title("A Longer Title Than Before"));
    let after = fs::read(&path).unwrap();
    assert_ne!(inode(&path), was, "rewritten");

    let (mdat_before, mdat_after) = (top_level(&before, *b"mdat"), top_level(&after, *b"mdat"));
    assert_eq!(after[mdat_after.clone()], before[mdat_before.clone()]);
    let moved = |bytes: &[u8], mdat: &Range<usize>| -> Vec<i64> {
        let start = i64::try_from(mdat.start).unwrap();
        chunk_offsets(bytes)
            .into_iter()
            .map(|offset| i64::from(offset) - start)
            .collect()
    };
    assert_eq!(moved(&after, &mdat_after), moved(&before, &mdat_before));
    assert_eq!(mp4_padding(&after), Some(1024 + before.len() / 1000));
    let read_back = read(&path);
    assert_eq!(
        read_back.title.as_deref(),
        Some("A Longer Title Than Before")
    );
    assert_eq!(read_back.audio, expected.audio);

    let was = inode(&path);
    write(&path, &title("Fits in the padding"));
    assert_eq!(inode(&path), was, "in place");
}

#[test]
fn a_format_lofty_rewrites_whole_goes_through_a_copy() {
    let dir = tempfile::tempdir().unwrap();
    let path = copy(&dir, "audio/same-song.ogg");
    let was = inode(&path);
    write(&path, &title("Edited"));
    assert_ne!(inode(&path), was);
    assert_eq!(read(&path).title.as_deref(), Some("Edited"));
}

#[test]
fn a_tag_that_comes_out_the_same_isnt_written() {
    let dir = tempfile::tempdir().unwrap();
    for fixture in ["audio/same-song.flac", "audio/same-song-aac.m4a"] {
        let path = copy(&dir, fixture);
        // The first write may change the layout (lofty puts FLAC pictures after the comments,
        // and pads a grown MP4 tag); the second has nothing left to change.
        write(&path, &title("Edited"));
        let (bytes, modified) = (
            fs::read(&path).unwrap(),
            fs::metadata(&path).unwrap().modified().unwrap(),
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
        write(&path, &title("Edited"));
        assert_eq!(fs::read(&path).unwrap(), bytes, "{fixture}");
        assert_eq!(
            fs::metadata(&path).unwrap().modified().unwrap(),
            modified,
            "{fixture}"
        );
    }
}
