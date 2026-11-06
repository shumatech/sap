// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! `--bench`: decode, resize and encode timings per protocol and size, and embedded-art
//! extraction timings with lofty.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use image::DynamicImage;
use lofty::config::ParseOptions;
use lofty::prelude::TaggedFileExt as _;
use lofty::probe::Probe as FileProbe;
use ratatui_image::FontSize;
use ratatui_image::picker::Picker;
use ratatui_image::protocol::Protocol;

use crate::cache::{self, Art, Key};
use crate::caps::{self, ArtMode, art_cols};
use crate::library::Album;

/// Artwork heights used by sap: list entries, the compact player and the expanded player.
const ROWS: [u16; 3] = [3, 4, 8];

/// Timing repeats per extraction; the fastest is reported, so the page cache is warm.
const REPEATS: usize = 5;

pub(crate) fn run(
    albums: &[Album],
    cell: Option<(u16, u16)>,
    extract: &[PathBuf],
    kind: caps::ProbeKind,
) -> Result<()> {
    let picker = if let Some((width, height)) = cell {
        #[expect(deprecated, reason = "the only way to set a cell size without probing")]
        Picker::from_fontsize(FontSize::new(width, height))
    } else {
        let probe = caps::probe(kind);
        println!("{}", probe.summary());
        probe.picker
    };
    let font = picker.font_size();
    println!(
        "cell {}×{} px · text fallback: {}\n",
        font.width,
        font.height,
        caps::halfblocks_label()
    );

    let images = decode(albums);
    if images.is_empty() {
        println!("no decodable covers");
    } else {
        encode_table(&images, &picker);
    }

    let mut files = audio_files(&sap_fixtures::testdata_dir().join("music"));
    files.extend(extract.iter().cloned());
    extraction_table(&files)
}

fn decode(albums: &[Album]) -> Vec<DynamicImage> {
    let mut images = Vec::new();
    let mut times = Vec::new();
    for album in albums {
        let start = Instant::now();
        if let Ok(image) = image::open(&album.cover) {
            times.push(start.elapsed());
            images.push(image);
        }
    }
    if let Some(first) = images.first() {
        println!(
            "decode: {} covers (first is {}×{}), {}",
            images.len(),
            first.width(),
            first.height(),
            summary(&times)
        );
    }
    images
}

fn encode_table(images: &[DynamicImage], picker: &Picker) {
    let font = picker.font_size();
    println!(
        "\n{:<20} {:>6} {:>9} {:>10} {:>10} {:>10} {:>10} {:>10}",
        "protocol", "cells", "pixels", "resize", "encode", "p95", "max", "bytes"
    );
    for mode in [
        ArtMode::Halfblocks,
        ArtMode::Sixel,
        ArtMode::Kitty,
        ArtMode::Iterm2,
        ArtMode::Blocks,
        ArtMode::Sextants,
    ] {
        let mut picker = picker.clone();
        if let Some(protocol) = mode.protocol() {
            picker.set_protocol_type(protocol);
        }
        for rows in ROWS {
            let cols = art_cols(rows, font);
            let key = Key {
                album: 0,
                cols,
                rows,
                mode,
            };
            let mut resizes = Vec::new();
            let mut encodes = Vec::new();
            let mut bytes = Vec::new();
            for image in images {
                let (result, resize, encode) = cache::encode(image, key, &picker);
                resizes.push(resize);
                encodes.push(encode);
                if let Ok(Art::Image(protocol)) = result {
                    bytes.push(protocol_bytes(&protocol, cols, rows, font));
                }
            }
            let (_, p95, max) = stats(&encodes);
            println!(
                "{:<20} {:>6} {:>9} {:>8.2}ms {:>8.2}ms {:>8.2}ms {:>8.2}ms {:>10}",
                mode.label(),
                format!("{cols}×{rows}"),
                format!(
                    "{}×{}",
                    u32::from(cols) * u32::from(font.width),
                    u32::from(rows) * u32::from(font.height)
                ),
                ms(mean(&resizes)),
                ms(mean(&encodes)),
                ms(p95),
                ms(max),
                bytes
                    .iter()
                    .sum::<usize>()
                    .checked_div(bytes.len())
                    .map_or_else(|| "-".to_owned(), |b| b.to_string()),
            );
        }
    }
}

/// The size of what's written to the terminal. Only sixel exposes its data; kitty is estimated
/// from its format (base64 RGBA), and the others are left out.
fn protocol_bytes(protocol: &Protocol, cols: u16, rows: u16, font: FontSize) -> usize {
    match protocol {
        Protocol::Sixel(sixel) => sixel.data.len(),
        Protocol::Kitty(_) => {
            let pixels = usize::from(cols)
                * usize::from(font.width)
                * usize::from(rows)
                * usize::from(font.height);
            pixels * 4 * 4 / 3
        }
        Protocol::Halfblocks(_) | Protocol::ITerm2(_) => 0,
    }
}

fn extraction_table(files: &[PathBuf]) -> Result<()> {
    if files.is_empty() {
        println!("\nno audio files for the extraction timings");
        return Ok(());
    }
    println!(
        "\n{:<60} {:>9} {:>11} {:>10} {:>10} {:>10}",
        "file (fastest of 5)", "art", "art bytes", "tags+art", "tags only", "decode"
    );
    let mut with_art = Vec::new();
    let mut without_art = Vec::new();
    let mut decodes = Vec::new();
    for file in files {
        let full = fastest(|| lofty::read_from_path(file).map(drop))
            .with_context(|| format!("couldn't read {}", file.display()))?;
        let tags_only = fastest(|| {
            FileProbe::open(file)?
                .options(ParseOptions::new().read_cover_art(false))
                .read()
                .map(drop)
        })?;
        let tagged = lofty::read_from_path(file)?;
        let picture = tagged
            .primary_tag()
            .or_else(|| tagged.first_tag())
            .and_then(|tag| tag.pictures().first());
        let (dimensions, size, decode) = match picture {
            Some(picture) => {
                let start = Instant::now();
                let image = image::load_from_memory(picture.data());
                let decode = start.elapsed();
                let dimensions = image.map_or_else(
                    |_| "broken".to_owned(),
                    |image| format!("{}×{}", image.width(), image.height()),
                );
                decodes.push(decode);
                (dimensions, picture.data().len().to_string(), ms(decode))
            }
            None => ("none".to_owned(), "-".to_owned(), 0.0),
        };
        with_art.push(full);
        without_art.push(tags_only);
        println!(
            "{:<60} {:>9} {:>11} {:>8.2}ms {:>8.2}ms {:>8.2}ms",
            short(file),
            dimensions,
            size,
            ms(full),
            ms(tags_only),
            decode
        );
    }
    println!(
        "\n{} files · tags+art {} · tags only {} · art decode {}",
        files.len(),
        summary(&with_art),
        summary(&without_art),
        summary(&decodes)
    );
    Ok(())
}

fn fastest<E>(mut run: impl FnMut() -> Result<(), E>) -> Result<Duration, E> {
    let mut best = Duration::MAX;
    for _ in 0..REPEATS {
        let start = Instant::now();
        run()?;
        best = best.min(start.elapsed());
    }
    Ok(best)
}

/// Audio files under `dir`, sorted.
fn audio_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else if sap_fixtures::is_audio_file(&path) {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

fn short(path: &Path) -> String {
    let text = path.display().to_string();
    let count = text.chars().count();
    if count <= 60 {
        text
    } else {
        let tail: String = text.chars().skip(count - 59).collect();
        format!("…{tail}")
    }
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn mean(times: &[Duration]) -> Duration {
    let count = u32::try_from(times.len()).unwrap_or(u32::MAX).max(1);
    times.iter().sum::<Duration>() / count
}

/// Mean, 95th percentile and maximum.
fn stats(times: &[Duration]) -> (Duration, Duration, Duration) {
    let mut sorted = times.to_vec();
    sorted.sort();
    let p95 = sorted
        .get((sorted.len() * 95 / 100).min(sorted.len().saturating_sub(1)))
        .copied()
        .unwrap_or_default();
    (mean(times), p95, sorted.last().copied().unwrap_or_default())
}

fn summary(times: &[Duration]) -> String {
    let (mean, p95, max) = stats(times);
    format!(
        "mean {:.2} ms, p95 {:.2} ms, max {:.2} ms",
        ms(mean),
        ms(p95),
        ms(max)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_of_nothing_are_zero() {
        assert_eq!(stats(&[]), (Duration::ZERO, Duration::ZERO, Duration::ZERO));
        let times: Vec<_> = (1..=20).map(Duration::from_millis).collect();
        let (mean, p95, max) = stats(&times);
        assert_eq!(mean, Duration::from_micros(10_500));
        assert_eq!(p95, Duration::from_millis(20));
        assert_eq!(max, Duration::from_millis(20));
    }

    #[test]
    fn finds_audio_files_recursively() {
        let files = audio_files(&sap_fixtures::fixtures_dir());
        assert!(files.len() >= 20, "{files:?}");
        assert!(files.iter().all(|file| sap_fixtures::is_audio_file(file)));
        assert!(files.windows(2).all(|pair| pair[0] <= pair[1]));
    }

    #[test]
    fn extracts_fixture_art() {
        let files = [sap_fixtures::path("audio/same-song.flac")];
        extraction_table(&files).unwrap();
    }

    #[test]
    fn shortens_long_paths_from_the_left() {
        let long = PathBuf::from("a/".repeat(40));
        assert_eq!(short(&long).chars().count(), 60);
        assert!(short(&long).starts_with('…'));
        assert_eq!(short(Path::new("short")), "short");
    }
}
