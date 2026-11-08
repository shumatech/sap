// Copyright (c) 2026 Scott Shumate
// SPDX-License-Identifier: MIT

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};

use tempfile::TempDir;

use super::*;

/// Source images and a cache directory.
struct Setup {
    music: TempDir,
    cache: TempDir,
    loads: AtomicUsize,
}

impl Setup {
    fn new() -> Self {
        Self {
            music: tempfile::tempdir().unwrap(),
            cache: tempfile::tempdir().unwrap(),
            loads: AtomicUsize::new(0),
        }
    }

    /// A source image named `name`: the same cover each time, so every thumbnail is the same size.
    fn source(&self, name: &str) -> PathBuf {
        let path = self.music.path().join(name);
        if !path.exists() {
            fs::copy(sap_fixtures::path("images/cover.jpg"), &path).unwrap();
        }
        path
    }

    fn cache(&self, limit: u64) -> ThumbCache {
        ThumbCache::new(self.cache.path().join("art"), limit)
    }

    /// The thumbnail of `name`, counting loads.
    fn get(&self, cache: &ThumbCache, name: &str) -> Vec<u8> {
        let source = self.source(name);
        cache
            .get(&source, || {
                self.loads.fetch_add(1, Ordering::Relaxed);
                Ok(Some(fs::read(&source)?))
            })
            .unwrap()
            .unwrap()
    }

    fn loads(&self) -> usize {
        self.loads.load(Ordering::Relaxed)
    }

    /// The size of one thumbnail.
    fn thumbnail_len(&self) -> u64 {
        let probe = tempfile::tempdir().unwrap();
        let source = self.source("probe.jpg");
        let cache = ThumbCache::new(probe.path(), DEFAULT_CACHE_LIMIT);
        cache
            .get(&source, || Ok(Some(fs::read(&source)?)))
            .unwrap()
            .unwrap()
            .len() as u64
    }

    /// Which sources have a thumbnail on disk.
    fn cached(&self, cache: &ThumbCache, names: &[&str]) -> BTreeSet<String> {
        names
            .iter()
            .filter(|name| cache.path_for(&self.source(name)).unwrap().exists())
            .map(|&name| name.to_owned())
            .collect()
    }

    /// Marks `name`'s thumbnail as last used `ago`.
    fn used(&self, cache: &ThumbCache, name: &str, ago: Duration) {
        let path = cache.path_for(&self.source(name)).unwrap();
        set_mtime(&path, SystemTime::now() - ago);
    }

    fn files(&self) -> BTreeSet<String> {
        fs::read_dir(self.cache.path().join("art"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    }
}

fn set_mtime(path: &Path, time: SystemTime) {
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

fn mtime(path: &Path) -> SystemTime {
    fs::metadata(path).unwrap().modified().unwrap()
}

#[test]
fn the_cache_is_used_until_the_source_changes() {
    let setup = Setup::new();
    let cache = setup.cache(DEFAULT_CACHE_LIMIT);
    let first = setup.get(&cache, "cover.jpg");
    let second = setup.get(&cache, "cover.jpg");
    assert_eq!(first, second);
    assert_eq!(setup.loads(), 1, "the second came from the cache");

    set_mtime(
        &setup.source("cover.jpg"),
        SystemTime::now() + Duration::from_mins(1),
    );
    setup.get(&cache, "cover.jpg");
    assert_eq!(setup.loads(), 2, "a new mtime makes a new thumbnail");

    let files = setup.files();
    assert_eq!(files.len(), 2);
    assert!(
        files
            .iter()
            .all(|name| Path::new(name).extension().is_some_and(|ext| ext == "jpg")),
        "{files:?}"
    );
}

#[test]
fn a_missing_image_from_the_loader_is_not_cached() {
    let setup = Setup::new();
    let cache = ThumbCache::new(setup.cache.path(), DEFAULT_CACHE_LIMIT);
    let source = setup.source("song.flac");
    assert_eq!(cache.get(&source, || Ok(None)).unwrap(), None);
    assert!(cache.get(&source, || Ok(Some(b"junk".to_vec()))).is_err());
    assert_eq!(fs::read_dir(setup.cache.path()).unwrap().count(), 0);
}

#[test]
fn the_least_recently_used_are_evicted_past_the_limit() {
    let setup = Setup::new();
    let len = setup.thumbnail_len();
    // Room for three and a half: a fourth evicts down to 90%, which is one thumbnail.
    let cache = setup.cache(len * 7 / 2);
    for name in ["a.jpg", "b.jpg", "c.jpg"] {
        setup.get(&cache, name);
    }
    setup.used(&cache, "a.jpg", Duration::from_hours(3));
    setup.used(&cache, "b.jpg", Duration::from_hours(2));
    setup.used(&cache, "c.jpg", Duration::from_mins(90));
    setup.get(&cache, "a.jpg");
    assert_eq!(setup.loads(), 3, "a hit");

    setup.get(&cache, "d.jpg");
    assert_eq!(
        setup.cached(&cache, &["a.jpg", "b.jpg", "c.jpg", "d.jpg"]),
        ["a.jpg", "c.jpg", "d.jpg"].map(str::to_owned).into(),
        "b was used least recently; a was used again just now"
    );
    setup.get(&cache, "b.jpg");
    assert_eq!(setup.loads(), 5, "an evicted thumbnail is made again");
}

#[test]
fn eviction_continues_until_ninety_percent_of_the_limit() {
    let setup = Setup::new();
    let len = setup.thumbnail_len();
    let names = ["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"];
    let cache = setup.cache(len * 5);
    for (index, name) in names.iter().enumerate() {
        setup.get(&cache, name);
        setup.used(&cache, name, Duration::from_hours(10 - index as u64));
    }
    setup.get(&cache, "f.jpg");
    assert_eq!(
        setup.cached(&cache, &names).len(),
        3,
        "two evicted to get to 4.5 thumbnails' worth"
    );
    assert_eq!(
        setup.cached(&cache, &["a.jpg", "b.jpg"]),
        BTreeSet::new(),
        "the oldest"
    );
}

#[test]
fn what_is_already_on_disk_counts_toward_the_limit() {
    let setup = Setup::new();
    let len = setup.thumbnail_len();
    let names = ["a.jpg", "b.jpg", "c.jpg", "d.jpg"];
    let before = setup.cache(DEFAULT_CACHE_LIMIT);
    for (index, name) in names.iter().enumerate() {
        setup.get(&before, name);
        setup.used(&before, name, Duration::from_hours(10 - index as u64));
    }

    // A later run with a smaller limit trims the old thumbnails on its first write.
    let after = setup.cache(len * 5 / 2);
    setup.get(&after, "e.jpg");
    assert_eq!(
        setup.cached(&after, &["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"]),
        ["d.jpg", "e.jpg"].map(str::to_owned).into()
    );
}

#[test]
fn a_limit_of_zero_keeps_nothing() {
    let setup = Setup::new();
    let cache = setup.cache(0);
    let first = setup.get(&cache, "a.jpg");
    assert_eq!(setup.get(&cache, "a.jpg"), first);
    assert_eq!(setup.loads(), 2);
    assert!(!setup.cache.path().join("art").exists());
}

#[test]
fn a_recent_hit_isnt_written_again() {
    let setup = Setup::new();
    let cache = setup.cache(DEFAULT_CACHE_LIMIT);
    setup.get(&cache, "a.jpg");
    let path = cache.path_for(&setup.source("a.jpg")).unwrap();

    let recent = SystemTime::now() - Duration::from_mins(5);
    set_mtime(&path, recent);
    setup.get(&cache, "a.jpg");
    assert_eq!(mtime(&path), recent, "used within the hour: left alone");

    let old = SystemTime::now() - Duration::from_hours(2);
    set_mtime(&path, old);
    let before = SystemTime::now();
    setup.get(&cache, "a.jpg");
    assert!(mtime(&path) >= before, "marked as used now");
}

#[test]
fn eviction_deletes_stale_temporary_files_and_nothing_else() {
    let setup = Setup::new();
    let len = setup.thumbnail_len();
    let dir = setup.cache.path().join("art");
    fs::create_dir_all(&dir).unwrap();
    let stale = dir.join(".tmp-1-0");
    let fresh = dir.join(".tmp-2-0");
    let other = dir.join("notes.txt");
    for path in [&stale, &fresh, &other] {
        fs::write(path, vec![0; 10_000]).unwrap();
    }
    set_mtime(&stale, SystemTime::now() - Duration::from_hours(2));
    set_mtime(&other, SystemTime::now() - Duration::from_hours(2));

    let cache = setup.cache(len * 3 / 2);
    setup.get(&cache, "a.jpg");
    setup.get(&cache, "b.jpg");
    let files = setup.files();
    assert!(!files.contains(".tmp-1-0"), "{files:?}");
    assert!(files.contains(".tmp-2-0"), "possibly still being written");
    assert!(files.contains("notes.txt"), "not a thumbnail");
}
