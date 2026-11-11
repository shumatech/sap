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
