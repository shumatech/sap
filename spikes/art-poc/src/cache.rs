// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! A sketch of the planned `ArtworkCache`: encoded protocols keyed by (image, cell box,
//! protocol), filled by a worker thread so the UI never decodes or encodes.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use image::DynamicImage;
use image::imageops::FilterType;
use ratatui::layout::Size;
use ratatui_image::Resize;
use ratatui_image::picker::Picker;
use ratatui_image::protocol::Protocol;

use crate::blocks::{self, Cells};
use crate::caps::ArtMode;

/// What an encoded image is for: which album, how many cells, which protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    pub(crate) album: usize,
    pub(crate) cols: u16,
    pub(crate) rows: u16,
    pub(crate) mode: ArtMode,
}

/// Encoded artwork: a ratatui-image protocol, or cells from the spike's own text renderer.
pub(crate) enum Art {
    Image(Protocol),
    Text(Cells),
}

/// A cache lookup.
pub(crate) enum Lookup<'a> {
    Ready(&'a Art),
    Pending,
    Failed,
}

/// Counters shown in the status bar.
#[derive(Debug, Default, Clone)]
pub(crate) struct Stats {
    pub(crate) hits: Cell<u64>,
    pub(crate) misses: Cell<u64>,
    pub(crate) encoded: u64,
    pub(crate) failed: u64,
    pub(crate) last_decode: Duration,
    pub(crate) last_resize: Duration,
    pub(crate) last_encode: Duration,
    pub(crate) total_work: Duration,
}

struct Job {
    generation: u64,
    key: Key,
    path: PathBuf,
    picker: Picker,
}

struct Done {
    generation: u64,
    key: Key,
    result: Result<Art, String>,
    decode: Option<Duration>,
    resize: Duration,
    encode: Duration,
}

/// Decodes, resizes and encodes. Decoded images are kept, so a new size or protocol only pays for
/// the resize and encode.
#[derive(Default)]
struct Worker {
    decoded: HashMap<PathBuf, Result<Arc<DynamicImage>, String>>,
}

impl Worker {
    fn handle(&mut self, job: &Job) -> Done {
        let mut decode = None;
        let image = self
            .decoded
            .entry(job.path.clone())
            .or_insert_with(|| {
                let start = Instant::now();
                let image = image::open(&job.path)
                    .map(Arc::new)
                    .map_err(|error| error.to_string());
                decode = Some(start.elapsed());
                image
            })
            .clone();
        let (result, resize, encode) = match image {
            Ok(image) => encode(&image, job.key, &job.picker),
            Err(error) => (Err(error), Duration::ZERO, Duration::ZERO),
        };
        Done {
            generation: job.generation,
            key: job.key,
            result,
            decode,
            resize,
            encode,
        }
    }
}

/// Resizes to the exact pixel box of the cells (or the text renderer's sample grid), then
/// encodes. Returns both timings.
pub(crate) fn encode(
    image: &DynamicImage,
    key: Key,
    picker: &Picker,
) -> (Result<Art, String>, Duration, Duration) {
    if let Some(symbols) = key.mode.symbols() {
        let start = Instant::now();
        let grid = blocks::sample(image, key.cols, key.rows);
        let resize = start.elapsed();
        let start = Instant::now();
        let cells = blocks::render(&grid, symbols);
        return (Ok(Art::Text(cells)), resize, start.elapsed());
    }
    let font = picker.font_size();
    let width = u32::from(key.cols) * u32::from(font.width);
    let height = u32::from(key.rows) * u32::from(font.height);
    let start = Instant::now();
    let resized = image.resize_exact(width, height, FilterType::Triangle);
    let resize = start.elapsed();
    let start = Instant::now();
    let result = picker
        .new_protocol(resized, Size::new(key.cols, key.rows), Resize::Fit(None))
        .map(Art::Image)
        .map_err(|error| error.to_string());
    (result, resize, start.elapsed())
}

enum Backend {
    Thread {
        jobs: Sender<Job>,
        done: Receiver<Done>,
    },
    /// Encodes during `request`, for tests.
    #[cfg(test)]
    Inline {
        worker: Box<Worker>,
        done: Vec<Done>,
    },
}

/// The cache. Lookups never block; misses are requested after the frame is drawn.
pub(crate) struct ArtCache {
    ready: HashMap<Key, Art>,
    failed: HashSet<Key>,
    pending: HashSet<Key>,
    generation: u64,
    backend: Backend,
    pub(crate) stats: Stats,
}

impl ArtCache {
    /// A cache with a worker thread.
    pub(crate) fn threaded() -> Self {
        let (jobs, job_rx) = mpsc::channel::<Job>();
        let (done_tx, done) = mpsc::channel();
        thread::spawn(move || {
            let mut worker = Worker::default();
            for job in job_rx {
                if done_tx.send(worker.handle(&job)).is_err() {
                    break;
                }
            }
        });
        Self::new(Backend::Thread { jobs, done })
    }

    /// A cache that encodes synchronously, for tests.
    #[cfg(test)]
    pub(crate) fn synchronous() -> Self {
        Self::new(Backend::Inline {
            worker: Box::default(),
            done: Vec::new(),
        })
    }

    fn new(backend: Backend) -> Self {
        Self {
            ready: HashMap::new(),
            failed: HashSet::new(),
            pending: HashSet::new(),
            generation: 0,
            backend,
            stats: Stats::default(),
        }
    }

    pub(crate) fn lookup(&self, key: Key) -> Lookup<'_> {
        if let Some(protocol) = self.ready.get(&key) {
            self.stats.hits.set(self.stats.hits.get() + 1);
            Lookup::Ready(protocol)
        } else if self.failed.contains(&key) {
            Lookup::Failed
        } else {
            self.stats.misses.set(self.stats.misses.get() + 1);
            Lookup::Pending
        }
    }

    /// Asks the worker for `key` unless it's cached, failed or already on its way.
    pub(crate) fn request(&mut self, key: Key, path: PathBuf, picker: &Picker) {
        if self.ready.contains_key(&key) || self.failed.contains(&key) || !self.pending.insert(key)
        {
            return;
        }
        let job = Job {
            generation: self.generation,
            key,
            path,
            picker: picker.clone(),
        };
        match &mut self.backend {
            Backend::Thread { jobs, .. } => {
                // A dead worker leaves the key pending, which shows as a placeholder.
                let _ = jobs.send(job);
            }
            #[cfg(test)]
            Backend::Inline { worker, done } => done.push(worker.handle(&job)),
        }
    }

    /// Takes finished work. Returns whether anything new is ready to draw.
    pub(crate) fn poll(&mut self) -> bool {
        let finished: Vec<Done> = match &mut self.backend {
            Backend::Thread { done, .. } => done.try_iter().collect(),
            #[cfg(test)]
            Backend::Inline { done, .. } => std::mem::take(done),
        };
        let mut changed = false;
        for done in finished {
            if done.generation != self.generation {
                continue;
            }
            self.pending.remove(&done.key);
            if let Some(decode) = done.decode {
                self.stats.last_decode = decode;
                self.stats.total_work += decode;
            }
            self.stats.last_resize = done.resize;
            self.stats.last_encode = done.encode;
            self.stats.total_work += done.resize + done.encode;
            if let Ok(protocol) = done.result {
                self.stats.encoded += 1;
                self.ready.insert(done.key, protocol);
            } else {
                self.stats.failed += 1;
                self.failed.insert(done.key);
            }
            changed = true;
        }
        changed
    }

    /// Forgets everything, including work in flight. Needed after kitty images are deleted,
    /// because a kitty protocol only transmits its image the first time it's drawn.
    pub(crate) fn clear(&mut self) {
        self.ready.clear();
        self.failed.clear();
        self.pending.clear();
        self.generation += 1;
    }

    pub(crate) fn len(&self) -> usize {
        self.ready.len()
    }

    pub(crate) fn pending(&self) -> usize {
        self.pending.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library;

    fn key(album: usize) -> Key {
        Key {
            album,
            cols: 8,
            rows: 4,
            mode: ArtMode::Halfblocks,
        }
    }

    fn cover(index: usize) -> PathBuf {
        library::fixture_covers()[index].cover.clone()
    }

    #[test]
    fn a_miss_is_requested_then_ready() {
        let mut cache = ArtCache::synchronous();
        let picker = Picker::halfblocks();
        assert!(matches!(cache.lookup(key(0)), Lookup::Pending));
        cache.request(key(0), cover(0), &picker);
        assert_eq!(cache.pending(), 1);
        assert!(cache.poll());
        assert!(matches!(cache.lookup(key(0)), Lookup::Ready(_)));
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.stats.encoded, 1);
        // A second request for a cached key does nothing.
        cache.request(key(0), cover(0), &picker);
        assert!(!cache.poll());
    }

    #[test]
    fn broken_images_fail_once() {
        let mut cache = ArtCache::synchronous();
        let broken = library::fixture_covers()
            .into_iter()
            .position(|album| album.title == "Not an image")
            .unwrap();
        cache.request(key(broken), cover(broken), &Picker::halfblocks());
        cache.poll();
        assert!(matches!(cache.lookup(key(broken)), Lookup::Failed));
        assert_eq!(cache.stats.failed, 1);
    }

    #[test]
    fn clearing_drops_work_in_flight() {
        let mut cache = ArtCache::synchronous();
        cache.request(key(0), cover(0), &Picker::halfblocks());
        cache.clear();
        assert!(!cache.poll());
        assert_eq!(cache.len(), 0);
    }

    #[test]
    fn the_worker_thread_delivers() {
        let mut cache = ArtCache::threaded();
        cache.request(key(1), cover(1), &Picker::halfblocks());
        let deadline = Instant::now() + Duration::from_secs(10);
        while !cache.poll() {
            assert!(Instant::now() < deadline, "the worker never answered");
            thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(cache.lookup(key(1)), Lookup::Ready(_)));
    }
}
