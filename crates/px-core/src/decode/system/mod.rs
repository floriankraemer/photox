//! OS codecs: WIC on Windows, ImageIO on macOS. Everything else reports `Unsupported`.

use crate::{DecodeError, DecodeRequest, Decoded, Format};

#[cfg(target_os = "macos")]
mod macos_imageio;
#[cfg(windows)]
mod windows_wic;

/// Decodes through the operating system's codecs.
pub(crate) fn decode_system(
    req: &DecodeRequest<'_>,
    format: Format,
) -> Result<Decoded, DecodeError> {
    #[cfg(windows)]
    {
        windows_wic::decode(req, format)
    }
    #[cfg(target_os = "macos")]
    {
        macos_imageio::decode(req, format)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (req, format);
        Err(DecodeError::Unsupported)
    }
}

/// Largest size with the aspect of `(w, h)` that fits `max`; the original size when it already fits.
#[cfg(any(windows, test))]
pub(super) fn fit_box(w: u32, h: u32, max: (u32, u32)) -> (u32, u32) {
    let scale = (f64::from(max.0.max(1)) / f64::from(w.max(1)))
        .min(f64::from(max.1.max(1)) / f64::from(h.max(1)));
    if scale >= 1.0 {
        return (w, h);
    }
    let fit = |v: u32| ((f64::from(v) * scale).round() as u32).max(1);
    (fit(w), fit(h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_box_keeps_aspect_and_never_upscales() {
        assert_eq!(fit_box(4000, 3000, (1000, 1000)), (1000, 750));
        assert_eq!(fit_box(3000, 4000, (1000, 1000)), (750, 1000));
        assert_eq!(fit_box(100, 50, (1000, 1000)), (100, 50));
        assert_eq!(fit_box(10000, 1, (100, 100)), (100, 1));
    }
}
