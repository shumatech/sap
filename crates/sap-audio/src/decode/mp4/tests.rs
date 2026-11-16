// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::io::{Cursor, SeekFrom};

use super::*;

/// A box: its size, type and body.
fn boxed(kind: &[u8], body: &[u8]) -> Vec<u8> {
    let size = u32::try_from(8 + body.len()).unwrap();
    [&size.to_be_bytes()[..], kind, body].concat()
}

/// A box with a 64-bit size.
fn boxed_large(kind: &[u8], body: &[u8]) -> Vec<u8> {
    let size = 16 + body.len() as u64;
    [&1u32.to_be_bytes()[..], kind, &size.to_be_bytes(), body].concat()
}

/// A box of `kind` holding `children`.
fn container(kind: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    boxed(kind, &children.concat())
}

/// A full box with dates: version, flags, creation and modification dates, then `value` (a
/// timescale or a track id), then `rest`.
fn dated(kind: &[u8], version: u8, value: u32, rest: &[u8]) -> Vec<u8> {
    let dates = if version == 1 { 16 } else { 8 };
    let body = [
        &[version, 0, 0, 0][..],
        &vec![0xAA; dates],
        &value.to_be_bytes(),
        rest,
    ]
    .concat();
    boxed(kind, &body)
}

fn mvhd(version: u8, scale: u32) -> Vec<u8> {
    dated(b"mvhd", version, scale, &[0; 80])
}

fn mdhd(version: u8, scale: u32) -> Vec<u8> {
    dated(b"mdhd", version, scale, &[0; 8])
}

fn tkhd(version: u8, id: u32) -> Vec<u8> {
    dated(b"tkhd", version, id, &[0; 64])
}

/// An edit: duration, media time, rate.
type Entry = (u64, i64, [u8; 4]);

const NORMAL: [u8; 4] = [0, 1, 0, 0];

fn elst(version: u8, entries: &[Entry]) -> Vec<u8> {
    let mut body = vec![version, 0, 0, 0];
    body.extend_from_slice(&u32::try_from(entries.len()).unwrap().to_be_bytes());
    for &(duration, media_time, rate) in entries {
        if version == 1 {
            body.extend_from_slice(&duration.to_be_bytes());
            body.extend_from_slice(&media_time.to_be_bytes());
        } else {
            body.extend_from_slice(&u32::try_from(duration).unwrap().to_be_bytes());
            body.extend_from_slice(&i32::try_from(media_time).unwrap().to_be_bytes());
        }
        body.extend_from_slice(&rate);
    }
    boxed(b"elst", &body)
}

/// A track as ffmpeg writes one, with an edit list of `entries` (none: no `edts`).
fn trak(version: u8, id: u32, scale: u32, entries: &[Entry]) -> Vec<u8> {
    let mut children = vec![tkhd(version, id)];
    if !entries.is_empty() {
        children.push(container(b"edts", &[elst(version, entries)]));
    }
    children.push(container(
        b"mdia",
        &[
            mdhd(version, scale),
            boxed(b"hdlr", &[0; 25]),
            container(b"minf", &[boxed(b"stbl", &[0; 40])]),
        ],
    ));
    container(b"trak", &children)
}

fn ftyp() -> Vec<u8> {
    boxed(b"ftyp", b"M4A \0\0\x02\0M4A isom")
}

/// A file: `ftyp`, then `boxes`.
fn file(boxes: &[Vec<u8>]) -> Vec<u8> {
    [&[ftyp()][..], boxes].concat().concat()
}

/// ffmpeg's `moov`: a 44.1 kHz track with a 1,024-frame delay, a second long.
fn moov() -> Vec<u8> {
    container(
        b"moov",
        &[mvhd(0, 1000), trak(0, 1, 44_100, &[(1000, 1024, NORMAL)])],
    )
}

fn mdat(len: usize) -> Vec<u8> {
    boxed(b"mdat", &vec![0x55; len])
}

fn read(bytes: Vec<u8>) -> Vec<Edit> {
    edits(Cursor::new(bytes))
}

fn edit(track_id: u32, media_time: u64, media_scale: u32, duration: u64, movie_scale: u32) -> Edit {
    Edit {
        track_id,
        media_time,
        media_scale,
        duration,
        movie_scale,
    }
}

/// A stream that counts what's read from it.
struct Counting {
    inner: Cursor<Vec<u8>>,
    read: usize,
}

impl Read for Counting {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read += n;
        Ok(n)
    }
}

impl Seek for Counting {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

#[test]
fn an_edit_list_records_the_delay_and_the_length() {
    let edits = read(file(&[mdat(100), moov()]));
    assert_eq!(edits, [edit(1, 1024, 44_100, 1000, 1000)]);
    assert_eq!(
        edits[0].recorded(44_100),
        Some(Recorded {
            delay: 1024,
            frames: Some(44_100)
        })
    );
}

#[test]
fn version_1_boxes_are_read() {
    let moov = container(
        b"moov",
        &[
            mvhd(1, 44_100),
            trak(1, 7, 44_100, &[(44_100, 2112, NORMAL)]),
        ],
    );
    assert_eq!(read(file(&[moov])), [edit(7, 2112, 44_100, 44_100, 44_100)]);
}

#[test]
fn timescales_other_than_the_sample_rate_are_converted() {
    let edit = edit(1, 2048, 88_200, 1500, 1000);
    assert_eq!(
        edit.recorded(44_100),
        Some(Recorded {
            delay: 1024,
            frames: Some(66_150)
        })
    );
    assert_eq!(
        edit.recorded(48_000),
        Some(Recorded {
            delay: 1115,
            frames: Some(72_000)
        }),
        "rounded to the nearest frame"
    );
}

#[test]
fn an_edit_from_the_start_of_the_media_records_no_delay() {
    let moov = container(
        b"moov",
        &[mvhd(0, 44_100), trak(0, 1, 44_100, &[(44_100, 0, NORMAL)])],
    );
    let edits = read(file(&[mdat(10), moov]));
    assert_eq!(edits, [edit(1, 0, 44_100, 44_100, 44_100)]);
    assert_eq!(edits[0].recorded(44_100), None);
}

#[test]
fn a_length_of_0_or_without_an_mvhd_isnt_recorded() {
    let to_the_end = Recorded {
        delay: 1024,
        frames: None,
    };
    assert_eq!(
        edit(1, 1024, 44_100, 0, 1000).recorded(44_100),
        Some(to_the_end)
    );
    let moov = container(b"moov", &[trak(0, 1, 44_100, &[(1000, 1024, NORMAL)])]);
    let edits = read(file(&[moov]));
    assert_eq!(edits, [edit(1, 1024, 44_100, 1000, 0)]);
    assert_eq!(edits[0].recorded(44_100), Some(to_the_end));
}

#[test]
fn no_sample_rate_or_timescale_records_nothing() {
    assert_eq!(edit(1, 1024, 44_100, 1000, 1000).recorded(0), None);
    assert_eq!(edit(1, 1024, 0, 1000, 1000).recorded(44_100), None);
}

#[test]
fn empty_edits_before_the_edit_are_skipped() {
    let moov = container(
        b"moov",
        &[
            mvhd(0, 1000),
            trak(0, 1, 44_100, &[(500, -1, NORMAL), (1000, 1024, NORMAL)]),
        ],
    );
    assert_eq!(read(file(&[moov])), [edit(1, 1024, 44_100, 1000, 1000)]);
}

#[test]
fn edit_lists_that_arent_one_plain_edit_are_left_out() {
    for entries in [
        &[(500, 1024, NORMAL), (500, 30_000, NORMAL)][..],
        &[(1000, 1024, [0, 2, 0, 0])],
        &[(1000, 1024, [0, 0, 0, 0])],
        &[(1000, -2, NORMAL)],
        &[(500, -1, NORMAL)],
    ] {
        let moov = container(b"moov", &[mvhd(0, 1000), trak(0, 1, 44_100, entries)]);
        assert_eq!(read(file(&[moov])), [], "{entries:?}");
    }
}

#[test]
fn each_track_has_its_own_edit_and_tracks_without_one_are_left_out() {
    let moov = container(
        b"moov",
        &[
            trak(0, 1, 44_100, &[(1000, 1024, NORMAL)]),
            trak(0, 2, 48_000, &[]),
            trak(0, 3, 48_000, &[(1000, 2112, NORMAL)]),
            mvhd(0, 1000),
        ],
    );
    assert_eq!(
        read(file(&[moov])),
        [
            edit(1, 1024, 44_100, 1000, 1000),
            edit(3, 2112, 48_000, 1000, 1000)
        ],
        "the mvhd counts wherever it is"
    );
}

#[test]
fn the_audio_and_cover_art_are_skipped_not_read() {
    let art = container(
        b"udta",
        &[boxed(
            b"meta",
            &[
                &[0; 4][..],
                &container(b"ilst", &[boxed(b"covr", &vec![0x77; 500_000])]),
            ]
            .concat(),
        )],
    );
    let moov = container(
        b"moov",
        &[
            mvhd(0, 1000),
            art,
            trak(0, 1, 44_100, &[(1000, 1024, NORMAL)]),
        ],
    );
    let bytes = file(&[boxed(b"free", &[]), mdat(2_000_000), moov]);
    let mut stream = Counting {
        inner: Cursor::new(bytes),
        read: 0,
    };
    assert_eq!(edits(&mut stream), [edit(1, 1024, 44_100, 1000, 1000)]);
    assert!(stream.read < 4 * BUFFER, "read {} bytes", stream.read);
}

#[test]
fn the_reading_stops_at_the_moov() {
    // A box that would be an error to read.
    let bytes = file(&[moov(), [&3u32.to_be_bytes()[..], b"junk"].concat()]);
    assert_eq!(read(bytes), [edit(1, 1024, 44_100, 1000, 1000)]);
}

#[test]
fn large_and_to_the_end_sizes_are_followed() {
    let large_mdat = file(&[boxed_large(b"mdat", &[0x55; 300]), moov()]);
    assert_eq!(read(large_mdat), [edit(1, 1024, 44_100, 1000, 1000)]);

    // A last moov whose size is 0 lasts to the end of the file.
    let mut zero_moov = moov();
    zero_moov[..4].copy_from_slice(&[0; 4]);
    assert_eq!(
        read(file(&[mdat(10), zero_moov])),
        [edit(1, 1024, 44_100, 1000, 1000)]
    );

    // An mdat whose size is 0 holds the rest of the file, so nothing after it is a box.
    let mut zero_mdat = mdat(10);
    zero_mdat[..4].copy_from_slice(&[0; 4]);
    assert_eq!(read(file(&[zero_mdat, moov()])), []);
}

#[test]
fn files_that_arent_mp4_have_no_edits() {
    assert_eq!(read(Vec::new()), []);
    assert_eq!(read(b"fLaC\0\0\0\x22".repeat(10)), []);
    assert_eq!(read([mdat(10), moov()].concat()), [], "no ftyp first");
}

#[test]
fn a_file_cut_short_has_no_edits() {
    let whole = file(&[mdat(100), moov()]);
    let at = |kind: &[u8]| whole.windows(4).position(|window| window == kind).unwrap();
    for len in [
        0,
        20,
        100,
        at(b"moov") + 2,
        at(b"mvhd") + 30,
        at(b"elst") + 10,
    ] {
        assert_eq!(read(whole[..len].to_vec()), [], "{len} bytes");
    }
    // What's cut off was only to be skipped.
    assert_eq!(
        read(whole[..whole.len() - 1].to_vec()),
        [edit(1, 1024, 44_100, 1000, 1000)]
    );
}

#[test]
fn malformed_boxes_have_no_edits() {
    // A good moov, with `extra` after its track.
    let moov = |extra: Vec<u8>| {
        container(
            b"moov",
            &[
                mvhd(0, 1000),
                trak(0, 1, 44_100, &[(1000, 1024, NORMAL)]),
                extra,
            ],
        )
    };
    assert_eq!(
        read(file(&[moov(Vec::new())])),
        [edit(1, 1024, 44_100, 1000, 1000)]
    );
    for (name, extra) in [
        (
            "a size under 8",
            [&7u32.to_be_bytes()[..], b"free"].concat(),
        ),
        (
            "a box past its parent's end",
            [&255u32.to_be_bytes()[..], b"free", &[0; 4]].concat(),
        ),
        (
            "a 64-bit size under 16",
            [&1u32.to_be_bytes()[..], b"free", &8u64.to_be_bytes()].concat(),
        ),
        ("an unknown version", mvhd(2, 1000)),
        (
            "a box shorter than its fields",
            container(b"trak", &[boxed(b"tkhd", &[0; 6]), boxed(b"free", &[0; 8])]),
        ),
    ] {
        assert_eq!(read(file(&[moov(extra)])), [], "{name}");
    }
}

#[test]
fn the_fixtures_record_ffmpegs_delay() {
    let dir = sap_fixtures::fixtures_dir();
    for (path, expected) in [
        (
            "audio/same-song-aac.m4a",
            Some(Recorded {
                delay: 1024,
                frames: Some(44_100),
            }),
        ),
        ("audio/same-song-alac.m4a", None),
    ] {
        let file = std::fs::File::open(dir.join(path)).unwrap();
        let edits = edits(file);
        assert_eq!(edits.len(), 1, "{path}");
        assert_eq!(edits[0].recorded(44_100), expected, "{path}");
    }
}

#[test]
fn itunsmpb_values_are_read() {
    assert_eq!(
        itunsmpb(" 00000000 00000840 000001CA 00000000003F31F6 00000000 00000000 00000000"),
        Some(Recorded {
            delay: 2112,
            frames: Some(0x003F_31F6)
        })
    );
    assert_eq!(
        itunsmpb("00000000 00000400 00000080 000000000000BB80"),
        Some(Recorded {
            delay: 1024,
            frames: Some(48_000)
        }),
        "without the leading space"
    );
    assert_eq!(
        itunsmpb(" 00000000 00000840 00000000 0000000000000000"),
        Some(Recorded {
            delay: 2112,
            frames: None
        })
    );
    for value in [
        " 00000000 00000000 00000000 0000000000AC4400",
        " 00000000 00000840 000001CA",
        " 00000000 0000084G 000001CA 00000000003F31F6",
        "",
        "Apple",
    ] {
        assert_eq!(itunsmpb(value), None, "{value:?}");
    }
}
