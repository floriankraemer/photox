use super::*;
use crate::folder::natural_cmp;
use std::time::{Duration, Instant};

fn png(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    image::RgbImage::from_pixel(8, 6, image::Rgb([200, 10, 10]))
        .save(&path)
        .unwrap();
    path
}

fn viewer() -> Viewer {
    let mut viewer = Viewer::new(Settings::default(), Arc::new(|| {}));
    viewer.set_viewport(800, 600);
    viewer
}

/// Polls until `done` holds; fails after a timeout.
fn until(viewer: &mut Viewer, what: &str, done: impl Fn(&Viewer) -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        viewer.poll();
        if done(viewer) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("timed out waiting for {what}");
}

fn shown_name(viewer: &Viewer) -> Option<String> {
    let shown = viewer.shown().filter(|s| !s.placeholder)?;
    Some(file_name_of(&shown.path))
}

fn ready_on(viewer: &mut Viewer, name: &str) {
    until(viewer, name, |v| {
        v.status() == LoadStatus::Ready && shown_name(v).as_deref() == Some(name)
    });
}

/// A folder with a1, a2 and a10 (natural order), a text file and a subfolder.
fn folder() -> (tempfile::TempDir, [PathBuf; 3]) {
    let dir = tempfile::tempdir().unwrap();
    let paths = ["a10.png", "a2.png", "a1.png"].map(|n| png(dir.path(), n));
    std::fs::write(dir.path().join("notes.txt"), b"x").unwrap();
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    let [a10, a2, a1] = paths;
    (dir, [a1, a2, a10])
}

fn wrapping(viewer: &mut Viewer) {
    let settings = Settings {
        wrap_navigation: true,
        ..viewer.settings().clone()
    };
    viewer.set_settings(settings);
}

#[test]
fn opening_a_file_shows_it_and_lists_its_folder() {
    let (_dir, [_, a2, _]) = folder();
    let mut v = viewer();
    assert_eq!(v.status(), LoadStatus::Empty);
    v.open(&a2);
    ready_on(&mut v, "a2.png");
    until(&mut v, "the listing", |v| v.entries().len() == 3);
    let names: Vec<_> = v.entries().iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["a1.png", "a2.png", "a10.png"]);
    assert!(names.windows(2).all(|w| natural_cmp(w[0], w[1]).is_lt()));
    assert_eq!(v.index(), Some(1));
    assert_eq!(v.current_size(), Some((8, 6)));
}

#[test]
fn next_prev_stop_at_the_ends_and_wrap_when_asked() {
    let (_dir, [a1, ..]) = folder();
    let mut v = viewer();
    v.open(&a1);
    until(&mut v, "the listing", |v| v.index() == Some(0));
    v.prev();
    assert_eq!(v.index(), Some(0));
    v.next();
    assert_eq!(v.index(), Some(1));
    ready_on(&mut v, "a2.png");
    v.next();
    ready_on(&mut v, "a10.png");
    v.next();
    assert_eq!(v.index(), Some(2));
    wrapping(&mut v);
    v.next();
    assert_eq!(v.index(), Some(0));
    ready_on(&mut v, "a1.png");
    v.prev();
    assert_eq!(v.index(), Some(2));
    ready_on(&mut v, "a10.png");
    v.first();
    assert_eq!(v.index(), Some(0));
    v.last();
    assert_eq!(v.index(), Some(2));
}

#[test]
fn opening_a_folder_opens_its_first_image() {
    let (dir, _) = folder();
    let mut v = viewer();
    v.open(dir.path());
    ready_on(&mut v, "a1.png");
    assert_eq!(v.index(), Some(0));
}

#[test]
fn neighbours_are_decoded_ahead() {
    let (_dir, [a1, a2, a10]) = folder();
    let mut v = viewer();
    v.open(&a1);
    let class = Class::viewport(800, 600);
    until(&mut v, "prefetch", |v| {
        v.cache.contains(&a2, class) && v.cache.contains(&a10, class)
    });
}

#[test]
fn a_broken_file_fails_without_stopping_navigation() {
    let (dir, [a1, ..]) = folder();
    std::fs::write(dir.path().join("a0.png"), b"not an image").unwrap();
    let mut v = viewer();
    v.open(&dir.path().join("a0.png"));
    until(&mut v, "the failure", |v| {
        matches!(v.status(), LoadStatus::Failed(_))
    });
    assert!(v.shown().is_none());
    v.open(&a1);
    ready_on(&mut v, "a1.png");
}

#[test]
fn rotations_stay_pending_per_image() {
    let (_dir, [a1, ..]) = folder();
    let mut v = viewer();
    v.open(&a1);
    ready_on(&mut v, "a1.png");
    assert_eq!(v.unsaved_rotations(), 0);
    v.rotate_cw();
    assert_eq!(v.rotation(), Rotation::R90);
    assert_eq!(v.unsaved_rotations(), 1);
    assert_eq!(v.shown().unwrap().rotation, Rotation::R90);
    assert_eq!(v.current_size(), Some((6, 8)));
    v.rotate_cw();
    v.rotate_cw();
    v.rotate_cw();
    assert_eq!(v.rotation(), Rotation::R0);
    assert_eq!(v.unsaved_rotations(), 0);
    v.rotate_ccw();
    assert_eq!(v.rotation(), Rotation::R270);
}

#[test]
fn saving_a_rotation_clears_it_and_shows_the_rotated_file() {
    let (_dir, [a1, ..]) = folder();
    let mut v = viewer();
    v.open(&a1);
    ready_on(&mut v, "a1.png");
    v.rotate_cw();
    v.save_rotation();
    until(&mut v, "the saved rotation", |v| {
        v.unsaved_rotations() == 0 && v.current_size() == Some((6, 8))
    });
    let notice = v.take_notice().expect("a notice");
    assert!(!notice.error, "{notice:?}");
    assert_eq!(notice.text, t("notice.rotation_saved"));
    assert_eq!(v.shown().unwrap().rotation, Rotation::R0);
}

#[test]
fn an_unsupported_extension_is_not_shown_as_an_image() {
    let (dir, _) = folder();
    let mut v = viewer();
    v.open(&dir.path().join("sub"));
    until(&mut v, "an empty folder", |v| {
        v.status() == LoadStatus::Empty
    });
    assert!(v.entries().is_empty());
}

#[test]
fn settings_are_clamped_when_applied() {
    let mut v = viewer();
    let settings = Settings {
        prefetch: 1000,
        cache_mb: 0,
        ..Settings::default()
    };
    v.set_settings(settings);
    assert_eq!(v.settings().prefetch, crate::settings::MAX_PREFETCH);
    assert_eq!(v.settings().cache_mb, crate::settings::MIN_CACHE_MB);
}
