// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! Plays files through the audio engine, one after another without gaps, for listening.
//!
//! ```text
//! cargo run -p sap-audio --example play -- FILE... [--backend auto|pipewire|pulseaudio|alsa|jack]
//!                                                 [--device ID_OR_NAME] [--list]
//! ```
//!
//! Type a command and Enter: `p` pause or resume, `s SECONDS` seek, `v PERCENT` volume, `m` mute
//! or unmute, `i` status, `d [DEVICE]` switch device, `q` quit.

use std::error::Error;
use std::fs::File;
use std::io::{self, BufRead as _, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use sap_audio::engine::{AudioEngine, EngineOptions, NextTrack, PlayerCommand, PlayerEvent};
use sap_audio::output::{Backend, CpalOutput, OutputBackend as _};
use sap_core::model::{AudioProperties, Codec, Locator, Track};
use sap_core::ports::{MediaStream, SourceError, StreamOpener};
use sap_core::queue::{EntryId, PlayQueue, QueueOp};

struct FileStream(File);

impl Read for FileStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Seek for FileStream {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.0.seek(pos)
    }
}

impl MediaStream for FileStream {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        self.0.metadata().ok().map(|metadata| metadata.len())
    }
}

struct Files;

impl StreamOpener for Files {
    fn open(&self, locator: &Locator) -> Result<Box<dyn MediaStream>, SourceError> {
        let path = locator
            .as_path()
            .unwrap_or_else(|| std::path::Path::new(""));
        File::open(path)
            .map(|file| Box::new(FileStream(file)) as Box<dyn MediaStream>)
            .map_err(|error| SourceError::Item {
                location: locator.to_string(),
                source: Box::new(error),
            })
    }
}

/// The command line.
#[derive(Default)]
struct Args {
    files: Vec<PathBuf>,
    backend: Backend,
    device: Option<String>,
    list: bool,
}

impl Args {
    fn parse() -> Result<Self, Box<dyn Error>> {
        let mut parsed = Self::default();
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--backend" => {
                    parsed.backend = args.next().ok_or("--backend needs a value")?.parse()?;
                }
                "--device" => parsed.device = Some(args.next().ok_or("--device needs a value")?),
                "--list" => parsed.list = true,
                _ => parsed.files.push(PathBuf::from(arg)),
            }
        }
        Ok(parsed)
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let Args {
        files,
        backend,
        device,
        list,
    } = Args::parse()?;
    let output = CpalOutput::new(backend);
    if list {
        for info in output.devices()? {
            let mark = if info.is_default { "*" } else { " " };
            println!("{mark} {}  ({})", info.id, info.name);
        }
        return Ok(());
    }
    if files.is_empty() {
        return Err("usage: play FILE... [--backend B] [--device D] [--list]".into());
    }

    let (sender, events) = mpsc::channel();
    let sink = Arc::new(move |event: PlayerEvent| {
        println!("event: {event:?}");
        let _ = sender.send(event);
    });
    let engine = AudioEngine::spawn(
        EngineOptions {
            backend: Box::new(output),
            device,
            opener: Arc::new(Files),
            volume: 100,
            muted: false,
        },
        sink,
    )?;
    let player = engine.handle();
    let mut queue = PlayQueue::new();
    let locators: Vec<Locator> = files.into_iter().map(Locator::File).collect();
    let tracks = locators
        .iter()
        .map(|locator| {
            Arc::new(Track::untagged(
                locator.clone(),
                AudioProperties::new(Codec::Flac),
            ))
        })
        .collect();
    let entries = queue.apply(QueueOp::Append(tracks));
    // Each track as it starts sets the one after it to follow.
    let next_after = |entry: EntryId| {
        let index = entries.iter().position(|e| *e == entry)? + 1;
        Some(NextTrack {
            entry: *entries.get(index)?,
            locator: locators[index].clone(),
            gain: 1.0,
        })
    };
    player.send(PlayerCommand::Load {
        entry: entries[0],
        locator: locators[0].clone(),
        gain: 1.0,
        start_at: Duration::ZERO,
        paused: false,
    })?;

    // Commands from stdin, on their own thread so the end of the track ends the program.
    let (lines, input) = mpsc::channel();
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            if lines.send(line).is_err() {
                break;
            }
        }
    });
    let mut muted = false;
    'run: loop {
        while let Ok(event) = events.try_recv() {
            match event {
                PlayerEvent::Started { entry, .. } | PlayerEvent::Advanced { to: entry, .. } => {
                    player.send(PlayerCommand::SetNext(next_after(entry)))?;
                }
                PlayerEvent::Finished(_) | PlayerEvent::Stopped => break 'run,
                PlayerEvent::Error { .. } if player.status().entry.is_none() => break 'run,
                _ => {}
            }
        }
        let Ok(line) = input.recv_timeout(Duration::from_millis(100)) else {
            continue;
        };
        let command = match command(&line, &mut muted)? {
            Typed::Command(command) => command,
            Typed::Status => {
                println!("{:?}", player.status());
                continue;
            }
            Typed::Quit => break 'run,
            Typed::Unknown => {
                println!("p | s SECONDS | v PERCENT | m | i | d [DEVICE] | q");
                continue;
            }
        };
        player.send(command)?;
    }
    Ok(())
}

/// What a line typed asks for.
enum Typed {
    Command(PlayerCommand),
    Status,
    Quit,
    Unknown,
}

/// Reads a typed `line`; `muted` is flipped by `m`.
fn command(line: &str, muted: &mut bool) -> Result<Typed, Box<dyn Error>> {
    let mut words = line.split_whitespace();
    let command = match (words.next(), words.next()) {
        (Some("p"), _) => PlayerCommand::Toggle,
        (Some("s"), Some(seconds)) => {
            PlayerCommand::Seek(Duration::from_secs_f64(seconds.parse()?))
        }
        (Some("v"), Some(percent)) => PlayerCommand::SetVolume(percent.parse()?),
        (Some("m"), _) => {
            *muted = !*muted;
            PlayerCommand::SetMute(*muted)
        }
        (Some("d"), device) => PlayerCommand::SetDevice(device.map(str::to_owned)),
        (Some("i"), _) => return Ok(Typed::Status),
        (Some("q"), _) => return Ok(Typed::Quit),
        _ => return Ok(Typed::Unknown),
    };
    Ok(Typed::Command(command))
}
