//! Windows Imaging Component decoding (HEIF, AVIF, JXR and whatever codecs are installed).

use super::fit_box;
use crate::{DecodeError, DecodeRequest, Decoded, Format, Image, Pixels};
use std::path::Path;
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICBitmapFrameDecode, IWICBitmapSource,
    IWICImagingFactory, IWICPalette, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::core::{HSTRING, Interface, PCWSTR, w};

/// WINCODEC_ERR_COMPONENTNOTFOUND and WINCODEC_ERR_UNKNOWNIMAGEFORMAT.
const NO_CODEC: [u32; 2] = [0x8898_2F50, 0x8898_2F07];

/// Initialises COM for the thread on first use and balances it when the thread ends.
struct ComGuard(bool);

impl ComGuard {
    fn new() -> Self {
        // SAFETY: plain COM initialisation of the current thread; balanced in `Drop` when it succeeded.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances the successful CoInitializeEx of this thread.
            unsafe { CoUninitialize() };
        }
    }
}

thread_local! {
    static COM: ComGuard = ComGuard::new();
}

pub(super) fn decode(req: &DecodeRequest<'_>, format: Format) -> Result<Decoded, DecodeError> {
    COM.with(|_| ());
    let factory = factory()?;
    let frame = open_frame(&factory, req.path)?;
    let (w, h) = frame_size(&frame)?;
    let orientation = frame_orientation(&frame);
    let swapped = orientation >= 5;
    let full_size = if swapped { (h, w) } else { (w, h) };
    let (tw, th) = match req.max_size {
        Some(max) => fit_box(w, h, if swapped { (max.1, max.0) } else { max }),
        None => (w, h),
    };
    let source = scaled_source(&factory, &frame, (w, h), (tw, th))?;
    let rgba = copy_rgba(&factory, &source, tw, th)?;
    let mut image = Image {
        width: tw,
        height: th,
        rgba,
    };
    if orientation != 1 {
        image = crate::exif::apply_orientation(image, orientation);
    }
    let scaled = (image.width, image.height) != full_size;
    Ok(Decoded {
        pixels: Pixels::Still(image),
        full_size,
        scaled,
        format,
    })
}

fn com_err(e: windows::core::Error) -> DecodeError {
    if NO_CODEC.contains(&e.code().0.cast_unsigned()) {
        return DecodeError::Unsupported;
    }
    DecodeError::Decode(e.to_string())
}

fn factory() -> Result<IWICImagingFactory, DecodeError> {
    // SAFETY: COM is initialised for this thread by `COM`.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
        .map_err(com_err)
}

fn open_frame(
    factory: &IWICImagingFactory,
    path: &Path,
) -> Result<IWICBitmapFrameDecode, DecodeError> {
    let name = HSTRING::from(path.as_os_str());
    // SAFETY: `name` outlives the call; the decoder and frame are reference counted.
    unsafe {
        let decoder = factory
            .CreateDecoderFromFilename(&name, None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)
            .map_err(com_err)?;
        decoder.GetFrame(0).map_err(com_err)
    }
}

fn frame_size(frame: &IWICBitmapFrameDecode) -> Result<(u32, u32), DecodeError> {
    let (mut w, mut h) = (0u32, 0u32);
    // SAFETY: both out pointers are valid for the call.
    unsafe { frame.GetSize(&mut w, &mut h) }.map_err(com_err)?;
    if w == 0 || h == 0 {
        return Err(DecodeError::Decode("empty image".into()));
    }
    Ok((w, h))
}

/// EXIF orientation from the frame metadata; 1 when absent. HEIF and TIFF keep it at `/ifd`, JPEG-like at `/app1/ifd`.
fn frame_orientation(frame: &IWICBitmapFrameDecode) -> u16 {
    // SAFETY: plain COM call; formats without metadata fail and give 1.
    let Ok(reader) = (unsafe { frame.GetMetadataQueryReader() }) else {
        return 1;
    };
    let value = query_u16(&reader, w!("/app1/ifd/{ushort=274}"))
        .or_else(|| query_u16(&reader, w!("/ifd/{ushort=274}")));
    value.filter(|o| (1..=8).contains(o)).unwrap_or(1)
}

fn query_u16(
    reader: &windows::Win32::Graphics::Imaging::IWICMetadataQueryReader,
    name: PCWSTR,
) -> Option<u16> {
    let mut value = PROPVARIANT::default();
    // SAFETY: `name` is a static wide string and `value` a valid out parameter, cleared on drop.
    unsafe { reader.GetMetadataByName(name, &mut value) }.ok()?;
    u16::try_from(&value).ok()
}

/// The frame, scaled with the Fant filter when the target is smaller.
fn scaled_source(
    factory: &IWICImagingFactory,
    frame: &IWICBitmapFrameDecode,
    from: (u32, u32),
    to: (u32, u32),
) -> Result<IWICBitmapSource, DecodeError> {
    let source: IWICBitmapSource = frame.cast().map_err(com_err)?;
    if from == to {
        return Ok(source);
    }
    // SAFETY: the scaler keeps its own reference to `source`.
    unsafe {
        let scaler = factory.CreateBitmapScaler().map_err(com_err)?;
        scaler
            .Initialize(&source, to.0, to.1, WICBitmapInterpolationModeFant)
            .map_err(com_err)?;
        scaler.cast().map_err(com_err)
    }
}

/// Converts to straight-alpha RGBA and copies the pixels out.
fn copy_rgba(
    factory: &IWICImagingFactory,
    source: &IWICBitmapSource,
    w: u32,
    h: u32,
) -> Result<Vec<u8>, DecodeError> {
    let len = (w as usize)
        .checked_mul(h as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or(DecodeError::TooLarge)?;
    let stride = w.checked_mul(4).ok_or(DecodeError::TooLarge)?;
    let mut rgba = vec![0u8; len];
    // SAFETY: `rgba` holds exactly `h` rows of `stride` bytes; a null rect copies the whole bitmap.
    unsafe {
        let converter = factory.CreateFormatConverter().map_err(com_err)?;
        converter
            .Initialize(
                source,
                &GUID_WICPixelFormat32bppRGBA,
                WICBitmapDitherTypeNone,
                None::<&IWICPalette>,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(com_err)?;
        converter
            .CopyPixels(std::ptr::null(), stride, &mut rgba)
            .map_err(com_err)?;
    }
    Ok(rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wic_decodes_and_scales_a_png() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pic.png");
        image::RgbImage::from_pixel(300, 150, image::Rgb([200, 30, 30]))
            .save(&path)
            .unwrap();
        let req = DecodeRequest {
            path: &path,
            max_size: Some((100, 100)),
            animate: false,
            allow_system: true,
        };
        let d = decode(&req, Format::Png).unwrap();
        assert_eq!(d.full_size, (300, 150));
        assert!(d.scaled);
        let img = d.pixels.first();
        assert_eq!((img.width, img.height), (100, 50));
        assert_eq!(&img.rgba[..3], &[200, 30, 30]);
    }
}
