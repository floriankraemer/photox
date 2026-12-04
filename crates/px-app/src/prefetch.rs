//! Decode scheduling: which neighbours to prepare, and the worker pool that decodes them.
//!
//! The viewer hands the pool the complete, prioritized list of wanted jobs on every navigation.
//! That list replaces the queue, so jobs for images the user has moved away from are never decoded.
//! Jobs already running finish; their results still land in the cache.

use crate::cache::Class;
use crate::viewer::Waker;
use px_core::{DecodeRequest, Decoded};
use std::collections::{HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;

/// Identifies one decode. `epoch` changes when cached pixels become invalid (a file was
/// rewritten, codec settings changed), so results of older epochs are dropped.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct JobKey {
    pub path: PathBuf,
    pub class: Class,
    pub epoch: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct Job {
    pub key: JobKey,
    pub animate: bool,
    pub allow_system: bool,
}

pub(crate) struct Done {
    pub key: JobKey,
    pub result: Result<Decoded, String>,
}

/// Indices to prepare around `index`: next, previous, next+1, previous+1, ... up to `depth`
/// in each direction, without duplicates and without `index` itself.
pub(crate) fn neighbours(index: usize, len: usize, depth: usize, wrap: bool) -> Vec<usize> {
    let mut out = Vec::with_capacity(depth * 2);
    let steps = (1..=depth).flat_map(|step| [(step, true), (step, false)]);
    for (step, forward) in steps {
        if let Some(i) = offset(index, len, step, forward, wrap)
            && i != index
            && !out.contains(&i)
        {
            out.push(i);
        }
    }
    out
}

fn offset(index: usize, len: usize, step: usize, forward: bool, wrap: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    if wrap {
        let step = step % len;
        return Some(if forward {
            (index + step) % len
        } else {
            (index + len - step) % len
        });
    }
    if forward {
        index.checked_add(step).filter(|i| *i < len)
    } else {
        index.checked_sub(step)
    }
}

#[derive(Default)]
struct State {
    pending: VecDeque<Job>,
    running: HashSet<JobKey>,
    shutdown: bool,
}

struct Shared {
    state: Mutex<State>,
    ready: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub(crate) struct DecodePool {
    shared: Arc<Shared>,
    rx: Receiver<Done>,
}

/// Cores minus one for the UI, at least one and at most four: more would only fight for the disk.
fn worker_count() -> usize {
    thread::available_parallelism()
        .map_or(2, |n| n.get())
        .saturating_sub(1)
        .clamp(1, 4)
}

impl DecodePool {
    pub fn new(waker: &Waker) -> Self {
        Self::with_workers(waker, worker_count())
    }

    fn with_workers(waker: &Waker, workers: usize) -> Self {
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            ready: Condvar::new(),
        });
        for n in 0..workers {
            spawn_worker(n, &shared, &tx, waker);
        }
        Self { shared, rx }
    }

    /// Replaces the queue with `jobs` (most urgent first). Jobs that are already running are skipped.
    pub fn want(&self, jobs: Vec<Job>) {
        {
            let mut state = self.shared.lock();
            let pending: VecDeque<Job> = jobs
                .into_iter()
                .filter(|job| !state.running.contains(&job.key))
                .collect();
            state.pending = pending;
        }
        self.shared.ready.notify_all();
    }

    pub fn try_recv(&self) -> Option<Done> {
        self.rx.try_recv().ok()
    }
}

impl Drop for DecodePool {
    fn drop(&mut self) {
        self.shared.lock().shutdown = true;
        self.shared.ready.notify_all();
    }
}

fn spawn_worker(n: usize, shared: &Arc<Shared>, tx: &Sender<Done>, waker: &Waker) {
    let (shared, tx, waker) = (Arc::clone(shared), tx.clone(), Arc::clone(waker));
    let spawned = thread::Builder::new()
        .name(format!("px-decode-{n}"))
        .spawn(move || work(&shared, &tx, &waker));
    if let Err(e) = spawned {
        log::warn!("cannot start a decode worker: {e}");
    }
}

fn work(shared: &Shared, tx: &Sender<Done>, waker: &Waker) {
    while let Some(job) = next(shared) {
        let result = run(&job);
        let key = job.key;
        let sent = tx
            .send(Done {
                key: key.clone(),
                result,
            })
            .is_ok();
        // After the send, so a key is never neither running nor delivered.
        shared.lock().running.remove(&key);
        if !sent {
            return;
        }
        (**waker)();
    }
}

/// Blocks until a job is pending; `None` on shutdown.
fn next(shared: &Shared) -> Option<Job> {
    let mut state = shared.lock();
    loop {
        if state.shutdown {
            return None;
        }
        if let Some(job) = state.pending.pop_front() {
            state.running.insert(job.key.clone());
            return Some(job);
        }
        state = shared.ready.wait(state).unwrap_or_else(|e| e.into_inner());
    }
}

fn run(job: &Job) -> Result<Decoded, String> {
    let request = DecodeRequest {
        path: &job.key.path,
        max_size: job.key.class.max_size(),
        animate: job.animate,
        allow_system: job.allow_system,
    };
    match catch_unwind(AssertUnwindSafe(|| px_core::decode(&request))) {
        Ok(result) => result.map_err(|e| e.to_string()),
        Err(_) => Err("the decoder crashed on this file".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(name: &str) -> Job {
        Job {
            key: JobKey {
                path: PathBuf::from(name),
                class: Class::Full,
                epoch: 0,
            },
            animate: false,
            allow_system: false,
        }
    }

    #[test]
    fn neighbours_alternate_next_first() {
        assert_eq!(neighbours(5, 10, 2, false), [6, 4, 7, 3]);
        assert_eq!(neighbours(5, 10, 0, false), Vec::<usize>::new());
    }

    #[test]
    fn neighbours_stop_at_the_ends_without_wrap() {
        assert_eq!(neighbours(0, 10, 2, false), [1, 2]);
        assert_eq!(neighbours(9, 10, 2, false), [8, 7]);
        assert_eq!(neighbours(0, 1, 3, false), Vec::<usize>::new());
    }

    #[test]
    fn neighbours_wrap_without_duplicates() {
        assert_eq!(neighbours(0, 10, 2, true), [1, 9, 2, 8]);
        assert_eq!(neighbours(0, 3, 4, true), [1, 2]);
        assert_eq!(neighbours(0, 0, 4, true), Vec::<usize>::new());
    }

    #[test]
    fn a_new_want_replaces_the_pending_queue() {
        let waker: Waker = Arc::new(|| {});
        let pool = DecodePool::with_workers(&waker, 0);
        pool.want(vec![job("a"), job("b")]);
        assert_eq!(pool.shared.lock().pending.len(), 2);
        pool.want(vec![job("c")]);
        let state = pool.shared.lock();
        assert_eq!(state.pending.len(), 1);
        assert_eq!(state.pending[0].key.path, PathBuf::from("c"));
    }

    #[test]
    fn running_jobs_are_not_queued_again() {
        let waker: Waker = Arc::new(|| {});
        let pool = DecodePool::with_workers(&waker, 0);
        pool.shared.lock().running.insert(job("a").key);
        pool.want(vec![job("a"), job("b")]);
        assert_eq!(pool.shared.lock().pending.len(), 1);
    }
}
