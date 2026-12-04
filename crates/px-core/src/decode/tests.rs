//! End-to-end tests of decode(): files on disk, format detection, dispatch.

use crate::{DecodeError, DecodeRequest, Format, Pixels, decode};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use std::path::{Path, PathBuf};

fn request(path: &Path, max_size: Option<(u32, u32)>, animate: bool) -> DecodeRequest<'_> {
    DecodeRequest {
        path,
        max_size,
        animate,
        allow_system: false,
    }
}

fn save(dir: &Path, name: &str, img: &DynamicImage, format: ImageFormat) -> PathBuf {
    let path = dir.join(name);
    img.save_with_format(&path, format).unwrap();
    path
}

#[test]
fn every_still_format_round_trips_by_content() {
    let dir = tempfile::tempdir().unwrap();
    let rgba = DynamicImage::ImageRgba8(RgbaImage::from_pixel(7, 5, Rgba([10, 20, 30, 255])));
    let cases = [
        ("a.png", ImageFormat::Png, Format::Png),
        ("a.bmp", ImageFormat::Bmp, Format::Bmp),
        ("a.tif", ImageFormat::Tiff, Format::Tiff),
        ("a.tga", ImageFormat::Tga, Format::Tga),
        ("a.qoi", ImageFormat::Qoi, Format::Qoi),
        ("a.gif", ImageFormat::Gif, Format::Gif),
        ("a.webp", ImageFormat::WebP, Format::Webp),
        ("a.ico", ImageFormat::Ico, Format::Ico),
        ("misnamed.dat", ImageFormat::Png, Format::Png),
    ];
    for (name, image_format, format) in cases {
        let path = save(dir.path(), name, &rgba, image_format);
        let d = decode(&request(&path, None, false)).unwrap();
        assert_eq!(d.format, format, "{name}");
        assert_eq!(d.full_size, (7, 5), "{name}");
    }
}

#[test]
fn jpeg_is_decoded_scaled_for_a_small_box() {
    let dir = tempfile::tempdir().unwrap();
    let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(800, 400, Rgb([50, 60, 70])));
    let path = save(dir.path(), "p.jpg", &img, ImageFormat::Jpeg);
    let d = decode(&request(&path, Some((100, 100)), false)).unwrap();
    assert!(d.scaled);
    assert_eq!(d.full_size, (800, 400));
    assert!(d.pixels.first().width < 800);
    let full = decode(&request(&path, None, false)).unwrap();
    assert!(!full.scaled);
    assert_eq!(full.pixels.first().width, 800);
}

#[test]
fn animated_gif_only_when_requested() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("anim.gif");
    let mut file = std::fs::File::create(&path).unwrap();
    let mut encoder = image::codecs::gif::GifEncoder::new(&mut file);
    for i in 0..3u8 {
        let img = RgbaImage::from_pixel(4, 4, Rgba([i * 90, 0, 0, 255]));
        encoder.encode_frame(image::Frame::new(img)).unwrap();
    }
    drop(encoder);
    let animated = decode(&request(&path, None, true)).unwrap();
    assert!(matches!(animated.pixels, Pixels::Animated(ref f) if f.len() == 3));
    let still = decode(&request(&path, None, false)).unwrap();
    assert!(matches!(still.pixels, Pixels::Still(_)));
}

#[test]
fn svg_is_rendered() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("i.svg");
    std::fs::write(
        &path,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="#00f"/></svg>"##,
    )
    .unwrap();
    let d = decode(&request(&path, Some((40, 40)), false)).unwrap();
    assert_eq!(d.format, Format::Svg);
    assert_eq!((d.pixels.first().width, d.pixels.first().height), (40, 20));
}

#[test]
fn system_formats_need_permission() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.heic");
    let mut head = vec![0, 0, 0, 24];
    head.extend_from_slice(b"ftypheic");
    head.extend_from_slice(&[0; 16]);
    std::fs::write(&path, head).unwrap();
    assert!(matches!(
        decode(&request(&path, None, false)),
        Err(DecodeError::Unsupported)
    ));
}

#[test]
fn missing_unknown_and_corrupt_files_error() {
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        decode(&request(&dir.path().join("none.png"), None, false)),
        Err(DecodeError::Io(_))
    ));
    let text = dir.path().join("n.txt");
    std::fs::write(&text, "hello").unwrap();
    assert!(matches!(
        decode(&request(&text, None, false)),
        Err(DecodeError::Unsupported)
    ));
    let corrupt = dir.path().join("c.png");
    std::fs::write(&corrupt, b"\x89PNG\r\n\x1a\nbroken").unwrap();
    assert!(matches!(
        decode(&request(&corrupt, None, false)),
        Err(DecodeError::Decode(_))
    ));
}

#[test]
fn pixel_limit_is_enforced() {
    assert!(matches!(
        super::check_pixels(20_000, 20_000),
        Err(DecodeError::TooLarge)
    ));
    assert!(super::check_pixels(10_000, 10_000).is_ok());
}

#[test]
fn fit_within_never_enlarges() {
    assert_eq!(super::fit_within(400, 200, 100, 100), (100, 50));
    assert_eq!(super::fit_within(40, 20, 100, 100), (40, 20));
    assert_eq!(super::fit_within(10_000, 1, 100, 100), (100, 1));
}
