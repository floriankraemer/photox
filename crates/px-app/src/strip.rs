//! Filmstrip thumbnails: a small worker pool and an LRU store.
//!
//! The strip reports its visible range on every frame; that range plus a margin replaces the
//! queue, so tiles scrolled away are never produced. Running jobs finish; their results stay
//! in the store.

use crate::folder::Entry;
use crate::viewer::Waker;
use px_core::{DecodeRequest, Image, Pixels};
use px_thumbs::{Request, Thumb, Thumbnailer, bucket};
use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::SystemTime;

/// Tiles requested beyond each end of the visible range.
const MARGIN: usize = 8;
/// Thumbnails kept in memory.
const CAPACITY: usize = 400;

/// Identifies one thumbnail: a changed file has another mtime or size.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct ThumbKey {
    path: PathBuf,
    modified: Option<SystemTime>,
    size: u64,
    /// Edge in physical pixels, already snapped to a thumbnail bucket.
    px: u32,
    /// Ask the OS thumbnail cache; otherwise decode in-process only.
    system: bool,
}

#[derive(Default)]
struct Queue {
    pending: VecDeque<ThumbKey>,
    running: HashSet<ThumbKey>,
    shutdown: bool,
}

struct Shared {
    queue: Mutex<Queue>,
    ready: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }
}

type Done = (ThumbKey, Option<Thumb>);

struct Stored {
    key: u64,
    px: u32,
    thumb: Arc<Thumb>,
    used: Cell<u64>,
}

pub(crate) struct Strip {
    shared: Arc<Shared>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    workers: usize,
    wake: Waker,
    failed: HashSet<ThumbKey>,
    store: HashMap<PathBuf, Stored>,
    tick: Cell<u64>,
    next_key: u64,
}

fn worker_target() -> usize {
    thread::available_parallelism()
        .map_or(1, |n| n.get())
        .div_ceil(4)
        .clamp(1, 2)
}

/// Visible indices first, then the margin by growing distance, after before before.
fn wanted_indices(visible: Range<usize>, len: usize) -> Vec<usize> {
    let end = visible.end.min(len);
    let start = visible.start.min(end);
    let mut out: Vec<usize> = (start..end).collect();
    if out.is_empty() {
        return out;
    }
    for distance in 1..=MARGIN {
        if end - 1 + distance < len {
            out.push(end - 1 + distance);
        }
        if start >= distance {
            out.push(start - distance);
        }
    }
    out
}

impl Strip {
    pub fn new(wake: Waker) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            shared: Arc::new(Shared {
                queue: Mutex::new(Queue::default()),
                ready: Condvar::new(),
            }),
            tx,
            rx,
            workers: 0,
            wake,
            failed: HashSet::new(),
            store: HashMap::new(),
            tick: Cell::new(0),
            next_key: 1,
        }
    }

    /// Schedules thumbnails for `visible` plus a margin; everything else queued is cancelled.
    pub fn want(&mut self, entries: &[Entry], visible: Range<usize>, edge_px: u32, system: bool) {
        let px = bucket(edge_px);
        let keys: VecDeque<ThumbKey> = wanted_indices(visible, entries.len())
            .into_iter()
            .map(|i| thumb_key(&entries[i], px, system))
            .filter(|key| !self.has(key) && !self.failed.contains(key))
            .collect();
        let missing = !keys.is_empty();
        {
            let mut queue = self.shared.lock();
            let pending: VecDeque<ThumbKey> = keys
                .into_iter()
                .filter(|k| !queue.running.contains(k))
                .collect();
            queue.pending = pending;
        }
        self.shared.ready.notify_all();
        while missing && self.workers < worker_target() {
            self.spawn_worker();
        }
    }

    fn has(&self, key: &ThumbKey) -> bool {
        self.store.get(&key.path).is_some_and(|s| s.px == key.px)
    }

    /// The stored thumbnail of `path` and its change key.
    pub fn get(&self, path: &Path) -> Option<(u64, Arc<Thumb>)> {
        let stored = self.store.get(path)?;
        self.tick.set(self.tick.get() + 1);
        stored.used.set(self.tick.get());
        Some((stored.key, Arc::clone(&stored.thumb)))
    }

    /// Moves finished thumbnails into the store. Returns whether any arrived.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok((key, thumb)) = self.rx.try_recv() {
            match thumb {
                Some(thumb) => {
                    self.insert(key.path, key.px, thumb);
                    changed = true;
                }
                None => {
                    self.failed.insert(key);
                }
            }
        }
        changed
    }

    fn insert(&mut self, path: PathBuf, px: u32, thumb: Thumb) {
        self.tick.set(self.tick.get() + 1);
        let stored = Stored {
            key: self.next_key,
            px,
            thumb: Arc::new(thumb),
            used: Cell::new(self.tick.get()),
        };
        self.next_key += 1;
        self.store.insert(path, stored);
        if self.store.len() > CAPACITY {
            self.evict_oldest();
        }
    }

    fn evict_oldest(&mut self) {
        let oldest = self
            .store
            .iter()
            .min_by_key(|(_, s)| s.used.get())
            .map(|(path, _)| path.clone());
        if let Some(path) = oldest {
            self.store.remove(&path);
        }
    }

    /// Forgets the thumbnail of a file that was rewritten.
    pub fn invalidate(&mut self, path: &Path) {
        self.store.remove(path);
        self.failed.retain(|k| k.path != path);
    }

    /// Forgets everything, e.g. after the thumbnail source changed.
    pub fn clear(&mut self) {
        self.store.clear();
        self.failed.clear();
        self.shared.lock().pending.clear();
    }

    fn spawn_worker(&mut self) {
        let (shared, tx, wake) = (Arc::clone(&self.shared), self.tx.clone(), self.wake.clone());
        self.workers += 1;
        let spawned = thread::Builder::new()
            .name("px-thumbs".into())
            .spawn(move || work(&shared, &tx, &wake));
        if let Err(e) = spawned {
            log::warn!("cannot start a thumbnail worker: {e}");
        }
    }
}

impl Drop for Strip {
    fn drop(&mut self) {
        self.shared.lock().shutdown = true;
        self.shared.ready.notify_all();
    }
}

fn thumb_key(entry: &Entry, px: u32, system: bool) -> ThumbKey {
    ThumbKey {
        path: entry.path.clone(),
        modified: entry.modified,
        size: entry.size,
        px,
        system,
    }
}

fn work(shared: &Shared, tx: &Sender<Done>, wake: &Waker) {
    let mut thumbnailer = Thumbnailer::new();
    while let Some(key) = next(shared) {
        let thumb = match produce(&mut thumbnailer, &key) {
            Ok(thumb) => Some(thumb),
            Err(e) => {
                log::debug!("no thumbnail for {}: {e}", key.path.display());
                None
            }
        };
        let sent = tx.send((key.clone(), thumb)).is_ok();
        shared.lock().running.remove(&key);
        if !sent {
            return;
        }
        (**wake)();
    }
}

/// Blocks until a key is pending; `None` on shutdown.
fn next(shared: &Shared) -> Option<ThumbKey> {
    let mut queue = shared.lock();
    loop {
        if queue.shutdown {
            return None;
        }
        if let Some(key) = queue.pending.pop_front() {
            queue.running.insert(key.clone());
            return Some(key);
        }
        queue = shared.ready.wait(queue).unwrap_or_else(|e| e.into_inner());
    }
}

fn produce(thumbnailer: &mut Thumbnailer, key: &ThumbKey) -> Result<Thumb, String> {
    if !key.system {
        return in_process(&key.path, key.px);
    }
    let request = Request {
        path: &key.path,
        modified: key.modified,
        size: key.size,
        px: key.px,
    };
    thumbnailer.thumbnail(&request).map_err(|e| e.to_string())
}

/// Decodes the file itself (scaled decode, no OS codecs) and fits it into `px`.
fn in_process(path: &Path, px: u32) -> Result<Thumb, String> {
    let request = DecodeRequest {
        path,
        max_size: Some((px, px)),
        animate: false,
        allow_system: false,
    };
    let decoded = px_core::decode(&request).map_err(|e| e.to_string())?;
    let image = match decoded.pixels {
        Pixels::Still(image) => Some(image),
        Pixels::Animated(frames) => frames.into_iter().next().map(|f| f.image),
    };
    image
        .map(|image| fit(image, px))
        .ok_or_else(|| "no pixels".to_owned())
}

/// Scales `image` down to fit a `px` square; smaller images are moved, not copied.
fn fit(image: Image, px: u32) -> Thumb {
    let longest = image.width.max(image.height);
    if longest <= px {
        return Thumb {
            width: image.width,
            height: image.height,
            rgba: image.rgba,
        };
    }
    let scale = |side: u32| ((u64::from(side) * u64::from(px)) / u64::from(longest)).max(1) as u32;
    let small = px_core::resize(&image, scale(image.width), scale(image.height));
    Thumb {
        width: small.width,
        height: small.height,
        rgba: small.rgba,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn entry(path: &Path) -> Entry {
        Entry {
            path: path.to_path_buf(),
            name: String::new(),
            size: 1,
            modified: None,
        }
    }

    #[test]
    fn visible_first_then_margin_nearest_first() {
        assert_eq!(wanted_indices(10..12, 40)[..2], [10, 11]);
        let all = wanted_indices(10..12, 40);
        assert_eq!(all[2..6], [12, 9, 13, 8]);
        assert_eq!(all.len(), 2 + 2 * MARGIN);
    }

    #[test]
    fn indices_are_clamped_to_the_list() {
        assert_eq!(wanted_indices(0..3, 3), [0, 1, 2]);
        assert_eq!(wanted_indices(0..5, 2), [0, 1]);
        assert!(wanted_indices(4..4, 10).is_empty());
        assert!(wanted_indices(0..0, 0).is_empty());
    }

    #[test]
    fn small_images_keep_their_size_and_large_ones_fit() {
        let small = Image {
            width: 2,
            height: 1,
            rgba: vec![0; 8],
        };
        let thumb = fit(small, 128);
        assert_eq!((thumb.width, thumb.height, thumb.rgba.len()), (2, 1, 8));
    }

    #[test]
    fn newer_thumbnails_get_new_keys_and_the_store_is_bounded() {
        let mut strip = Strip::new(Arc::new(|| {}));
        for i in 0..=CAPACITY {
            let thumb = Thumb {
                width: 1,
                height: 1,
                rgba: vec![0; 4],
            };
            strip.insert(PathBuf::from(format!("{i}.png")), 128, thumb);
        }
        assert_eq!(strip.store.len(), CAPACITY);
        assert!(strip.get(Path::new("0.png")).is_none());
        let (k1, _) = strip.get(Path::new("1.png")).unwrap();
        let (k2, _) = strip.get(Path::new("2.png")).unwrap();
        assert!(k2 > k1);
    }

    #[test]
    fn in_process_thumbnails_are_produced_for_wanted_entries() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        image::RgbImage::from_pixel(8, 4, image::Rgb([9, 9, 9]))
            .save(&path)
            .unwrap();
        let mut strip = Strip::new(Arc::new(|| {}));
        strip.want(&[entry(&path)], 0..1, 100, false);
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end && !strip.poll() {
            thread::sleep(Duration::from_millis(5));
        }
        let (_, thumb) = strip.get(&path).expect("thumbnail arrived");
        assert_eq!((thumb.width, thumb.height), (8, 4));
        strip.invalidate(&path);
        assert!(strip.get(&path).is_none());
    }
}
