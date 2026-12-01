// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use proptest::prelude::*;

use super::*;

fn dir() -> PathBuf {
    PathBuf::from("/music/Playlists")
}

fn paths(playlist: &M3u) -> Vec<Target> {
    playlist
        .entries
        .iter()
        .map(|entry| entry.target.clone())
        .collect()
}

fn path(text: &str) -> Target {
    Target::Path(PathBuf::from(text))
}

#[test]
fn plain_m3u() {
    let playlist = read(b"../Rush/01.flac\n/abs/02.flac\n./03.flac\n", &dir());
    assert_eq!(
        paths(&playlist),
        [
            path("/music/Rush/01.flac"),
            path("/abs/02.flac"),
            path("/music/Playlists/03.flac")
        ]
    );
    assert_eq!(playlist.entries[0].title, None);
}

#[test]
fn extended_m3u() {
    let text = "#EXTM3U\n#EXTINF:281,Rush - Tom Sawyer\nTom Sawyer.flac\n# just a comment\n\n#EXTINF:-1,Live Stream\nhttp://radio.example/stream\n#EXTINF:12.7\nshort.mp3\n";
    let playlist = read(text.as_bytes(), &dir());
    let first = &playlist.entries[0];
    assert_eq!(first.target, path("/music/Playlists/Tom Sawyer.flac"));
    assert_eq!(first.title.as_deref(), Some("Rush - Tom Sawyer"));
    assert_eq!(first.duration, Some(Duration::from_secs(281)));
    let stream = &playlist.entries[1];
    assert_eq!(
        stream.target,
        Target::Uri("http://radio.example/stream".to_owned())
    );
    assert_eq!(
        (stream.duration, stream.title.as_deref()),
        (None, Some("Live Stream"))
    );
    let short = &playlist.entries[2];
    assert_eq!(
        (short.duration, short.title.as_deref()),
        (Some(Duration::from_secs(12)), None)
    );
    assert_eq!(playlist.entries.len(), 3);
}

#[test]
fn extinf_applies_only_to_the_next_entry() {
    let playlist = read(b"#EXTINF:10,First\na.flac\nb.flac\n", &dir());
    assert_eq!(playlist.entries[1].title, None);
    // Attributes before the comma, as IPTV playlists have.
    let iptv = read(
        b"#EXTINF:-1 tvg-id=\"x\" group-title=\"News\",Channel, One\nhttp://tv/1\n",
        &dir(),
    );
    assert_eq!(iptv.entries[0].title.as_deref(), Some("Channel, One"));
    assert_eq!(iptv.entries[0].duration, None);
}

#[test]
fn a_length_too_long_for_a_duration_is_no_length() {
    let playlist = read(
        b"#EXTINF:17777777777777777777777777777,Long\na.flac\n#EXTINF:inf,Endless\nb.flac\n",
        &dir(),
    );
    assert_eq!(playlist.entries[0].title.as_deref(), Some("Long"));
    assert_eq!(playlist.entries[0].duration, None);
    assert_eq!(playlist.entries[1].duration, None);
}

#[test]
fn crlf_bom_and_windows_paths() {
    let playlist = read(
        b"\xEF\xBB\xBF#EXTM3U\r\n..\\Rush\\01.flac\r\nC:\\Music\\02.flac\r\n",
        &dir(),
    );
    assert_eq!(
        paths(&playlist),
        [path("/music/Rush/01.flac"), path("C:/Music/02.flac")]
    );
}

#[test]
fn classic_mac_line_ends() {
    let playlist = read(
        b"#EXTM3U\r#EXTINF:281,Rush - Tom Sawyer\rTom Sawyer.flac\r/abs/YYZ.flac",
        &dir(),
    );
    assert_eq!(
        paths(&playlist),
        [
            path("/music/Playlists/Tom Sawyer.flac"),
            path("/abs/YYZ.flac")
        ]
    );
    assert_eq!(
        playlist.entries[0].title.as_deref(),
        Some("Rush - Tom Sawyer")
    );
}

#[test]
fn a_lone_cr_ends_a_line_in_a_file_of_lf_lines() {
    let playlist = read(b"#EXTINF:1,One\rone.flac\ntwo.flac\r\n", &dir());
    assert_eq!(playlist.entries[0].title.as_deref(), Some("One"));
    assert_eq!(
        paths(&playlist),
        [
            path("/music/Playlists/one.flac"),
            path("/music/Playlists/two.flac")
        ]
    );
}

#[test]
fn line_pieces_keep_each_line_end() {
    let pieces = decode::line_pieces(b"a\r\nb\nc\rd\r\re");
    assert_eq!(pieces, [&b"a\r\n"[..], b"b\n", b"c\r", b"d\r", b"\r", b"e"]);
    let ends: Vec<_> = pieces.iter().map(|piece| decode::line_end(piece)).collect();
    assert_eq!(ends, [&b"\r\n"[..], b"\n", b"\r", b"\r", b"\r", b""]);
    assert_eq!(decode::line_pieces(b""), Vec::<&[u8]>::new());
}

#[test]
fn windows_drive_paths_are_written_as_they_were_read() {
    let playlist = read(b"C:\\Music\\02.flac\ne:/\n", &dir());
    for style in [PathStyle::Relative, PathStyle::Absolute] {
        let text = write(&playlist, &dir(), style);
        assert_eq!(text, "#EXTM3U\nC:/Music/02.flac\ne:/\n");
        assert_eq!(read(text.as_bytes(), &dir()), playlist);
    }
}

#[test]
fn legacy_text() {
    let playlist = read(b"#EXTINF:1,Bj\xF6rk\nBj\xF6rk.mp3\n", &dir());
    assert_eq!(playlist.entries[0].title.as_deref(), Some("Björk"));
    assert_eq!(
        playlist.entries[0].target,
        path("/music/Playlists/Björk.mp3")
    );
}

#[test]
fn file_uris_and_other_schemes() {
    let playlist = read(
        b"file:///music/A%20B/01.flac\nfile://nas/share/x.flac\nsmb://nas/share/y.flac\n",
        &dir(),
    );
    assert_eq!(
        paths(&playlist),
        [
            path("/music/A B/01.flac"),
            Target::Uri("file://nas/share/x.flac".to_owned()),
            Target::Uri("smb://nas/share/y.flac".to_owned()),
        ]
    );
}

#[test]
fn dot_dot_stops_at_the_root() {
    let playlist = read(b"../../../../x.flac\n/a/../../b.flac\n", &dir());
    assert_eq!(paths(&playlist), [path("/x.flac"), path("/b.flac")]);
}

#[test]
fn writes_extended_m3u_with_relative_paths() {
    let playlist = M3u {
        entries: vec![
            M3uEntry {
                target: path("/music/Rush/Moving Pictures/01 Tom Sawyer.flac"),
                title: Some("Rush - Tom Sawyer".to_owned()),
                duration: Some(Duration::from_millis(276_900)),
            },
            M3uEntry::path("/music/Playlists/local.mp3"),
            M3uEntry {
                target: Target::Uri("http://radio.example/stream".to_owned()),
                title: Some("Radio\nTwo lines".to_owned()),
                duration: None,
            },
            M3uEntry::path("/elsewhere/x.opus"),
        ],
    };
    assert_eq!(
        write(&playlist, &dir(), PathStyle::Relative),
        "#EXTM3U\n\
         #EXTINF:276,Rush - Tom Sawyer\n\
         ../Rush/Moving Pictures/01 Tom Sawyer.flac\n\
         local.mp3\n\
         #EXTINF:-1,Radio Two lines\n\
         http://radio.example/stream\n\
         ../../elsewhere/x.opus\n"
    );
    assert_eq!(
        write(&playlist, &dir(), PathStyle::Absolute).lines().nth(2),
        Some("/music/Rush/Moving Pictures/01 Tom Sawyer.flac")
    );
}

#[test]
fn awkward_names_are_written_so_they_read_back() {
    let awkward = [
        "/music/Playlists/#1 Hit.flac",
        "/music/Playlists/ leading space.flac",
        "/music/Playlists/line\nbreak.flac",
        "/music/Playlists/back\\slash.flac",
        "/music/Playlists/http://not-a-url.flac",
        "/music/Playlists/file:odd.flac",
        "/music/Playlists/C:/drive-like.flac",
    ];
    let playlist = M3u {
        entries: awkward.iter().map(|&name| M3uEntry::path(name)).collect(),
    };
    let text = write(&playlist, &dir(), PathStyle::Relative);
    assert!(text.contains("\n./#1 Hit.flac\n"), "{text}");
    assert!(
        text.contains("file:///music/Playlists/%20leading%20space.flac"),
        "{text}"
    );
    assert_eq!(read(text.as_bytes(), &dir()), playlist);
}

#[test]
fn the_committed_fixtures() {
    let manifest = sap_fixtures::Manifest::load().unwrap();
    let fixtures = sap_fixtures::fixtures_dir();
    for fixture in &manifest.playlists {
        let file = fixtures.join(&fixture.path);
        let bytes = std::fs::read(&file).unwrap();
        let playlist = read(&bytes, file.parent().unwrap());
        let expected: Vec<Target> = fixture
            .entries
            .iter()
            .map(|entry| Target::Path(fixtures.join(entry)))
            .collect();
        assert_eq!(paths(&playlist), expected, "{}", fixture.path);
    }
    let extended = read(
        &std::fs::read(fixtures.join("playlists/extended.m3u8")).unwrap(),
        &fixtures.join("playlists"),
    );
    assert_eq!(
        extended.entries[1].title.as_deref(),
        Some("Björk & Sigur Rós - Ünïcödé Sóng ★ 東京 🎵")
    );
}

/// Path components with spaces, punctuation, non-ASCII text and the characters a playlist
/// treats specially.
fn component() -> impl Strategy<Value = String> {
    prop_oneof![
        "[a-zA-Z0-9 ._-]{1,12}",
        "[#%:\\\\ éß東🎵]{1,4}[a-z]{0,3}",
        Just("dots..".to_owned()),
    ]
    .prop_filter("not . or ..", |name| name != "." && name != "..")
}

fn entry() -> impl Strategy<Value = M3uEntry> {
    let path = prop::collection::vec(component(), 1..5)
        .prop_map(|parts| Target::Path(PathBuf::from(format!("/{}", parts.join("/")))));
    // `file:` URIs read back as paths, so only other schemes are kept as URIs.
    let uri = "[a-z]{2,6}://[a-z0-9./]{1,12}"
        .prop_filter("not file:", |uri| !uri.starts_with("file:"))
        .prop_map(Target::Uri);
    let title = prop::option::of("[^\r\n]{0,20}").prop_map(|title| {
        title
            .map(|title| title.trim().to_owned())
            .filter(|title| !title.is_empty())
    });
    let duration =
        prop::option::of(0..100_000_u64).prop_map(|seconds| seconds.map(Duration::from_secs));
    (prop_oneof![4 => path, 1 => uri], title, duration).prop_map(|(target, title, duration)| {
        M3uEntry {
            target,
            title,
            duration,
        }
    })
}

proptest! {
    #[test]
    fn writing_then_reading_gives_the_same_playlist(
        entries in prop::collection::vec(entry(), 0..8),
        relative in any::<bool>(),
    ) {
        let playlist = M3u { entries };
        let style = if relative { PathStyle::Relative } else { PathStyle::Absolute };
        let text = write(&playlist, &dir(), style);
        prop_assert_eq!(read(text.as_bytes(), &dir()), playlist);
    }
}

#[cfg(unix)]
#[test]
fn paths_that_are_not_utf8_round_trip() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt as _;
    let name = PathBuf::from(OsString::from_vec(b"/music/bj\xF6rk.flac".to_vec()));
    let playlist = M3u {
        entries: vec![M3uEntry::path(name)],
    };
    let text = write(&playlist, &dir(), PathStyle::Relative);
    assert!(text.contains("file:///music/bj%F6rk.flac"));
    assert_eq!(read(text.as_bytes(), &dir()), playlist);
}

#[test]
fn names_that_can_be_files() {
    assert_eq!(valid_name("  Road Trip "), Some("Road Trip"));
    assert_eq!(valid_name("AC/DC"), None);
    assert_eq!(valid_name(".hidden"), None);
    assert_eq!(valid_name("   "), None);
    assert_eq!(valid_name("Mix\0"), None);
}

fn filters(list: &FilterList) -> Vec<(usize, &str)> {
    list.lines
        .iter()
        .map(|line| (line.line, line.text.as_str()))
        .collect()
}

#[test]
fn filter_lines_skip_comments_and_blank_lines() {
    let text = "# sap filter playlist\ngenre=rock year=1970..1979\n\n  artist==\"Pink Floyd\"  \n   # indented comment\nalbum=\"dark side\" -t=live\n";
    assert_eq!(
        filters(&read_filters(text.as_bytes())),
        [
            (2, "genre=rock year=1970..1979"),
            (4, "artist==\"Pink Floyd\""),
            (6, "album=\"dark side\" -t=live"),
        ]
    );
}

#[test]
fn filter_lines_read_crlf_and_drop_a_bom() {
    let bytes = b"\xEF\xBB\xBFgenre=rock\r\n# note\r\nyear>1970";
    assert_eq!(
        filters(&read_filters(bytes)),
        [(1, "genre=rock"), (3, "year>1970")]
    );
}

#[test]
fn filter_lines_read_cr_line_ends() {
    assert_eq!(
        filters(&read_filters(b"genre=rock\r# note\ryear>1970\r")),
        [(1, "genre=rock"), (3, "year>1970")]
    );
}

#[test]
fn a_filter_line_that_isnt_utf8_is_read_as_windows_1252() {
    assert_eq!(
        filters(&read_filters(b"artist=Bj\xF6rk\n")),
        [(1, "artist=Björk")]
    );
}

#[test]
fn a_new_filter_playlist_starts_with_the_header() {
    let text = write_filters(["genre=rock", "  artist=Rush\nyear<1980 "]);
    assert_eq!(
        text,
        format!("{FILTERS_HEADER}\ngenre=rock\nartist=Rush year<1980\n")
    );
    assert_eq!(
        read_filters(write_filters([]).as_bytes()),
        FilterList::default()
    );
}

#[test]
fn appending_a_filter_keeps_the_files_text() {
    let text = "# mine\ngenre=rock\n\n# the end\n";
    let appended = append_filter(text.as_bytes(), " year>1970 ");
    assert_eq!(
        String::from_utf8(appended).unwrap(),
        format!("{text}year>1970\n")
    );
}

#[test]
fn an_appended_filter_ends_its_line_as_the_file_does() {
    assert_eq!(append_filter(b"a=1", "b=2"), b"a=1\nb=2\n");
    assert_eq!(
        append_filter(b"a=1\r\nb=2", "c=3"),
        b"a=1\r\nb=2\r\nc=3\r\n"
    );
    assert_eq!(append_filter(b"a=1\rb=2", "c=3"), b"a=1\rb=2\rc=3\r");
    assert_eq!(append_filter(b"a=1\r", "b=2"), b"a=1\rb=2\r");
    assert_eq!(append_filter(b"", "a=1"), b"a=1\n");
    assert_eq!(
        append_filter(b"\xEF\xBB\xBFa=1\n", "b=2"),
        b"\xEF\xBB\xBFa=1\nb=2\n"
    );
}

#[test]
fn appending_to_a_file_that_isnt_utf8_writes_it_as_utf8() {
    let appended = append_filter(b"artist=Bj\xF6rk\n", "genre=pop");
    assert_eq!(
        String::from_utf8(appended).unwrap(),
        "artist=Björk\ngenre=pop\n"
    );
}

/// A filter as typed: no line breaks, and not a comment once trimmed.
fn filter_text() -> impl Strategy<Value = String> {
    "[^\r\n]{0,30}".prop_filter("a filter", |text| {
        let text = text.trim();
        !text.is_empty() && !text.starts_with('#')
    })
}

proptest! {
    #[test]
    fn writing_then_reading_filters_gives_them_back(
        lines in prop::collection::vec(filter_text(), 0..8),
    ) {
        let text = write_filters(lines.iter().map(String::as_str));
        let read: Vec<String> = read_filters(text.as_bytes())
            .lines
            .into_iter()
            .map(|line| line.text)
            .collect();
        let trimmed: Vec<String> = lines.iter().map(|line| line.trim().to_owned()).collect();
        prop_assert_eq!(read, trimmed);
    }

    #[test]
    fn appending_then_reading_adds_one_filter(
        lines in prop::collection::vec(filter_text(), 0..6),
        added in filter_text(),
    ) {
        let text = write_filters(lines.iter().map(String::as_str));
        let before = read_filters(text.as_bytes()).lines;
        let after = read_filters(&append_filter(text.as_bytes(), &added)).lines;
        prop_assert_eq!(&after[..before.len()], &before[..]);
        prop_assert_eq!(after.len(), before.len() + 1);
        prop_assert_eq!(after[before.len()].text.as_str(), added.trim());
    }
}

#[test]
fn replacing_a_filter_line_keeps_the_others_and_its_line_end() {
    let text = "# mine\r\ngenre=rock\r\n\r\nartist=Rush\n# end";
    let replaced = replace_filter_line(text.as_bytes(), 2, "genre=rock", " genre=rock year<1980 ");
    assert_eq!(
        String::from_utf8(replaced.unwrap()).unwrap(),
        "# mine\r\ngenre=rock year<1980\r\n\r\nartist=Rush\n# end"
    );
    let last = replace_filter_line(b"a=1\nb=2", 2, "b=2", "c=3");
    assert_eq!(
        last.as_deref(),
        Some(&b"a=1\nc=3"[..]),
        "no line end to keep"
    );
    let bom = replace_filter_line(b"\xEF\xBB\xBFa=1\n", 1, "a=1", "b=2");
    assert_eq!(
        bom.as_deref(),
        Some(&b"\xEF\xBB\xBFb=2\n"[..]),
        "the byte-order mark stays"
    );
}

#[test]
fn a_filter_line_that_isnt_what_it_was_is_not_replaced() {
    let text = b"# mine\ngenre=rock\n";
    assert_eq!(
        replace_filter_line(text, 2, "genre=pop", "x=1"),
        None,
        "changed"
    );
    assert_eq!(
        replace_filter_line(text, 1, "# mine", "x=1"),
        None,
        "a comment"
    );
    assert_eq!(
        replace_filter_line(text, 3, "", "x=1"),
        None,
        "past the end"
    );
    assert_eq!(replace_filter_line(text, 0, "", "x=1"), None);
}

#[test]
fn replacing_a_filter_line_in_a_file_of_cr_lines() {
    assert_eq!(
        replace_filter_line(b"a=1\rb=2\rc=3", 2, "b=2", "d=4").unwrap(),
        b"a=1\rd=4\rc=3"
    );
}

#[test]
fn replacing_a_line_of_a_file_that_isnt_utf8_writes_it_as_utf8() {
    let replaced = replace_filter_line(
        b"artist=Bj\xF6rk\ngenre=pop\n",
        2,
        "genre=pop",
        "genre=rock",
    );
    assert_eq!(
        String::from_utf8(replaced.unwrap()).unwrap(),
        "artist=Björk\ngenre=rock\n"
    );
}

#[test]
fn removing_an_entry_takes_its_extinf_and_keeps_everything_else() {
    let text = "#EXTM3U\r\n#PLAYLIST:Road Trip\r\n#EXTINF:281,Rush - Tom Sawyer\r\nTom Sawyer.flac\r\n# note\r\n/abs/YYZ.flac\r\n#EXTINF:-1,Radio\r\nhttp://radio.example/stream\r\n";
    let playlist = read(text.as_bytes(), &dir());
    let cut = |index: usize| {
        String::from_utf8(
            remove_entry(text.as_bytes(), index, &playlist.entries[index], &dir()).unwrap(),
        )
        .unwrap()
    };
    assert_eq!(
        cut(0),
        "#EXTM3U\r\n#PLAYLIST:Road Trip\r\n# note\r\n/abs/YYZ.flac\r\n#EXTINF:-1,Radio\r\nhttp://radio.example/stream\r\n"
    );
    assert_eq!(
        cut(1),
        "#EXTM3U\r\n#PLAYLIST:Road Trip\r\n#EXTINF:281,Rush - Tom Sawyer\r\nTom Sawyer.flac\r\n# note\r\n#EXTINF:-1,Radio\r\nhttp://radio.example/stream\r\n",
        "a bare path"
    );
    assert_eq!(
        cut(2),
        "#EXTM3U\r\n#PLAYLIST:Road Trip\r\n#EXTINF:281,Rush - Tom Sawyer\r\nTom Sawyer.flac\r\n# note\r\n/abs/YYZ.flac\r\n",
        "the last"
    );
    let after = cut(1);
    assert_eq!(
        read(after.as_bytes(), &dir()).entries,
        [playlist.entries[0].clone(), playlist.entries[2].clone()]
    );
}

#[test]
fn an_entry_that_moved_is_not_removed() {
    let text = b"a.flac\nb.flac\n";
    let playlist = read(text, &dir());
    assert_eq!(remove_entry(text, 0, &playlist.entries[1], &dir()), None);
    assert_eq!(
        remove_entry(text, 2, &playlist.entries[1], &dir()),
        None,
        "past the end"
    );
}

#[test]
fn removing_an_entry_from_a_file_of_cr_lines() {
    let text = b"#EXTM3U\r#EXTINF:1,One\rone.flac\rtwo.flac\r";
    let playlist = read(text, &dir());
    assert_eq!(
        remove_entry(text, 0, &playlist.entries[0], &dir()).unwrap(),
        b"#EXTM3U\rtwo.flac\r"
    );
}

#[test]
fn removing_from_a_legacy_file_keeps_its_bytes() {
    let text = b"\xEF\xBB\xBFBj\xF6rk.mp3\nYYZ.flac\n";
    let bom = b"\xEF\xBB\xBF";
    let legacy = b"Bj\xF6rk.mp3\nYYZ.flac\n";
    let playlist = read(legacy, &dir());
    assert_eq!(
        remove_entry(legacy, 1, &playlist.entries[1], &dir()).as_deref(),
        Some(&b"Bj\xF6rk.mp3\n"[..]),
        "Windows-1252 left as it is"
    );
    let with_bom = read(text, &dir());
    let removed = remove_entry(text, 0, &with_bom.entries[0], &dir()).unwrap();
    assert_eq!(removed, [&bom[..], b"YYZ.flac\n"].concat(), "the BOM stays");
}

#[test]
fn removing_a_filter_line_keeps_the_rest() {
    let text = b"# mine\ngenre=rock\n\nartist=Rush\n# end\n";
    assert_eq!(
        remove_filter_line(text, 4, " artist=Rush ").as_deref(),
        Some(&b"# mine\ngenre=rock\n\n# end\n"[..])
    );
    assert_eq!(
        remove_filter_line(b"genre=rock", 1, "genre=rock").as_deref(),
        Some(&b""[..]),
        "the only line, without a line end"
    );
    assert_eq!(remove_filter_line(text, 4, "artist=Yes"), None, "changed");
    assert_eq!(remove_filter_line(text, 1, "# mine"), None, "a comment");
    assert_eq!(remove_filter_line(text, 3, ""), None, "a blank line");
    assert_eq!(remove_filter_line(text, 9, "x"), None);
    assert_eq!(remove_filter_line(text, 0, "x"), None);
}
