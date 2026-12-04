//! The viewer state machine: folder, current image, background decoding, pending rotations.
//!
//! CONTRACT: px-gui calls only the public API below. Every method is non-blocking (no decoding
//! or directory listing on the caller's thread); results arrive through worker channels and are
//! drained by [`Viewer::poll`], which the GUI calls once per frame.
//!
//! Decodes are requested at the viewport box. Until [`Viewer::set_viewport`] has been called
//! nothing is decoded, so the first decode is already at the right size.

mod edits;
mod helpers;
#[cfg(test)]
mod tests;

use crate::cache::{Cache, Class};
use crate::folder::{Entry, Folder};
use crate::i18n::{t, tr};
use crate::prefetch::{DecodePool, Done, Job, JobKey, neighbours};
use crate::settings::Settings;
use crate::strip::Strip;
use edits::{Edit, ResizeJob};
use helpers::{file_name_of, pixel_count, placeholder_from, residual, save_error_text};
use px_core::{Decoded, ResizeTarget, Rotation, SaveError, is_supported_path};
use px_thumbs::Thumb;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

/// Called from worker threads when new results are ready (the GUI passes `ctx.request_repaint`).
pub type Waker = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Debug, PartialEq)]
pub enum LoadStatus {
    /// Nothing opened.
    Empty,
    /// Decoding the current image; a lower-resolution placeholder may already be shown.
    Loading,
    Ready,
    /// Decode failed; message is user-facing (already translated).
    Failed(String),
}

/// What the canvas shows now.
#[derive(Clone, Debug)]
pub struct ShownImage {
    /// Changes whenever `decoded` is a different buffer; the GUI re-uploads the texture only then.
    pub key: u64,
    pub path: PathBuf,
    pub decoded: Arc<Decoded>,
    /// Unsaved on-screen rotation (applied by the GUI when drawing, not baked into pixels).
    pub rotation: Rotation,
    /// `true` while only a thumbnail-quality placeholder is shown.
    pub placeholder: bool,
}

pub struct Viewer {
    settings: Settings,
    waker: Waker,
    pool: DecodePool,
    cache: Cache,
    strip: Strip,
    folder: Folder,
    /// The image the user is looking at, which may not be in `folder` yet.
    current: Option<PathBuf>,
    viewport: (u32, u32),
    /// Full resolution was requested for the current image.
    full_wanted: bool,
    /// Bumped when cached pixels become invalid; decodes of older epochs are dropped.
    epoch: u64,
    shown: Option<ShownImage>,
    next_key: u64,
    /// Replace the shown image by the next decode of the current path, even at equal size.
    force_swap: bool,
    status: LoadStatus,
    /// User-facing decode errors by path; such files are not tried again.
    failed: HashMap<PathBuf, String>,
    rotations: HashMap<PathBuf, Rotation>,
    /// Paths whose rotation is being written right now.
    saving: HashSet<PathBuf>,
    notices: VecDeque<Notice>,
    edits_tx: Sender<Edit>,
    edits_rx: Receiver<Edit>,
    /// Something visible changed since the last `poll`.
    dirty: bool,
}

impl Viewer {
    /// Spawns the worker pool. `waker` is called whenever `poll` would return `true`.
    pub fn new(mut settings: Settings, waker: Waker) -> Self {
        settings.clamp();
        let (edits_tx, edits_rx) = mpsc::channel();
        Self {
            cache: Cache::new(settings.cache_mb),
            pool: DecodePool::new(&waker),
            strip: Strip::new(Arc::clone(&waker)),
            folder: Folder::new(),
            settings,
            waker,
            current: None,
            viewport: (0, 0),
            full_wanted: false,
            epoch: 0,
            shown: None,
            next_key: 1,
            force_swap: false,
            status: LoadStatus::Empty,
            failed: HashMap::new(),
            rotations: HashMap::new(),
            saving: HashSet::new(),
            notices: VecDeque::new(),
            edits_tx,
            edits_rx,
            dirty: false,
        }
    }

    /// Opens a file: starts decoding it immediately, lists its folder in the background.
    /// A folder path opens its first image.
    pub fn open(&mut self, path: &Path) {
        // Absolute with native separators: the Windows shell rejects `C:/dir\file` mixes.
        let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let path = absolute.as_path();
        let is_file = is_supported_path(path);
        if is_file && self.folder.dir() == path.parent() {
            self.folder.locate(path);
        } else {
            self.folder.clear();
        }
        self.folder.list(path.to_path_buf(), &self.waker);
        if is_file {
            self.select(path.to_path_buf());
        } else {
            self.clear_current(LoadStatus::Loading);
        }
    }

    /// Size of the canvas in physical pixels. Decodes target this box; a larger change re-decodes.
    pub fn set_viewport(&mut self, width: u32, height: u32) {
        if self.viewport == (width, height) {
            return;
        }
        self.viewport = (width, height);
        self.refresh_jobs();
    }

    /// The user zoomed past the decoded resolution: decode the current image at full resolution.
    pub fn request_full_resolution(&mut self) {
        let already_full = self.shown.as_ref().is_some_and(|s| !s.decoded.scaled);
        if self.full_wanted || self.current.is_none() || already_full {
            return;
        }
        self.full_wanted = true;
        self.refresh_shown();
        self.refresh_jobs();
    }

    /// Drains worker results. Returns `true` when anything visible changed.
    pub fn poll(&mut self) -> bool {
        self.drain_edits();
        self.drain_folder();
        self.drain_decodes();
        if self.strip.poll() {
            self.dirty = true;
            self.show_placeholder_if_missing();
        }
        std::mem::take(&mut self.dirty)
    }

    pub fn status(&self) -> LoadStatus {
        self.status.clone()
    }

    pub fn shown(&self) -> Option<&ShownImage> {
        self.shown.as_ref()
    }

    /// Images of the current folder in display order (natural sort by file name).
    pub fn entries(&self) -> &[Entry] {
        &self.folder.entries
    }

    pub fn index(&self) -> Option<usize> {
        self.folder.index
    }

    pub fn go_to(&mut self, index: usize) {
        let Some(entry) = self.folder.entries.get(index) else {
            return;
        };
        let path = entry.path.clone();
        self.folder.index = Some(index);
        self.select(path);
    }

    pub fn next(&mut self) {
        if let Some(index) = self.step(true) {
            self.go_to(index);
        }
    }

    pub fn prev(&mut self) {
        if let Some(index) = self.step(false) {
            self.go_to(index);
        }
    }

    pub fn first(&mut self) {
        self.go_to(0);
    }

    pub fn last(&mut self) {
        if let Some(last) = self.folder.entries.len().checked_sub(1) {
            self.go_to(last);
        }
    }

    pub fn rotate_cw(&mut self) {
        self.rotate(Rotation::cw);
    }

    pub fn rotate_ccw(&mut self) {
        self.rotate(Rotation::ccw);
    }

    /// Unsaved rotation of the current image.
    pub fn rotation(&self) -> Rotation {
        self.current
            .as_ref()
            .and_then(|path| self.rotations.get(path))
            .copied()
            .unwrap_or_default()
    }

    /// Number of images with an unsaved rotation (asked about on exit).
    pub fn unsaved_rotations(&self) -> usize {
        self.rotations.len()
    }

    /// Writes the current image's rotation to its file (runs on a worker; result via `take_notice`).
    pub fn save_rotation(&mut self) {
        let Some(path) = self.current.clone() else {
            return;
        };
        if let Some(rotation) = self.rotations.get(&path).copied() {
            self.save_rotations(vec![(path, rotation)]);
        }
    }

    /// Writes every pending rotation (used by the exit prompt).
    pub fn save_all_rotations(&mut self) {
        let jobs: Vec<_> = self
            .rotations
            .iter()
            .map(|(p, r)| (p.clone(), *r))
            .collect();
        self.save_rotations(jobs);
    }

    /// Resizes the current image to `width` x `height` (size after rotation) and writes it
    /// to a copy or the original (on a worker; result via `take_notice`). After resizing the
    /// original, the image is re-decoded; after a copy, the folder is re-listed.
    pub fn resize(&mut self, width: u32, height: u32, target: ResizeTarget) {
        let Some(path) = self.current.clone() else {
            return;
        };
        let job = ResizeJob {
            rotation: self.rotation(),
            path,
            width,
            height,
            target,
            quality: self.settings.jpeg_quality,
        };
        edits::spawn_resize(self.edits_tx.clone(), Arc::clone(&self.waker), job);
    }

    /// Full-resolution size of the current image after on-screen rotation, for the resize dialog.
    pub fn current_size(&self) -> Option<(u32, u32)> {
        let shown = self.shown.as_ref()?;
        if shown.placeholder || Some(&shown.path) != self.current.as_ref() {
            return None;
        }
        let (width, height) = shown.decoded.full_size;
        Some(if self.rotation().swaps_axes() {
            (height, width)
        } else {
            (width, height)
        })
    }

    /// One user-facing message (translated) from a finished save/resize/error, oldest first.
    pub fn take_notice(&mut self) -> Option<Notice> {
        self.notices.pop_front()
    }

    /// The filmstrip shows `range`; thumbnails for it (plus a margin) are scheduled, others cancelled.
    pub fn set_strip_visible(&mut self, range: Range<usize>, edge_px: u32) {
        let system = self.settings.use_system_thumbnails;
        self.strip
            .want(&self.folder.entries, range, edge_px, system);
    }

    /// Thumbnail for entry `index`, if loaded. `key` changes when the thumb changes.
    pub fn strip_thumb(&self, index: usize) -> Option<(u64, Arc<Thumb>)> {
        let entry = self.folder.entries.get(index)?;
        self.strip.get(&entry.path)
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Applies changed settings (cache budget, prefetch, codecs...). Does not save them.
    pub fn set_settings(&mut self, mut settings: Settings) {
        settings.clamp();
        let old = &self.settings;
        let decode_changed = settings.play_animations != old.play_animations
            || settings.system_codecs != old.system_codecs;
        let thumbs_changed = settings.use_system_thumbnails != old.use_system_thumbnails;
        self.cache
            .set_budget_mb(settings.cache_mb, self.current.as_deref());
        self.settings = settings;
        if decode_changed {
            self.invalidate_all();
        }
        if thumbs_changed {
            self.strip.clear();
        }
        self.refresh_jobs();
    }
}

// Navigation and what is on screen.
impl Viewer {
    /// Index one step away, honouring wrap-around; `None` at an end without wrap.
    fn step(&self, forward: bool) -> Option<usize> {
        let index = self.folder.index?;
        let len = self.folder.entries.len();
        let target = match (forward, self.settings.wrap_navigation) {
            (true, _) if index + 1 < len => index + 1,
            (true, true) => 0,
            (false, _) if index > 0 => index - 1,
            (false, true) => len.checked_sub(1)?,
            _ => return None,
        };
        (target != index).then_some(target)
    }

    /// Makes `path` the current image: shows what is cached and decodes the rest.
    fn select(&mut self, path: PathBuf) {
        self.current = Some(path);
        self.full_wanted = false;
        self.sync_shown();
        self.refresh_jobs();
    }

    fn clear_current(&mut self, status: LoadStatus) {
        self.current = None;
        self.full_wanted = false;
        self.shown = None;
        self.status = status;
        self.refresh_jobs();
    }

    fn viewport_class(&self) -> Class {
        Class::viewport(self.viewport.0, self.viewport.1)
    }

    fn want_class(&self) -> Class {
        if self.full_wanted {
            Class::Full
        } else {
            self.viewport_class()
        }
    }

    /// The best cached decode of `path`: full resolution if asked for and present, else the viewport one.
    fn lookup_current(&mut self, path: &Path) -> Option<Arc<Decoded>> {
        let want = self.want_class();
        let hit = self.cache.get(path, want);
        if hit.is_some() || !self.full_wanted {
            return hit;
        }
        let fallback = self.viewport_class();
        self.cache.get(path, fallback)
    }

    fn show(&mut self, path: PathBuf, decoded: Arc<Decoded>, placeholder: bool) {
        let rotation = self.rotations.get(&path).copied().unwrap_or_default();
        self.shown = Some(ShownImage {
            key: self.next_key,
            path,
            decoded,
            rotation,
            placeholder,
        });
        self.next_key += 1;
    }

    fn show_placeholder(&mut self, path: &Path) {
        let Some((_, thumb)) = self.strip.get(path) else {
            return;
        };
        let decoded = Arc::new(placeholder_from(&thumb, self.viewport));
        self.show(path.to_path_buf(), decoded, true);
    }

    fn show_placeholder_if_missing(&mut self) {
        let Some(path) = self.current.clone() else {
            return;
        };
        let showing_it = self.shown.as_ref().is_some_and(|s| s.path == path);
        if self.status == LoadStatus::Loading && !showing_it {
            self.show_placeholder(&path);
        }
    }

    /// Shows the cached decode of the current image, else the failure, else a placeholder.
    fn sync_shown(&mut self) {
        self.force_swap = false;
        let Some(path) = self.current.clone() else {
            self.clear_current(LoadStatus::Empty);
            return;
        };
        if let Some(decoded) = self.lookup_current(&path) {
            self.show(path, decoded, false);
            self.status = LoadStatus::Ready;
        } else if let Some(message) = self.failed.get(&path).cloned() {
            self.shown = None;
            self.status = LoadStatus::Failed(message);
        } else {
            self.status = LoadStatus::Loading;
            self.show_placeholder(&path);
        }
    }

    /// Swaps in a newly cached decode of the current image when it is an improvement.
    fn refresh_shown(&mut self) {
        let Some(path) = self.current.clone() else {
            return;
        };
        let Some(decoded) = self.lookup_current(&path) else {
            return;
        };
        if !self.is_improvement(&path, &decoded) {
            return;
        }
        self.show(path, decoded, false);
        self.status = LoadStatus::Ready;
        self.dirty = true;
    }

    fn is_improvement(&mut self, path: &Path, decoded: &Decoded) -> bool {
        if std::mem::take(&mut self.force_swap) {
            return true;
        }
        match &self.shown {
            None => true,
            Some(shown) => {
                shown.path != path
                    || shown.placeholder
                    || pixel_count(decoded) > pixel_count(&shown.decoded)
            }
        }
    }

    fn rotate(&mut self, turn: fn(Rotation) -> Rotation) {
        let Some(path) = self.current.clone() else {
            return;
        };
        let rotation = turn(self.rotation());
        self.set_pending(&path, rotation);
        if let Some(shown) = self.shown.as_mut().filter(|s| s.path == path) {
            shown.rotation = rotation;
        }
    }

    fn set_pending(&mut self, path: &Path, rotation: Rotation) {
        if rotation == Rotation::R0 {
            self.rotations.remove(path);
        } else {
            self.rotations.insert(path.to_path_buf(), rotation);
        }
    }
}

// Decode scheduling.
impl Viewer {
    /// The wanted decodes, most urgent first: current, its full resolution, then the neighbours.
    fn plan(&self) -> Vec<Job> {
        let mut jobs = Vec::new();
        let Some(current) = self.current.as_deref() else {
            return jobs;
        };
        if self.viewport.0 == 0 || self.viewport.1 == 0 {
            return jobs;
        }
        let class = self.viewport_class();
        self.push_job(&mut jobs, current, class);
        if self.full_wanted {
            self.push_job(&mut jobs, current, Class::Full);
        }
        for path in self.neighbour_paths() {
            self.push_job(&mut jobs, path, class);
        }
        jobs
    }

    fn neighbour_paths(&self) -> Vec<&Path> {
        let Some(index) = self.folder.index else {
            return Vec::new();
        };
        let entries = &self.folder.entries;
        let depth = self.settings.prefetch as usize;
        neighbours(index, entries.len(), depth, self.settings.wrap_navigation)
            .into_iter()
            .filter_map(|i| entries.get(i))
            .map(|entry| entry.path.as_path())
            .collect()
    }

    fn push_job(&self, jobs: &mut Vec<Job>, path: &Path, class: Class) {
        if self.failed.contains_key(path) || self.cache.contains(path, class) {
            return;
        }
        jobs.push(Job {
            key: JobKey {
                path: path.to_path_buf(),
                class,
                epoch: self.epoch,
            },
            animate: self.settings.play_animations,
            allow_system: self.settings.system_codecs,
        });
    }

    /// Re-plans the decode queue. Results that already arrived are taken in first, so a
    /// finished decode is not requested again.
    fn refresh_jobs(&mut self) {
        self.drain_decodes();
        let jobs = self.plan();
        self.pool.want(jobs);
    }

    fn drain_decodes(&mut self) {
        while let Some(done) = self.pool.try_recv() {
            self.on_decoded(done);
        }
    }

    fn on_decoded(&mut self, done: Done) {
        if done.key.epoch != self.epoch {
            return;
        }
        let JobKey { path, class, .. } = done.key;
        match done.result {
            Ok(decoded) => self.store(path, class, decoded),
            Err(error) => self.on_failed(&path, class, &error),
        }
    }

    fn store(&mut self, path: PathBuf, class: Class, decoded: Decoded) {
        // A decode that was not scaled holds the whole image whatever box was asked for.
        let class = if decoded.scaled { class } else { Class::Full };
        let pinned = self.current.clone();
        self.cache
            .insert(path, class, Arc::new(decoded), pinned.as_deref());
        self.refresh_shown();
    }

    fn on_failed(&mut self, path: &Path, class: Class, error: &str) {
        log::warn!("cannot decode {}: {error}", path.display());
        if class == Class::Full {
            // The viewport-sized decode keeps being shown.
            return;
        }
        let name = file_name_of(path);
        let message = tr("notice.decode_failed", &[("name", &name), ("error", error)]);
        if self.current.as_deref() == Some(path) {
            self.status = LoadStatus::Failed(message.clone());
            self.shown = None;
            self.dirty = true;
        }
        self.failed.insert(path.to_path_buf(), message);
    }

    /// Cached pixels of `path` are stale (the file was rewritten). The caller re-plans.
    fn invalidate(&mut self, path: &Path) {
        self.cache.invalidate(path);
        self.strip.invalidate(path);
        self.failed.remove(path);
        self.epoch += 1;
        if self.current.as_deref() == Some(path) {
            self.force_swap = true;
        }
    }

    /// Every cached decode is stale (codec settings changed). The caller re-plans.
    fn invalidate_all(&mut self) {
        self.cache.clear();
        self.failed.clear();
        self.epoch += 1;
        self.force_swap = true;
    }

    fn drain_folder(&mut self) {
        while let Some(was_dir) = self.folder.poll() {
            self.dirty = true;
            if !was_dir {
                self.refresh_jobs();
            } else if self.folder.entries.is_empty() {
                self.clear_current(LoadStatus::Empty);
            } else {
                self.go_to(0);
            }
        }
    }
}

// Saving.
impl Viewer {
    fn save_rotations(&mut self, jobs: Vec<(PathBuf, Rotation)>) {
        let jobs: Vec<_> = jobs
            .into_iter()
            .filter(|(path, _)| self.saving.insert(path.clone()))
            .collect();
        if jobs.is_empty() {
            return;
        }
        let quality = self.settings.jpeg_quality;
        edits::spawn_rotations(
            self.edits_tx.clone(),
            Arc::clone(&self.waker),
            jobs,
            quality,
        );
    }

    fn notify(&mut self, text: String, error: bool) {
        self.notices.push_back(Notice { text, error });
        self.dirty = true;
    }

    fn drain_edits(&mut self) {
        while let Ok(edit) = self.edits_rx.try_recv() {
            match edit {
                Edit::Rotations(done) => self.on_rotations(done),
                Edit::Resized {
                    path,
                    target,
                    result,
                } => self.on_resized(&path, target, result),
            }
            self.refresh_jobs();
        }
    }

    fn on_rotations(&mut self, done: Vec<(PathBuf, Rotation, Result<(), SaveError>)>) {
        let mut saved = 0;
        let mut first_error = None;
        for (path, rotation, result) in done {
            self.saving.remove(&path);
            match result {
                Ok(()) => {
                    saved += 1;
                    self.after_rotation_saved(&path, rotation);
                }
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        if let Some(error) = first_error {
            self.notify(save_error_text(&error), true);
        }
        if saved > 0 {
            self.notify(t("notice.rotation_saved").to_owned(), false);
        }
    }

    /// The file now holds `saved`; only turns made since then stay pending.
    fn after_rotation_saved(&mut self, path: &Path, saved: Rotation) {
        let now = self.rotations.get(path).copied().unwrap_or_default();
        self.set_pending(path, residual(now, saved));
        self.invalidate(path);
    }

    fn on_resized(
        &mut self,
        path: &Path,
        target: ResizeTarget,
        result: Result<PathBuf, SaveError>,
    ) {
        let written = match result {
            Ok(written) => written,
            Err(error) => {
                self.notify(save_error_text(&error), true);
                return;
            }
        };
        let name = file_name_of(&written);
        self.notify(tr("notice.resized", &[("name", &name)]), false);
        if target == ResizeTarget::Original {
            // The rotation is part of the written pixels.
            self.rotations.remove(path);
            self.invalidate(path);
        } else {
            let listed = self.current.clone().unwrap_or_else(|| path.to_path_buf());
            self.folder.list(listed, &self.waker);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub text: String,
    pub error: bool,
}
