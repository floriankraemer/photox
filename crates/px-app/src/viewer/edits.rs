//! Saving rotations and resizes on short-lived worker threads.

use crate::viewer::Waker;
use px_core::{ResizeTarget, Rotation, SaveError};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::thread;

/// What a save worker reports back.
pub(super) enum Edit {
    /// One entry per file: the rotation that was written, or why it was not.
    Rotations(Vec<(PathBuf, Rotation, Result<(), SaveError>)>),
    Resized {
        path: PathBuf,
        target: ResizeTarget,
        result: Result<PathBuf, SaveError>,
    },
}

pub(super) struct ResizeJob {
    pub path: PathBuf,
    pub rotation: Rotation,
    pub width: u32,
    pub height: u32,
    pub target: ResizeTarget,
    pub quality: u8,
}

pub(super) fn spawn_rotations(
    tx: Sender<Edit>,
    waker: Waker,
    jobs: Vec<(PathBuf, Rotation)>,
    quality: u8,
) {
    spawn("px-save-rotation", move || {
        let done = jobs
            .into_iter()
            .map(|(path, rotation)| {
                let result = px_core::save_rotation(&path, rotation, quality);
                (path, rotation, result)
            })
            .collect();
        deliver(&tx, &waker, Edit::Rotations(done));
    });
}

pub(super) fn spawn_resize(tx: Sender<Edit>, waker: Waker, job: ResizeJob) {
    spawn("px-save-resize", move || {
        let result = px_core::save_resized(
            &job.path,
            job.rotation,
            job.width,
            job.height,
            job.target,
            job.quality,
        );
        let edit = Edit::Resized {
            path: job.path,
            target: job.target,
            result,
        };
        deliver(&tx, &waker, edit);
    });
}

fn deliver(tx: &Sender<Edit>, waker: &Waker, edit: Edit) {
    if tx.send(edit).is_ok() {
        (**waker)();
    }
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    if let Err(e) = thread::Builder::new().name(name.to_owned()).spawn(work) {
        log::error!("cannot start {name}: {e}");
    }
}
