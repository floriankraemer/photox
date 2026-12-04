//! Animated GIF, WebP and APNG. A single frame is returned as a still.

use super::{check_pixels, decode_error};
use crate::{DecodeError, Format, Frame, Image, Pixels};
use image::codecs::gif::GifDecoder;
use image::codecs::png::PngDecoder;
use image::codecs::webp::WebPDecoder;
use image::{AnimationDecoder, ImageDecoder};
use std::io::Cursor;
use std::time::Duration;

/// Browsers show frames with a delay of 0 or 10 ms or less at 100 ms.
const MIN_DELAY_MS: u32 = 10;
const DEFAULT_DELAY_MS: u32 = 100;
/// All frames stay in memory; refuse animations that would take more than this.
const MAX_BYTES: usize = 1024 * 1024 * 1024;

/// `Ok(None)` when the file is not animated (the caller decodes it as a still).
pub(super) fn decode(bytes: &[u8], format: Format) -> Result<Option<Pixels>, DecodeError> {
    let cursor = Cursor::new(bytes);
    match format {
        Format::Gif => {
            let decoder = GifDecoder::new(cursor).map_err(decode_error)?;
            collect(decoder.dimensions(), decoder)
        }
        Format::Webp => {
            let decoder = WebPDecoder::new(cursor).map_err(decode_error)?;
            if !decoder.has_animation() {
                return Ok(None);
            }
            collect(decoder.dimensions(), decoder)
        }
        Format::Png => {
            let decoder = PngDecoder::new(cursor).map_err(decode_error)?;
            if !decoder.is_apng().map_err(decode_error)? {
                return Ok(None);
            }
            let dims = decoder.dimensions();
            collect(dims, decoder.apng().map_err(decode_error)?)
        }
        _ => Ok(None),
    }
}

fn collect<'a, D>((w, h): (u32, u32), decoder: D) -> Result<Option<Pixels>, DecodeError>
where
    D: AnimationDecoder<'a>,
{
    check_pixels(w, h)?;
    let mut frames = Vec::new();
    let mut bytes = 0usize;
    for frame in decoder.into_frames() {
        let frame = to_frame(frame.map_err(decode_error)?);
        bytes += frame.image.byte_size();
        if bytes > MAX_BYTES {
            return Err(DecodeError::TooLarge);
        }
        frames.push(frame);
    }
    Ok(into_pixels(frames))
}

fn to_frame(frame: image::Frame) -> Frame {
    let delay = delay_of(frame.delay());
    let buffer = frame.into_buffer();
    let image = Image {
        width: buffer.width(),
        height: buffer.height(),
        rgba: buffer.into_raw(),
    };
    Frame { image, delay }
}

fn delay_of(delay: image::Delay) -> Duration {
    let (numer, denom) = delay.numer_denom_ms();
    let ms = numer.checked_div(denom).unwrap_or(0);
    let ms = if ms <= MIN_DELAY_MS {
        DEFAULT_DELAY_MS
    } else {
        ms
    };
    Duration::from_millis(u64::from(ms))
}

fn into_pixels(mut frames: Vec<Frame>) -> Option<Pixels> {
    match frames.len() {
        0 => None,
        1 => Some(Pixels::Still(frames.remove(0).image)),
        _ => Some(Pixels::Animated(frames)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::gif::GifEncoder;
    use image::{Delay, Rgba, RgbaImage};

    fn gif(frames: u8, delay_ms: u32) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = GifEncoder::new(&mut out);
            for i in 0..frames {
                let img = RgbaImage::from_pixel(6, 4, Rgba([i * 80, 0, 0, 255]));
                let delay = Delay::from_numer_denom_ms(delay_ms, 1);
                encoder
                    .encode_frame(image::Frame::from_parts(img, 0, 0, delay))
                    .unwrap();
            }
        }
        out
    }

    #[test]
    fn gif_frames_and_delays() {
        let pixels = decode(&gif(3, 40), Format::Gif).unwrap().unwrap();
        let Pixels::Animated(frames) = pixels else {
            panic!("expected animation")
        };
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[0].delay, Duration::from_millis(40));
        assert_eq!((frames[1].image.width, frames[1].image.height), (6, 4));
    }

    #[test]
    fn zero_delay_becomes_one_hundred_ms() {
        let pixels = decode(&gif(2, 0), Format::Gif).unwrap().unwrap();
        let Pixels::Animated(frames) = pixels else {
            panic!("expected animation")
        };
        assert!(frames.iter().all(|f| f.delay == Duration::from_millis(100)));
    }

    #[test]
    fn single_frame_is_a_still() {
        let pixels = decode(&gif(1, 50), Format::Gif).unwrap().unwrap();
        assert!(matches!(pixels, Pixels::Still(_)));
    }

    #[test]
    fn non_animated_formats_return_none() {
        assert!(decode(b"", Format::Jpeg).unwrap().is_none());
    }
}
