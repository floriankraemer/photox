//! LRU cache of decoded images with a byte budget.
//!
//! Entries are keyed by path and the size class they were decoded at. A cached decode satisfies
//! every request it covers: a full-resolution decode covers all, a box decode covers boxes that
//! are not much larger than itself. The current image is never evicted.

use px_core::Decoded;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// How much of an image a decode holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Class {
    /// Full resolution.
    Full,
    /// Decoded to fit this box in physical pixels.
    Fit(u32, u32),
}

impl Class {
    /// The class of a viewport box. Rounding up to 64 px keeps tiny window changes in one class.
    pub fn viewport(width: u32, height: u32) -> Self {
        Self::Fit(width.next_multiple_of(64), height.next_multiple_of(64))
    }

    pub fn max_size(self) -> Option<(u32, u32)> {
        match self {
            Self::Full => None,
            Self::Fit(w, h) => Some((w, h)),
        }
    }

    /// Whether a decode of class `self` can stand in for one of class `want`.
    /// A box decode within 20 % of the wanted box is good enough, so dragging a window edge
    /// does not decode again for every few pixels.
    pub fn covers(self, want: Class) -> bool {
        match (self, want) {
            (Self::Full, _) => true,
            (Self::Fit(..), Self::Full) => false,
            (Self::Fit(a, b), Self::Fit(w, h)) => {
                u64::from(a) * 5 >= u64::from(w) * 4 && u64::from(b) * 5 >= u64::from(h) * 4
            }
        }
    }
}

struct Slot {
    path: PathBuf,
    class: Class,
    decoded: Arc<Decoded>,
    bytes: usize,
}

/// Least recently used at the front.
pub(crate) struct Cache {
    slots: Vec<Slot>,
    bytes: usize,
    budget: usize,
}

fn budget_bytes(mb: u32) -> usize {
    (mb as usize).saturating_mul(1024 * 1024)
}

impl Cache {
    pub fn new(budget_mb: u32) -> Self {
        Self::with_budget(budget_bytes(budget_mb))
    }

    fn with_budget(budget: usize) -> Self {
        Self {
            slots: Vec::new(),
            bytes: 0,
            budget,
        }
    }

    pub fn set_budget_mb(&mut self, mb: u32, pinned: Option<&Path>) {
        self.budget = budget_bytes(mb);
        self.evict(pinned);
    }

    /// Whether a cached decode covers `want`; does not touch the LRU order.
    pub fn contains(&self, path: &Path, want: Class) -> bool {
        self.slots
            .iter()
            .any(|s| s.path.as_path() == path && s.class.covers(want))
    }

    /// The smallest cached decode covering `want`, marked as most recently used.
    pub fn get(&mut self, path: &Path, want: Class) -> Option<Arc<Decoded>> {
        let index = self
            .slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.path.as_path() == path && s.class.covers(want))
            .min_by_key(|(_, s)| s.bytes)
            .map(|(i, _)| i)?;
        let slot = self.slots.remove(index);
        let decoded = Arc::clone(&slot.decoded);
        self.slots.push(slot);
        Some(decoded)
    }

    /// Stores a decode and evicts old entries beyond the budget, never those of `pinned`.
    pub fn insert(
        &mut self,
        path: PathBuf,
        class: Class,
        decoded: Arc<Decoded>,
        pinned: Option<&Path>,
    ) {
        self.remove_where(|s| s.path == path && s.class == class);
        let bytes = decoded.pixels.byte_size();
        self.bytes += bytes;
        self.slots.push(Slot {
            path,
            class,
            decoded,
            bytes,
        });
        self.evict(pinned);
    }

    pub fn invalidate(&mut self, path: &Path) {
        self.remove_where(|s| s.path.as_path() == path);
    }

    pub fn clear(&mut self) {
        self.slots.clear();
        self.bytes = 0;
    }

    fn remove_where(&mut self, doomed: impl Fn(&Slot) -> bool) {
        self.slots.retain(|s| !doomed(s));
        self.bytes = self.slots.iter().map(|s| s.bytes).sum();
    }

    fn evict(&mut self, pinned: Option<&Path>) {
        while self.bytes > self.budget {
            let victim = self
                .slots
                .iter()
                .position(|s| Some(s.path.as_path()) != pinned);
            let Some(index) = victim else { break };
            self.bytes -= self.slots.remove(index).bytes;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use px_core::{Format, Image, Pixels};

    fn decoded(side: u32) -> Arc<Decoded> {
        let rgba = vec![0; (side * side * 4) as usize];
        Arc::new(Decoded {
            pixels: Pixels::Still(Image {
                width: side,
                height: side,
                rgba,
            }),
            full_size: (side, side),
            scaled: false,
            format: Format::Png,
        })
    }

    fn path(name: &str) -> PathBuf {
        PathBuf::from(name)
    }

    #[test]
    fn oldest_entries_are_evicted_over_the_budget() {
        // 100x100 RGBA = 40_000 bytes; the budget holds two.
        let mut cache = Cache::with_budget(90_000);
        for name in ["a", "b", "c"] {
            cache.insert(path(name), Class::Full, decoded(100), None);
        }
        assert!(!cache.contains(Path::new("a"), Class::Full));
        assert!(cache.contains(Path::new("b"), Class::Full));
        assert!(cache.contains(Path::new("c"), Class::Full));
        assert_eq!(cache.bytes, 80_000);
    }

    #[test]
    fn reading_an_entry_protects_it_from_eviction() {
        let mut cache = Cache::with_budget(90_000);
        cache.insert(path("a"), Class::Full, decoded(100), None);
        cache.insert(path("b"), Class::Full, decoded(100), None);
        assert!(cache.get(Path::new("a"), Class::Full).is_some());
        cache.insert(path("c"), Class::Full, decoded(100), None);
        assert!(cache.contains(Path::new("a"), Class::Full));
        assert!(!cache.contains(Path::new("b"), Class::Full));
    }

    #[test]
    fn the_pinned_path_is_never_evicted() {
        let mut cache = Cache::with_budget(50_000);
        let pinned = path("cur");
        cache.insert(pinned.clone(), Class::Full, decoded(100), Some(&pinned));
        cache.insert(path("x"), Class::Full, decoded(100), Some(&pinned));
        assert!(cache.contains(&pinned, Class::Full));
        assert!(!cache.contains(Path::new("x"), Class::Full));
    }

    #[test]
    fn full_resolution_satisfies_a_viewport_request() {
        let mut cache = Cache::with_budget(1 << 20);
        cache.insert(path("a"), Class::Full, decoded(10), None);
        assert!(
            cache
                .get(Path::new("a"), Class::viewport(800, 600))
                .is_some()
        );
    }

    #[test]
    fn a_box_decode_does_not_satisfy_full_or_a_much_larger_box() {
        let mut cache = Cache::with_budget(1 << 20);
        cache.insert(path("a"), Class::viewport(800, 600), decoded(10), None);
        assert!(!cache.contains(Path::new("a"), Class::Full));
        assert!(!cache.contains(Path::new("a"), Class::viewport(1600, 1200)));
        assert!(cache.contains(Path::new("a"), Class::viewport(840, 630)));
        assert!(cache.contains(Path::new("a"), Class::viewport(400, 300)));
    }

    #[test]
    fn invalidate_drops_every_class_of_a_path() {
        let mut cache = Cache::with_budget(1 << 20);
        cache.insert(path("a"), Class::Full, decoded(10), None);
        cache.insert(path("a"), Class::viewport(64, 64), decoded(10), None);
        cache.insert(path("b"), Class::Full, decoded(10), None);
        cache.invalidate(Path::new("a"));
        assert!(!cache.contains(Path::new("a"), Class::viewport(64, 64)));
        assert!(cache.contains(Path::new("b"), Class::Full));
        assert_eq!(cache.bytes, 400);
    }
}
