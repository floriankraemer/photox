//! Startup timing, logged once per milestone, so renderer and binary-size changes can be measured.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();
pub static FIRST_FRAME: AtomicBool = AtomicBool::new(false);
pub static FIRST_IMAGE: AtomicBool = AtomicBool::new(false);

/// Call first thing in `main`.
pub fn mark() {
    START.get_or_init(Instant::now);
}

/// Logs `what` with the time since [`mark`], the first time it is called for `flag`.
pub fn milestone(flag: &AtomicBool, what: &str) {
    if flag.swap(true, Ordering::Relaxed) {
        return;
    }
    if let Some(start) = START.get() {
        log::info!("{what} after {} ms", start.elapsed().as_millis());
    }
}
