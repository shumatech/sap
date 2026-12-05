// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

//! `ArtworkCache`: encoded artwork, filled by a worker thread so the UI never loads, decodes or
//! encodes.
//!
//! The UI draws from the cache and collects the keys it used (see [`super::ArtPainter`]). After the
//! frame, [`ArtworkCache::update`] marks the hits as recently used and asks the worker for the
//! misses. When the worker finishes one, it calls the notify function so the app redraws, and
//! [`ArtworkCache::poll`] takes the result.
//!
//! The worker knows artwork by what it shows: the tracks of an album with the same cover, in the
//! folder or embedded in each, share one decoded image and one encoded result at each size. Only
//! the bytes are loaded again for each track, to see that they're the same.
//!
//! What the library holds can change while sap runs: a scan finds a new cover, or a source is
//! removed and its album ids are given to other albums. [`ArtworkCache::refresh_library`] has
//! albums and artists loaded again the next time they're drawn. They keep showing what they
//! showed until the new result is ready, and an unchanged image isn't decoded or encoded again.
//!
//! The cache knows artwork the same way: it remembers what each request shows, and keeps one
//! encoding of each picture at each size. Albums sharing a cover, and the many showing the
//! built-in image, hold one encoding between them and count once against the capacity; one the
//! cache has seen draws at once, without asking the worker. An encoding the worker made again
//! (its own few were full) is dropped for the one the cache has, so kitty isn't sent the picture
//! again under another id.
//!
//! Each slot on the screen (a list row's artwork, the player's) keeps what it showed last until
//! its new artwork is ready, instead of a placeholder: scrolling a list doesn't flash.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Write};
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use image::DynamicImage;
use image::imageops::FilterType;
use lru::LruCache;
use ratatui::layout::Rect;
use sap_core::model::{ArtKey, GenericArt};
use sap_core::ports::ArtProvider;

use super::caps::{Artwork, CellSize, GraphicsCaps, ImageProtocol, art_cols};
use super::encoder::{EncodedArt, Encoder, fit};
use super::generic::generic_image;

/// The pictures the worker has decoded, and the encodings it has made, in this process: for the
/// work budgets (DESIGN.md §7.7), which check that a frame doesn't redo either. Counting costs an
/// atomic addition beside a decode or an encode, which take far longer.
static DECODES: AtomicU64 = AtomicU64::new(0);
static ENCODES: AtomicU64 = AtomicU64::new(0);

/// How many pictures the artwork workers have decoded so far, in this process.
#[must_use]
pub fn decodes() -> u64 {
    DECODES.load(Ordering::Relaxed)
}

/// How many encodings the artwork workers have made so far, in this process.
#[must_use]
pub fn encodes() -> u64 {
    ENCODES.load(Ordering::Relaxed)
}

/// How many encoded pictures the cache keeps: several screens of list entries.
pub const DEFAULT_CAPACITY: usize = 256;

/// How many requests the cache remembers the picture of. Each costs only its key.
const SHOWS_CAPACITY: usize = 8192;

/// How many decoded images the worker keeps, so the same cover at another size isn't decoded
/// again.
const DECODED_CAPACITY: usize = 16;

/// How many encoded images the worker keeps, so the same cover for another track isn't encoded
/// again.
const ENCODED_CAPACITY: usize = 16;

/// Decoded images are shrunk to at most this many pixels on a side: more than the largest
/// artwork needs, and a 3000×3000 cover would otherwise take 27 MB.
const DECODED_MAX_SIDE: u32 = 640;

/// Deletes every kitty image and placement (`d=A` also frees the image data).
const KITTY_DELETE_ALL: &str = "\x1b_Ga=d,d=A,q=2\x1b\\";
/// The same, wrapped for tmux passthrough.
const KITTY_DELETE_ALL_TMUX: &str = "\x1bPtmux;\x1b\x1b_Ga=d,d=A,q=2\x1b\x1b\\\x1b\\";

/// Which artwork, at what size in cells, and how much of it shows. The mode and cell size are
/// the cache's own: changing them clears it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ArtRequest {
    /// The artwork.
    pub art: ArtKey,
    /// Width in cells.
    pub cols: u16,
    /// Height in cells.
    pub rows: u16,
    /// The rows from the top that are encoded: all of them, or fewer for an image cut off at the
    /// bottom, which can't be drawn in part.
    pub shown: u16,
}

impl ArtRequest {
    /// The whole of `art` at `cols` × `rows` cells.
    #[must_use]
    pub const fn new(art: ArtKey, cols: u16, rows: u16) -> Self {
        Self {
            art,
            cols,
            rows,
            shown: rows,
        }
    }

    /// The encoding's size and part, with what it shows.
    const fn picture(&self, content: Content) -> Picture {
        (content, self.cols, self.rows, self.shown)
    }
}

/// A picture's encoding by what it shows, its size in cells and the rows of it encoded.
type Picture = (Content, u16, u16, u16);

/// What artwork shows: a decoded image, by a hash of its bytes, or a built-in image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Content {
    Image(u64),
    Generic(GenericArt),
}

/// The result of a cache lookup.
pub enum Lookup<'a> {
    /// Ready to draw.
    Ready(&'a EncodedArt),
    /// Not encoded yet.
    Pending,
    /// It couldn't be encoded.
    Failed,
}

struct Job {
    generation: u64,
    /// How many times the library's artwork changed, so the worker forgets what it loaded before.
    library: u64,
    request: ArtRequest,
    encoder: Arc<Encoder>,
}

struct Done {
    generation: u64,
    request: ArtRequest,
    /// What it shows.
    content: Content,
    result: Result<Arc<EncodedArt>, String>,
}

/// Loads, decodes and encodes. Runs on the worker thread, or inline in a synchronous cache.
struct Worker {
    provider: Arc<dyn ArtProvider>,
    /// What each artwork showed when it was loaded.
    contents: LruCache<ArtKey, Content>,
    /// Decoded images by content.
    decoded: LruCache<u64, Arc<DynamicImage>>,
    /// Encoded images by content and size, for the generation they were made in: a kitty
    /// image sent on one screen isn't on the other.
    encoded: LruCache<Picture, Arc<EncodedArt>>,
    generation: u64,
    library: u64,
}

impl Worker {
    fn new(provider: Arc<dyn ArtProvider>) -> Self {
        Self {
            provider,
            contents: LruCache::new(nonzero(DEFAULT_CAPACITY)),
            decoded: LruCache::new(nonzero(DECODED_CAPACITY)),
            encoded: LruCache::new(nonzero(ENCODED_CAPACITY)),
            generation: 0,
            library: 0,
        }
    }

    fn handle(&mut self, job: &Job) -> Done {
        if job.generation != self.generation {
            self.encoded.clear();
            self.generation = job.generation;
        }
        if job.library != self.library {
            self.library = job.library;
            self.forget_library();
        }
        let request = &job.request;
        let content = self.content(&request.art);
        let key = request.picture(content);
        let result = if let Some(encoded) = self.encoded.get(&key) {
            Ok(Arc::clone(encoded))
        } else {
            let (width, height) = job.encoder.pixels(request.cols, request.rows);
            let image = match content {
                Content::Image(hash) => self
                    .decoded
                    .get(&hash)
                    .map(|image| fit(image, width, height)),
                Content::Generic(_) => None,
            };
            let mut image =
                image.unwrap_or_else(|| generic_image(generic_kind(&request.art), width, height));
            let shown = request.shown.min(request.rows);
            if shown < request.rows {
                // The top of the whole picture, not the picture squeezed into fewer rows.
                let (_, part) = job.encoder.pixels(request.cols, shown);
                image = image.crop_imm(0, 0, width, part);
            }
            ENCODES.fetch_add(1, Ordering::Relaxed);
            let encoded = job.encoder.encode(image, request.cols, shown).map(Arc::new);
            if let Ok(encoded) = &encoded {
                self.encoded.put(key, Arc::clone(encoded));
            }
            encoded
        };
        Done {
            generation: job.generation,
            request: job.request.clone(),
            content,
            result,
        }
    }

    /// What `art` shows, loading it the first time and decoding it if the image is new. Missing
    /// or unreadable artwork falls back to the built-in image, as DESIGN.md §3.6 describes.
    fn content(&mut self, art: &ArtKey) -> Content {
        if matches!(art, ArtKey::Generic(_)) {
            return Content::Generic(generic_kind(art));
        }
        match self.contents.get(art) {
            Some(&Content::Image(hash)) if self.decoded.contains(&hash) => {
                return Content::Image(hash);
            }
            Some(&content @ Content::Generic(_)) => return content,
            // Never loaded, or its image was dropped since.
            Some(Content::Image(_)) | None => {}
        }
        let content = self.load(art);
        self.contents.put(art.clone(), content);
        content
    }

    /// Forgets what albums and artists showed, so they're loaded again. Their images stay
    /// decoded and encoded, by content.
    fn forget_library(&mut self) {
        let library: Vec<ArtKey> = self
            .contents
            .iter()
            .map(|(art, _)| art)
            .filter(|art| from_library(art))
            .cloned()
            .collect();
        for art in &library {
            self.contents.pop(art);
        }
    }

    fn load(&mut self, art: &ArtKey) -> Content {
        let generic = Content::Generic(generic_kind(art));
        let Ok(Some(bytes)) = self.provider.load(art) else {
            return generic;
        };
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        let hash = hasher.finish();
        if self.decoded.get(&hash).is_none() {
            DECODES.fetch_add(1, Ordering::Relaxed);
            let Ok(image) = image::load_from_memory(&bytes) else {
                return generic;
            };
            self.decoded.put(hash, Arc::new(shrink(image)));
        }
        Content::Image(hash)
    }
}

fn shrink(image: DynamicImage) -> DynamicImage {
    if image.width().max(image.height()) > DECODED_MAX_SIDE {
        image.resize(DECODED_MAX_SIDE, DECODED_MAX_SIDE, FilterType::Triangle)
    } else {
        image
    }
}

fn generic_kind(art: &ArtKey) -> GenericArt {
    match art {
        ArtKey::Album(_) | ArtKey::File(_) | ArtKey::Embedded(_) => GenericArt::Album,
        ArtKey::Artist(_) => GenericArt::Artist,
        ArtKey::Generic(kind) => *kind,
    }
}

/// Whether the library decides what `art` shows, so it can change while sap runs.
const fn from_library(art: &ArtKey) -> bool {
    matches!(art, ArtKey::Album(_) | ArtKey::Artist(_))
}

fn nonzero(value: usize) -> NonZeroUsize {
    NonZeroUsize::new(value).unwrap_or(NonZeroUsize::MIN)
}

enum Backend {
    Thread {
        jobs: Sender<Job>,
        done: Receiver<Done>,
        /// The cache's generation, so the worker can skip jobs a `clear` made stale.
        current: Arc<AtomicU64>,
    },
    Inline {
        worker: Box<Worker>,
        done: Vec<Done>,
    },
}

/// Encoded artwork for one artwork mode and cell size.
pub struct ArtworkCache {
    artwork: Option<Artwork>,
    cell: CellSize,
    tmux: bool,
    encoder: Option<Arc<Encoder>>,
    /// What each request shows, and the encoding of each picture at each size.
    shows: LruCache<ArtRequest, Content>,
    pictures: LruCache<Picture, Arc<EncodedArt>>,
    pending: HashSet<ArtRequest>,
    failed: HashSet<ArtRequest>,
    /// Ready (or pending) artwork to load again, since the library changed. It's drawn until
    /// the new result is ready.
    stale: HashSet<ArtRequest>,
    /// What each slot showed in the last frame, by where it is.
    held: HashMap<Rect, ArtRequest>,
    /// What each slot shows in this frame, to be [`ArtworkCache::held`] in the next.
    holding: RefCell<HashMap<Rect, ArtRequest>>,
    generation: u64,
    /// How many times the library's artwork changed.
    library: u64,
    backend: Backend,
}

impl ArtworkCache {
    /// A cache with a worker thread. `notify` is called on the worker each time a result is
    /// ready, to wake the UI.
    #[must_use]
    pub fn threaded(provider: Arc<dyn ArtProvider>, notify: impl Fn() + Send + 'static) -> Self {
        let (jobs, job_queue) = mpsc::channel::<Job>();
        let (done_sender, done) = mpsc::channel();
        let current = Arc::new(AtomicU64::new(0));
        let worker_current = Arc::clone(&current);
        let mut worker = Worker::new(provider);
        // If the thread can't start, requests stay pending and show placeholders.
        let _ = thread::Builder::new()
            .name("artwork".to_owned())
            .spawn(move || {
                for job in job_queue {
                    if job.generation < worker_current.load(Ordering::Relaxed) {
                        continue;
                    }
                    if done_sender.send(worker.handle(&job)).is_err() {
                        break;
                    }
                    notify();
                }
            });
        Self::new(Backend::Thread {
            jobs,
            done,
            current,
        })
    }

    /// A cache that encodes during [`ArtworkCache::update`], for tests and snapshots.
    #[must_use]
    pub fn synchronous(provider: Arc<dyn ArtProvider>) -> Self {
        Self::new(Backend::Inline {
            worker: Box::new(Worker::new(provider)),
            done: Vec::new(),
        })
    }

    fn new(backend: Backend) -> Self {
        Self {
            artwork: None,
            cell: CellSize::ASSUMED,
            tmux: false,
            encoder: None,
            shows: LruCache::new(nonzero(SHOWS_CAPACITY)),
            pictures: LruCache::new(nonzero(DEFAULT_CAPACITY)),
            pending: HashSet::new(),
            failed: HashSet::new(),
            stale: HashSet::new(),
            held: HashMap::new(),
            holding: RefCell::new(HashMap::new()),
            generation: 0,
            library: 0,
            backend,
        }
    }

    /// Changes how much encoded artwork is kept.
    pub fn set_capacity(&mut self, capacity: usize) {
        self.pictures.resize(nonzero(capacity));
    }

    /// Sets the artwork mode (`None` for no artwork) and takes the cell size and tmux from the
    /// probe. Clears the cache.
    pub fn configure(&mut self, artwork: Option<Artwork>, caps: &GraphicsCaps) {
        self.artwork = artwork;
        self.cell = caps.cell_or_assumed();
        self.tmux = caps.tmux;
        self.encoder = artwork.map(|artwork| Arc::new(Encoder::new(artwork, self.cell)));
        self.clear();
    }

    /// Changes the artwork mode while sap runs (Settings): as [`configure`](Self::configure),
    /// after deleting the kitty images on screen through `out`, which nothing would take away
    /// once the mode isn't kitty.
    ///
    /// # Errors
    ///
    /// When writing to `out` fails. Nothing has changed then.
    pub fn reconfigure(
        &mut self,
        artwork: Option<Artwork>,
        caps: &GraphicsCaps,
        mut out: &mut dyn Write,
    ) -> io::Result<()> {
        self.delete_kitty_images(&mut out)?;
        self.configure(artwork, caps);
        Ok(())
    }

    /// Follows a change of the terminal's cell size (its font size changed): artwork is laid
    /// out for `cell` from now on, and images, which are drawn in pixels, are encoded again for
    /// it. Those drawn at the old size are deleted from a kitty terminal through `out`. The
    /// answer is whether the cell size changed.
    ///
    /// # Errors
    ///
    /// When writing to `out` fails. Nothing has changed then.
    pub fn set_cell(&mut self, cell: CellSize, mut out: &mut dyn Write) -> io::Result<bool> {
        if cell == self.cell {
            return Ok(false);
        }
        self.delete_kitty_images(&mut out)?;
        self.cell = cell;
        if let Some(artwork @ Artwork::Image(_)) = self.artwork {
            self.encoder = Some(Arc::new(Encoder::new(artwork, cell)));
            self.clear();
        }
        Ok(true)
    }

    /// The artwork mode, or `None` for no artwork.
    #[must_use]
    pub fn artwork(&self) -> Option<Artwork> {
        self.artwork
    }

    /// The width in columns of square artwork `rows` tall.
    #[must_use]
    pub fn cols(&self, rows: u16) -> u16 {
        art_cols(rows, self.cell)
    }

    /// Looks up a request without waiting.
    #[must_use]
    pub fn lookup(&self, request: &ArtRequest) -> Lookup<'_> {
        if let Some(art) = self.ready_art(request) {
            Lookup::Ready(art)
        } else if self.failed.contains(request) {
            Lookup::Failed
        } else {
            Lookup::Pending
        }
    }

    /// The encoding `request` is ready with.
    fn ready_art(&self, request: &ArtRequest) -> Option<&EncodedArt> {
        let content = *self.shows.peek(request)?;
        self.pictures
            .peek(&request.picture(content))
            .map(AsRef::as_ref)
    }

    /// Whether `request` is ready, marking it and its picture recently used.
    fn touch(&mut self, request: &ArtRequest) -> bool {
        let Some(&content) = self.shows.get(request) else {
            return false;
        };
        self.pictures.get(&request.picture(content)).is_some()
    }

    /// What `slot` showed in the last frame, if it's still ready.
    pub(crate) fn held(&self, slot: Rect) -> Option<(&ArtRequest, &EncodedArt)> {
        let request = self.held.get(&slot)?;
        Some((request, self.ready_art(request)?))
    }

    /// Notes that `slot` shows `request` in this frame, to keep while its next is pending.
    pub(crate) fn hold(&self, slot: Rect, request: &ArtRequest) {
        self.holding.borrow_mut().insert(slot, request.clone());
    }

    /// After a frame: marks what was drawn as recently used, and asks the worker for anything
    /// missing.
    pub fn update(&mut self, used: impl IntoIterator<Item = ArtRequest>) {
        self.held = self.holding.take();
        let Some(encoder) = self.encoder.clone() else {
            return;
        };
        for request in used {
            if request.cols == 0 || request.rows == 0 || request.shown == 0 {
                continue;
            }
            let current = self.touch(&request) && !self.stale.contains(&request);
            if current || self.failed.contains(&request) || !self.pending.insert(request.clone()) {
                continue;
            }
            self.stale.remove(&request);
            let job = Job {
                generation: self.generation,
                library: self.library,
                request,
                encoder: Arc::clone(&encoder),
            };
            match &mut self.backend {
                // A dead worker leaves the request pending, which shows as a placeholder.
                Backend::Thread { jobs, .. } => {
                    let _ = jobs.send(job);
                }
                Backend::Inline { worker, done } => done.push(worker.handle(&job)),
            }
        }
    }

    /// Takes finished work. Returns whether anything new is ready to draw.
    pub fn poll(&mut self) -> bool {
        let finished: Vec<Done> = match &mut self.backend {
            Backend::Thread { done, .. } => done.try_iter().collect(),
            Backend::Inline { done, .. } => std::mem::take(done),
        };
        let mut changed = false;
        for done in finished {
            if done.generation != self.generation {
                continue;
            }
            self.pending.remove(&done.request);
            match done.result {
                Ok(art) => {
                    let picture = done.request.picture(done.content);
                    // The encoding the cache has, if any: the same picture, already sent.
                    if self.pictures.get(&picture).is_none() {
                        self.pictures.put(picture, art);
                    }
                    self.shows.put(done.request, done.content);
                }
                Err(_) => {
                    self.failed.insert(done.request);
                }
            }
            changed = true;
        }
        changed
    }

    /// The library changed (a scan finished, a source was removed): albums and artists may show
    /// something else now, and an id may belong to another album. Each is loaded again the next
    /// time it's drawn, and its slot shows what it showed until then. Work in flight finishes,
    /// and is loaded again too.
    pub fn refresh_library(&mut self) {
        self.library += 1;
        self.stale = self
            .shows
            .iter()
            .map(|(request, _)| request)
            .chain(&self.pending)
            .filter(|request| from_library(&request.art))
            .cloned()
            .collect();
        self.failed.retain(|request| !from_library(&request.art));
    }

    /// Forgets everything, including work in flight.
    pub fn clear(&mut self) {
        self.shows.clear();
        self.pictures.clear();
        self.pending.clear();
        self.failed.clear();
        self.stale.clear();
        self.held.clear();
        self.holding.borrow_mut().clear();
        self.generation += 1;
        if let Backend::Thread { current, .. } = &self.backend {
            current.store(self.generation, Ordering::Relaxed);
        }
    }

    /// Call after switching between the main and alternate screens. kitty keeps separate images
    /// per screen, and a cached kitty protocol only transmits its image once, so they're dropped.
    pub fn screen_changed(&mut self) {
        if self.artwork == Some(Artwork::Image(ImageProtocol::Kitty)) {
            self.clear();
        }
    }

    /// Deletes every kitty image from the terminal, then forgets the cached kitty protocols,
    /// which would otherwise point at nothing. Does nothing in other modes.
    ///
    /// # Errors
    ///
    /// When writing to `out` fails.
    pub fn delete_kitty_images(&mut self, out: &mut impl Write) -> io::Result<()> {
        if self.artwork != Some(Artwork::Image(ImageProtocol::Kitty)) {
            return Ok(());
        }
        let sequence = if self.tmux {
            KITTY_DELETE_ALL_TMUX
        } else {
            KITTY_DELETE_ALL
        };
        out.write_all(sequence.as_bytes())?;
        out.flush()?;
        self.clear();
        Ok(())
    }

    /// How many encoded pictures are cached.
    #[must_use]
    pub fn len(&self) -> usize {
        self.pictures.len()
    }

    /// Whether nothing is cached.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pictures.is_empty()
    }

    /// How many requests are with the worker.
    #[must_use]
    pub fn pending(&self) -> usize {
        self.pending.len()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::Cursor;
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;
    use std::time::{Duration, Instant};

    use image::{ImageBuffer, ImageFormat, Rgb};
    use sap_core::model::{AlbumId, ArtistId, Locator};
    use sap_core::ports::ArtError;

    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;

    use super::*;
    use crate::graphics::ArtPainter;
    use crate::graphics::caps::ProbeOutcome;
    use crate::graphics::text_art::TextArt;

    /// Albums 1 and 5 are the same red PNG, album 2 is broken, and everything else has no art.
    /// Counts loads. The `gone` keys have no art, as if the library no longer had them.
    #[derive(Default)]
    pub(crate) struct FakeArt {
        pub(crate) loads: AtomicUsize,
        delay: Mutex<Duration>,
        gone: Mutex<HashSet<ArtKey>>,
    }

    pub(crate) const RED: [u8; 3] = [220, 30, 30];

    impl ArtProvider for FakeArt {
        fn load(&self, key: &ArtKey) -> Result<Option<Vec<u8>>, ArtError> {
            self.loads.fetch_add(1, Ordering::Relaxed);
            thread::sleep(*self.delay.lock().unwrap());
            if self.gone.lock().unwrap().contains(key) {
                return Ok(None);
            }
            match key {
                ArtKey::Album(AlbumId(1 | 5)) | ArtKey::Embedded(_) => {
                    let image = DynamicImage::ImageRgb8(ImageBuffer::from_pixel(50, 50, Rgb(RED)));
                    let mut bytes = Cursor::new(Vec::new());
                    image.write_to(&mut bytes, ImageFormat::Png).unwrap();
                    Ok(Some(bytes.into_inner()))
                }
                ArtKey::Album(AlbumId(2)) => Ok(Some(b"not an image".to_vec())),
                ArtKey::Album(AlbumId(3)) => Err(ArtError::Unreadable("truncated".to_owned())),
                _ => Ok(None),
            }
        }
    }

    pub(crate) fn caps() -> GraphicsCaps {
        GraphicsCaps {
            image: None,
            cell: None,
            tmux: false,
            true_color: true,
            keyboard: false,
            outcome: ProbeOutcome::Answered,
            elapsed: Duration::ZERO,
        }
    }

    pub(crate) fn blocks_cache(provider: Arc<FakeArt>) -> ArtworkCache {
        let mut cache = ArtworkCache::synchronous(provider);
        cache.configure(Some(Artwork::Blocks), &caps());
        cache
    }

    pub(crate) fn request(art: ArtKey) -> ArtRequest {
        ArtRequest::new(art, 8, 4)
    }

    fn ready_text(cache: &ArtworkCache, request: &ArtRequest) -> TextArt {
        match cache.lookup(request) {
            Lookup::Ready(EncodedArt::Text(art)) => art.clone(),
            _ => panic!("{request:?} isn't ready as text"),
        }
    }

    #[test]
    fn a_miss_is_requested_then_ready() {
        let provider = Arc::new(FakeArt::default());
        let mut cache = blocks_cache(Arc::clone(&provider));
        let red = request(ArtKey::Album(AlbumId(1)));
        assert!(matches!(cache.lookup(&red), Lookup::Pending));
        cache.update([red.clone()]);
        assert!(cache.poll());
        let art = ready_text(&cache, &red);
        let cell = art.cell(0, 0).unwrap();
        assert_eq!((cell.symbol, cell.bg), (' ', RED));
        // Asking again changes nothing.
        cache.update([red]);
        assert!(!cache.poll());
        assert_eq!(cache.len(), 1);
        assert_eq!(provider.loads.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn missing_or_broken_art_uses_the_built_in_image() {
        let mut cache = blocks_cache(Arc::new(FakeArt::default()));
        let generic = |kind| {
            TextArt::render(
                &generic_image(
                    kind,
                    8 * super::super::SAMPLE_WIDTH,
                    4 * super::super::SAMPLE_HEIGHT,
                )
                .to_rgb8(),
                crate::graphics::SymbolSet::default(),
            )
        };
        for (art, kind) in [
            (ArtKey::Album(AlbumId(2)), GenericArt::Album),
            (ArtKey::Album(AlbumId(3)), GenericArt::Album),
            (ArtKey::Album(AlbumId(4)), GenericArt::Album),
            (ArtKey::Artist(ArtistId(1)), GenericArt::Artist),
            (ArtKey::Generic(GenericArt::Stack), GenericArt::Stack),
        ] {
            let request = request(art);
            cache.update([request.clone()]);
            cache.poll();
            assert_eq!(ready_text(&cache, &request), generic(kind), "{request:?}");
        }
    }

    /// The encoding `request` is ready with, by address.
    fn encoding(cache: &ArtworkCache, request: &ArtRequest) -> *const EncodedArt {
        match cache.lookup(request) {
            Lookup::Ready(art) => art,
            _ => panic!("{request:?} isn't ready"),
        }
    }

    #[test]
    fn the_same_picture_for_another_track_is_shared() {
        let provider = Arc::new(FakeArt::default());
        let mut cache = blocks_cache(Arc::clone(&provider));
        let [red, also_red, none, also_none] =
            [1, 5, 4, 6].map(|id| request(ArtKey::Album(AlbumId(id))));
        cache.update([
            red.clone(),
            also_red.clone(),
            none.clone(),
            also_none.clone(),
        ]);
        cache.poll();
        assert!(
            std::ptr::eq(encoding(&cache, &red), encoding(&cache, &also_red)),
            "one encoding for the same bytes"
        );
        assert!(
            std::ptr::eq(encoding(&cache, &none), encoding(&cache, &also_none)),
            "and for the built-in image"
        );
        assert!(!std::ptr::eq(
            encoding(&cache, &red),
            encoding(&cache, &none)
        ));
        // Each is loaded once, to compare, and not again at another size.
        assert_eq!(provider.loads.load(Ordering::Relaxed), 4);
        cache.update([ArtRequest::new(red.art.clone(), 16, 8)]);
        cache.poll();
        assert_eq!(provider.loads.load(Ordering::Relaxed), 4);
    }

    /// The cell `request` shows at its top left, which is red for albums 1 and 5.
    fn corner(cache: &ArtworkCache, request: &ArtRequest) -> [u8; 3] {
        ready_text(cache, request).cell(0, 0).unwrap().bg
    }

    #[test]
    fn a_files_own_picture_falls_back_like_its_cover_and_isnt_from_the_library() {
        let embedded = ArtKey::Embedded(Locator::File("/music/a.flac".into()));
        assert_eq!(generic_kind(&embedded), GenericArt::Album);
        assert!(!from_library(&embedded), "a refresh doesn't load it again");
        assert!(from_library(&ArtKey::Album(AlbumId(1))));
    }

    #[test]
    fn library_art_is_loaded_again_when_the_library_changes() {
        let provider = Arc::new(FakeArt::default());
        let mut cache = blocks_cache(Arc::clone(&provider));
        let [reused, red] = [1, 5].map(|id| request(ArtKey::Album(AlbumId(id))));
        let file = request(ArtKey::File(Locator::File("/music/a.flac".into())));
        let drawn = [reused.clone(), red.clone(), file];
        let loads = || provider.loads.load(Ordering::Relaxed);
        // Album 1 is gone, say with its source; its id is given to another album later.
        provider.gone.lock().unwrap().insert(reused.art.clone());
        cache.update(drawn.clone());
        cache.poll();
        assert_ne!(corner(&cache, &reused), RED, "the built-in image");
        let red_encoding = encoding(&cache, &red);
        provider.gone.lock().unwrap().clear();
        cache.update(drawn.clone());
        assert!(
            !cache.poll(),
            "nothing is asked for until the library changes"
        );
        assert_eq!(loads(), 3);

        cache.refresh_library();
        assert_ne!(
            corner(&cache, &reused),
            RED,
            "what was drawn shows until the new result is ready"
        );
        assert!(
            std::ptr::eq(encoding(&cache, &red), red_encoding),
            "an image is drawn until the new result is ready"
        );
        cache.update(drawn.clone());
        assert_eq!(
            loads(),
            5,
            "albums and artists are loaded again; a file isn't"
        );
        assert!(cache.poll());
        assert_eq!(corner(&cache, &reused), RED);
        assert!(
            std::ptr::eq(encoding(&cache, &red), red_encoding),
            "an unchanged image isn't encoded again, so kitty doesn't send it again"
        );
        cache.update(drawn);
        assert_eq!(loads(), 5, "and once is enough");
    }

    #[test]
    fn work_in_flight_is_loaded_again_when_the_library_changes() {
        let provider = Arc::new(FakeArt::default());
        let mut cache = blocks_cache(Arc::clone(&provider));
        let album = request(ArtKey::Album(AlbumId(1)));
        provider.gone.lock().unwrap().insert(album.art.clone());
        // Asked for, but not taken yet when the library changes.
        cache.update([album.clone()]);
        provider.gone.lock().unwrap().clear();
        cache.refresh_library();
        assert!(cache.poll());
        assert_ne!(
            corner(&cache, &album),
            RED,
            "the old result is drawn meanwhile"
        );
        cache.update([album.clone()]);
        assert!(cache.poll());
        assert_eq!(corner(&cache, &album), RED);
    }

    #[test]
    fn kitty_images_are_sent_once_per_screen() {
        let mut kitty_caps = caps();
        kitty_caps.cell = CellSize::new(8, 18);
        let mut cache = ArtworkCache::synchronous(Arc::new(FakeArt::default()));
        cache.configure(Some(Artwork::Image(ImageProtocol::Kitty)), &kitty_caps);
        // Whether drawing `art` sends its image to the terminal.
        let sends = |cache: &mut ArtworkCache, art: &ArtKey| {
            let mut buf = Buffer::empty(Rect::new(0, 0, 8, 4));
            let painter = ArtPainter::new(cache);
            painter.draw(buf.area, &mut buf, art);
            let used = painter.into_used();
            cache.update(used);
            cache.poll();
            let painter = ArtPainter::new(cache);
            painter.draw(buf.area, &mut buf, art);
            buf.content
                .iter()
                .any(|cell| cell.symbol().contains("\x1b_G"))
        };
        let [red, also_red] = [1, 5].map(|id| ArtKey::Album(AlbumId(id)));
        assert!(sends(&mut cache, &red));
        assert!(!sends(&mut cache, &red), "once");
        assert!(
            !sends(&mut cache, &also_red),
            "the same picture is already there"
        );
        cache.screen_changed();
        assert!(
            sends(&mut cache, &also_red),
            "the other screen doesn't have it, so it isn't the old encoding"
        );
    }

    #[test]
    fn a_new_cell_size_encodes_images_again_and_deletes_the_old_kitty_ones() {
        let mut kitty_caps = caps();
        kitty_caps.cell = CellSize::new(8, 16);
        let mut cache = ArtworkCache::synchronous(Arc::new(FakeArt::default()));
        cache.configure(Some(Artwork::Image(ImageProtocol::Kitty)), &kitty_caps);
        let red = request(ArtKey::Album(AlbumId(1)));
        cache.update([red.clone()]);
        cache.poll();
        assert!(matches!(cache.lookup(&red), Lookup::Ready(_)));
        assert_eq!(cache.cols(4), 8);

        let mut out = Vec::new();
        let same = CellSize::new(8, 16).unwrap();
        assert!(!cache.set_cell(same, &mut out).unwrap());
        assert_eq!(out, b"", "nothing deleted");
        assert!(matches!(cache.lookup(&red), Lookup::Ready(_)), "kept");

        // A larger font, its cells a little narrower for their height.
        let larger = CellSize::new(10, 24).unwrap();
        assert!(cache.set_cell(larger, &mut out).unwrap());
        assert_eq!(String::from_utf8(out).unwrap(), KITTY_DELETE_ALL);
        assert!(cache.is_empty());
        assert!(matches!(cache.lookup(&red), Lookup::Pending));
        assert_eq!(cache.cols(4), 10, "laid out for the new cells");
        assert_eq!(
            cache.encoder.as_deref().map(|encoder| encoder.pixels(2, 1)),
            Some((20, 24)),
            "encoded for them"
        );
    }

    #[test]
    fn another_mode_deletes_the_kitty_images_and_starts_again() {
        let mut cache = ArtworkCache::synchronous(Arc::new(FakeArt::default()));
        cache.configure(Some(Artwork::Image(ImageProtocol::Kitty)), &caps());
        let red = request(ArtKey::Album(AlbumId(1)));
        cache.update([red.clone()]);
        cache.poll();
        let mut out = Vec::new();
        cache
            .reconfigure(Some(Artwork::Blocks), &caps(), &mut out)
            .unwrap();
        assert_eq!(String::from_utf8(out).unwrap(), KITTY_DELETE_ALL);
        assert_eq!(cache.artwork(), Some(Artwork::Blocks));
        assert!(matches!(cache.lookup(&red), Lookup::Pending), "drawn again");

        let mut out = Vec::new();
        cache.reconfigure(None, &caps(), &mut out).unwrap();
        assert_eq!(out, b"", "no kitty images to delete");
        assert_eq!(cache.artwork(), None);
    }

    #[test]
    fn text_art_follows_a_new_cell_size_without_starting_again() {
        let mut cache = blocks_cache(Arc::new(FakeArt::default()));
        let red = request(ArtKey::Album(AlbumId(1)));
        cache.update([red.clone()]);
        cache.poll();
        let mut out = Vec::new();
        assert!(
            cache
                .set_cell(CellSize::new(10, 25).unwrap(), &mut out)
                .unwrap()
        );
        assert_eq!(out, b"");
        assert!(matches!(cache.lookup(&red), Lookup::Ready(_)), "kept");
        assert_eq!(cache.cols(4), 10);
    }

    #[test]
    fn another_size_reuses_the_decoded_image() {
        let provider = Arc::new(FakeArt::default());
        let mut cache = blocks_cache(Arc::clone(&provider));
        let art = ArtKey::Album(AlbumId(1));
        cache.update([
            ArtRequest::new(art.clone(), 8, 4),
            ArtRequest::new(art.clone(), 16, 8),
            ArtRequest::new(art, 6, 3),
        ]);
        cache.poll();
        assert_eq!(cache.len(), 3);
        assert_eq!(provider.loads.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_shared_picture_counts_once() {
        let provider = Arc::new(FakeArt::default());
        let mut cache = blocks_cache(Arc::clone(&provider));
        cache.set_capacity(2);
        // Many albums without art, and two with the same cover.
        let generic: Vec<ArtRequest> = (10..40)
            .map(|id| request(ArtKey::Album(AlbumId(id))))
            .collect();
        let [red, also_red] = [1, 5].map(|id| request(ArtKey::Album(AlbumId(id))));
        cache.update(
            generic
                .iter()
                .cloned()
                .chain([red.clone(), also_red.clone()]),
        );
        cache.poll();
        assert_eq!(cache.len(), 2, "two pictures");
        for request in generic.iter().chain([&red, &also_red]) {
            assert!(
                matches!(cache.lookup(request), Lookup::Ready(_)),
                "{request:?}"
            );
        }
        assert!(std::ptr::eq(
            encoding(&cache, &red),
            encoding(&cache, &also_red)
        ));
    }

    #[test]
    fn a_picture_encoded_again_keeps_the_encoding_the_cache_has() {
        let mut kitty_caps = caps();
        kitty_caps.cell = CellSize::new(8, 18);
        let mut cache = ArtworkCache::synchronous(Arc::new(FakeArt::default()));
        cache.configure(Some(Artwork::Image(ImageProtocol::Kitty)), &kitty_caps);
        let first = request(ArtKey::Album(AlbumId(10)));
        cache.update([first.clone()]);
        cache.poll();
        let kept = encoding(&cache, &first);
        // More pictures than the worker keeps encoded push the built-in image out of its own.
        for cols in 1..=ENCODED_CAPACITY {
            let cols = u16::try_from(cols).unwrap();
            cache.update([ArtRequest::new(ArtKey::Album(AlbumId(1)), cols, 4)]);
        }
        cache.poll();
        // Another album without art: the worker encodes the built-in image again, but the
        // cache keeps the one it has, already sent to kitty.
        let next = request(ArtKey::Album(AlbumId(11)));
        cache.update([next.clone()]);
        cache.poll();
        assert!(std::ptr::eq(encoding(&cache, &next), kept));
    }

    #[test]
    fn the_least_recently_used_is_evicted() {
        let mut cache = blocks_cache(Arc::new(FakeArt::default()));
        cache.set_capacity(2);
        // Pictures are counted, so these are one picture at three sizes.
        let [a, b, c] = [(8, 4), (6, 3), (16, 8)]
            .map(|(cols, rows)| ArtRequest::new(ArtKey::Album(AlbumId(1)), cols, rows));
        cache.update([a.clone(), b.clone()]);
        cache.poll();
        // Drawing `a` again makes `b` the oldest.
        cache.update([a.clone(), c.clone()]);
        cache.poll();
        assert!(matches!(cache.lookup(&a), Lookup::Ready(_)));
        assert!(matches!(cache.lookup(&b), Lookup::Pending));
        assert!(matches!(cache.lookup(&c), Lookup::Ready(_)));
    }

    #[test]
    fn clearing_drops_work_in_flight() {
        let mut cache = blocks_cache(Arc::new(FakeArt::default()));
        cache.update([request(ArtKey::Album(AlbumId(1)))]);
        cache.clear();
        assert!(!cache.poll());
        assert!(cache.is_empty());
        assert_eq!(cache.pending(), 0);
    }

    #[test]
    fn failures_are_remembered() {
        let mut cache = blocks_cache(Arc::new(FakeArt::default()));
        let request = request(ArtKey::Album(AlbumId(1)));
        cache.pending.insert(request.clone());
        if let Backend::Inline { done, .. } = &mut cache.backend {
            done.push(Done {
                generation: cache.generation,
                request: request.clone(),
                content: Content::Generic(GenericArt::Album),
                result: Err("encoder failed".to_owned()),
            });
        }
        assert!(cache.poll());
        assert!(matches!(cache.lookup(&request), Lookup::Failed));
        cache.update([request]);
        assert_eq!(cache.pending(), 0);
    }

    #[test]
    fn no_artwork_requests_nothing() {
        let provider = Arc::new(FakeArt::default());
        let mut cache = ArtworkCache::synchronous(Arc::clone(&provider) as Arc<dyn ArtProvider>);
        cache.configure(None, &caps());
        cache.update([request(ArtKey::Album(AlbumId(1)))]);
        assert!(!cache.poll());
        assert_eq!(provider.loads.load(Ordering::Relaxed), 0);
        // Empty areas aren't requested either.
        cache.configure(Some(Artwork::Blocks), &caps());
        cache.update([ArtRequest::new(ArtKey::Album(AlbumId(1)), 0, 4)]);
        assert_eq!(cache.pending(), 0);
    }

    #[test]
    fn kitty_rules() {
        let mut kitty_caps = caps();
        kitty_caps.cell = CellSize::new(8, 18);
        let kitty = Some(Artwork::Image(ImageProtocol::Kitty));
        let mut cache = ArtworkCache::synchronous(Arc::new(FakeArt::default()));
        let filled = |cache: &mut ArtworkCache| {
            cache.update([request(ArtKey::Album(AlbumId(1)))]);
            cache.poll();
            cache.len()
        };

        // Switching screens drops kitty protocols, and only those.
        cache.configure(kitty, &kitty_caps);
        assert_eq!(filled(&mut cache), 1);
        cache.screen_changed();
        assert!(cache.is_empty());
        cache.configure(Some(Artwork::Image(ImageProtocol::Sixel)), &kitty_caps);
        filled(&mut cache);
        cache.screen_changed();
        assert_eq!(cache.len(), 1);

        // Deleting kitty images writes the delete and clears the cache.
        let mut out = Vec::new();
        cache.delete_kitty_images(&mut out).unwrap();
        assert!(out.is_empty(), "not in kitty mode");
        cache.configure(kitty, &kitty_caps);
        filled(&mut cache);
        cache.delete_kitty_images(&mut out).unwrap();
        assert_eq!(out, KITTY_DELETE_ALL.as_bytes());
        assert!(cache.is_empty());
        kitty_caps.tmux = true;
        cache.configure(kitty, &kitty_caps);
        out.clear();
        cache.delete_kitty_images(&mut out).unwrap();
        assert_eq!(out, KITTY_DELETE_ALL_TMUX.as_bytes());
    }

    #[test]
    fn the_worker_thread_delivers_and_notifies() {
        let provider = Arc::new(FakeArt::default());
        let notified = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&notified);
        let mut cache = ArtworkCache::threaded(provider, move || {
            counter.fetch_add(1, Ordering::Relaxed);
        });
        cache.configure(Some(Artwork::Blocks), &caps());
        let request = request(ArtKey::Album(AlbumId(1)));
        cache.update([request.clone()]);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !cache.poll() {
            assert!(Instant::now() < deadline, "the worker never answered");
            thread::sleep(Duration::from_millis(2));
        }
        assert!(matches!(cache.lookup(&request), Lookup::Ready(_)));
        assert_eq!(notified.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_slow_load_stays_pending_and_a_clear_skips_it() {
        let provider = Arc::new(FakeArt::default());
        *provider.delay.lock().unwrap() = Duration::from_millis(100);
        let mut cache =
            ArtworkCache::threaded(Arc::clone(&provider) as Arc<dyn ArtProvider>, || {});
        cache.configure(Some(Artwork::Blocks), &caps());
        let [first, second] = [1, 4].map(|id| request(ArtKey::Album(AlbumId(id))));
        cache.update([first.clone(), second]);
        assert!(!cache.poll());
        assert!(matches!(cache.lookup(&first), Lookup::Pending));
        // The first load is under way; clearing makes the second job stale, so it's skipped.
        thread::sleep(Duration::from_millis(20));
        cache.clear();
        thread::sleep(Duration::from_millis(250));
        assert!(!cache.poll());
        assert_eq!(provider.loads.load(Ordering::Relaxed), 1);
    }
}
