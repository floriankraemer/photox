//! Listing the images next to the opened file.
//!
//! Listing runs on a background thread: one `read_dir`, metadata taken from the directory entries
//! only, natural sort, then the opened file is located. The entry list is replaced as a whole.

use crate::viewer::Waker;
use px_core::is_supported_path;
use std::cmp::Ordering;
use std::fs;
use std::io;
use std::iter::Peekable;
use std::path::{Path, PathBuf};
use std::str::Chars;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::SystemTime;

/// One image file of the folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    /// File name for display.
    pub name: String,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

/// Natural, case-insensitive order: `img2` < `img10`. Names that differ only in case or
/// leading zeros compare equal; callers break ties on the raw name.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        let (x, y) = match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => (x, y),
        };
        let order = if x.is_ascii_digit() && y.is_ascii_digit() {
            take_number(&mut a).cmp(&take_number(&mut b))
        } else {
            a.next();
            b.next();
            x.to_lowercase().cmp(y.to_lowercase())
        };
        if order != Ordering::Equal {
            return order;
        }
    }
}

/// Consumes a run of ASCII digits; absurdly long runs saturate.
fn take_number(chars: &mut Peekable<Chars<'_>>) -> u128 {
    let mut value: u128 = 0;
    while let Some(digit) = chars.peek().and_then(|c| c.to_digit(10)) {
        value = value.saturating_mul(10).saturating_add(u128::from(digit));
        chars.next();
    }
    value
}

fn entry_of(item: &fs::DirEntry) -> Option<Entry> {
    if item.file_type().ok()?.is_dir() {
        return None;
    }
    let path = item.path();
    if !is_supported_path(&path) {
        return None;
    }
    let meta = item.metadata().ok();
    Some(Entry {
        name: item.file_name().to_string_lossy().into_owned(),
        size: meta.as_ref().map_or(0, fs::Metadata::len),
        modified: meta.and_then(|m| m.modified().ok()),
        path,
    })
}

/// The supported image files directly inside `dir`, in natural order of their names.
pub(crate) fn list_dir(dir: &Path) -> io::Result<Vec<Entry>> {
    let mut entries: Vec<Entry> = fs::read_dir(dir)?
        .filter_map(Result::ok)
        .filter_map(|item| entry_of(&item))
        .collect();
    entries.sort_by(|a, b| natural_cmp(&a.name, &b.name).then_with(|| a.name.cmp(&b.name)));
    Ok(entries)
}

/// Index of `path` in `entries`: the same path, else the same file name ignoring case.
pub(crate) fn locate(entries: &[Entry], path: &Path) -> Option<usize> {
    if let Some(i) = entries.iter().position(|e| e.path == path) {
        return Some(i);
    }
    let name = path.file_name()?.to_string_lossy();
    entries
        .iter()
        .position(|e| e.name.eq_ignore_ascii_case(&name))
}

struct Listing {
    generation: u64,
    dir: PathBuf,
    entries: Vec<Entry>,
    located: Option<usize>,
    /// The listed path was a folder: the caller opens its first image.
    was_dir: bool,
}

fn build_listing(generation: u64, path: &Path) -> Listing {
    let was_dir = path.is_dir();
    let dir = if was_dir {
        path.to_path_buf()
    } else {
        path.parent().map_or_else(PathBuf::new, Path::to_path_buf)
    };
    let entries = list_dir(&dir).unwrap_or_else(|e| {
        log::warn!("cannot list {}: {e}", dir.display());
        Vec::new()
    });
    let located = if was_dir {
        None
    } else {
        locate(&entries, path)
    };
    Listing {
        generation,
        dir,
        entries,
        located,
        was_dir,
    }
}

/// The image list of the current folder and the machinery to refresh it.
pub(crate) struct Folder {
    pub entries: Vec<Entry>,
    pub index: Option<usize>,
    dir: Option<PathBuf>,
    generation: u64,
    tx: Sender<Listing>,
    rx: Receiver<Listing>,
}

impl Folder {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            entries: Vec::new(),
            index: None,
            dir: None,
            generation: 0,
            tx,
            rx,
        }
    }

    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// Forgets the list; listings still in flight are ignored.
    pub fn clear(&mut self) {
        self.generation += 1;
        self.entries.clear();
        self.index = None;
        self.dir = None;
    }

    /// Starts listing for `path` (a file: its folder, locating it; a folder: itself). Any listing
    /// requested earlier is superseded.
    pub fn list(&mut self, path: PathBuf, waker: &Waker) {
        self.generation += 1;
        let (generation, tx, waker) = (self.generation, self.tx.clone(), waker.clone());
        let spawned = thread::Builder::new()
            .name("px-list".into())
            .spawn(move || {
                let listing = build_listing(generation, &path);
                if tx.send(listing).is_ok() {
                    (*waker)();
                }
            });
        if let Err(e) = spawned {
            log::warn!("cannot start the folder listing: {e}");
        }
    }

    /// Applies one finished, current listing. Returns `Some(was_dir)` when the list changed.
    pub fn poll(&mut self) -> Option<bool> {
        while let Ok(listing) = self.rx.try_recv() {
            if listing.generation == self.generation {
                self.dir = Some(listing.dir);
                self.entries = listing.entries;
                self.index = listing.located;
                return Some(listing.was_dir);
            }
        }
        None
    }

    /// Sets `index` from the current list without touching the disk.
    pub fn locate(&mut self, path: &Path) {
        self.index = locate(&self.entries, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    #[test]
    fn numbers_compare_by_value_and_case_is_ignored() {
        assert_eq!(natural_cmp("img2", "img10"), Ordering::Less);
        assert_eq!(natural_cmp("IMG2.jpg", "img10.jpg"), Ordering::Less);
        assert_eq!(natural_cmp("img10", "img9"), Ordering::Greater);
        assert_eq!(natural_cmp("a9b", "a10b"), Ordering::Less);
        assert_eq!(natural_cmp("File", "file"), Ordering::Equal);
        assert_eq!(natural_cmp("x01", "x1"), Ordering::Equal);
    }

    #[test]
    fn prefixes_sort_before_longer_names() {
        assert_eq!(natural_cmp("file", "file1"), Ordering::Less);
        assert_eq!(natural_cmp("", "a"), Ordering::Less);
        assert_eq!(natural_cmp("b", "a1"), Ordering::Greater);
    }

    #[test]
    fn huge_digit_runs_do_not_overflow() {
        let long = "9".repeat(60);
        assert_eq!(natural_cmp(&long, &long), Ordering::Equal);
    }

    #[test]
    fn listing_keeps_supported_files_in_natural_order() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["b10.PNG", "b2.png", "a.jpg", "note.txt", "noext"] {
            fs::write(dir.path().join(name), b"x").unwrap();
        }
        fs::create_dir(dir.path().join("sub.png")).unwrap();
        let entries = list_dir(dir.path()).unwrap();
        let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["a.jpg", "b2.png", "b10.PNG"]);
        assert_eq!(entries[0].size, 1);
        assert!(entries[0].modified.is_some());
    }

    #[test]
    fn locate_finds_the_path_or_a_case_variant() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.png", "b.png"] {
            fs::write(dir.path().join(name), b"x").unwrap();
        }
        let entries = list_dir(dir.path()).unwrap();
        assert_eq!(locate(&entries, &dir.path().join("b.png")), Some(1));
        assert_eq!(locate(&entries, Path::new("elsewhere/A.PNG")), Some(0));
        assert_eq!(locate(&entries, &dir.path().join("c.png")), None);
    }

    fn wait(folder: &mut Folder) -> bool {
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end {
            if let Some(was_dir) = folder.poll() {
                return was_dir;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("listing timed out");
    }

    #[test]
    fn a_file_is_located_and_a_folder_reports_was_dir() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.png", "b.png"] {
            fs::write(dir.path().join(name), b"x").unwrap();
        }
        let waker: Waker = Arc::new(|| {});
        let mut folder = Folder::new();
        folder.list(dir.path().join("b.png"), &waker);
        assert!(!wait(&mut folder));
        assert_eq!((folder.entries.len(), folder.index), (2, Some(1)));
        folder.list(dir.path().to_path_buf(), &waker);
        assert!(wait(&mut folder));
        assert_eq!(folder.index, None);
        assert_eq!(folder.dir(), Some(dir.path()));
    }

    #[test]
    fn superseded_listings_are_dropped() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.png"), b"x").unwrap();
        let waker: Waker = Arc::new(|| {});
        let mut folder = Folder::new();
        folder.list(dir.path().join("a.png"), &waker);
        folder.clear();
        thread::sleep(Duration::from_millis(200));
        assert_eq!(folder.poll(), None);
        assert!(folder.entries.is_empty());
    }
}
