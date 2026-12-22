//! JPEG XR to PNG through the Windows imaging component (WIC), the only reader of the format
//! that Lanterna ships.
//!
//! Integer pictures become an 8 or 16 bit sRGB PNG. The float and fixed point ones are scRGB (the
//! HDR screenshots of Windows and the Xbox: linear, 1.0 is 80 nits, values above 1 are brighter
//! than white): they become a 16 bit BT.2020 PQ PNG with a `cICP` chunk, which is what an HDR
//! picture is for the rest of the player.

#![allow(unsafe_code)]

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use rayon::prelude::*;
use windows::Win32::Foundation::{GENERIC_READ, RPC_E_CHANGED_MODE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat24bppRGB, GUID_WICPixelFormat32bppRGBA,
    GUID_WICPixelFormat32bppRGBA1010102, GUID_WICPixelFormat48bppRGB, GUID_WICPixelFormat64bppRGBA,
    GUID_WICPixelFormat128bppRGBAFloat, IWICBitmapFrameDecode, IWICFormatConverter,
    IWICImagingFactory, IWICPalette, IWICPixelFormatInfo, IWICPixelFormatInfo2,
    WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
    WICPixelFormatNumericRepresentationFixed, WICPixelFormatNumericRepresentationFloat, WICRect,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::core::{GUID, IUnknown, Interface, PCWSTR};

use crate::error::{CoreError, Result};

use super::png_out::{ColorProfile, PngSpec, PngWriter};
use super::{MAX_SOURCE_BYTES, check_dimensions, check_file_size};

/// Bytes copied from WIC at once: a band of rows, not the picture.
const BAND_BYTES: u64 = 16 * 1024 * 1024;
/// scRGB 1.0 in nits.
const SCRGB_WHITE_NITS: f32 = 80.0;
/// `cICP` of BT.2020 primaries, PQ transfer, identity matrix, full range.
const CICP_BT2020_PQ: [u8; 4] = [9, 16, 0, 1];

const PQ_M1: f64 = 0.159_301_757_812_5;
const PQ_M2: f64 = 78.843_75;
const PQ_C1: f64 = 0.835_937_5;
const PQ_C2: f64 = 18.851_562_5;
const PQ_C3: f64 = 18.687_5;

fn wic_error(e: windows::core::Error) -> CoreError {
    CoreError::Io(format!("JPEG XR: {e}"))
}

/// COM on the calling thread for as long as the value lives. A thread that already runs COM in
/// another mode keeps it, and is left as it was.
struct Com {
    started: bool,
}

impl Com {
    fn start() -> Result<Self> {
        // SAFETY: plain initialisation of the calling thread, undone in `drop` when it succeeded.
        let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if result.is_ok() {
            Ok(Self { started: true })
        } else if result == RPC_E_CHANGED_MODE {
            Ok(Self { started: false })
        } else {
            Err(CoreError::Io(format!("COM could not start: {result:?}")))
        }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.started {
            // SAFETY: balances the successful `CoInitializeEx` of `start` on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

pub(super) fn convert(source: &Path, out: &Path) -> Result<()> {
    check_file_size(source, MAX_SOURCE_BYTES)?;
    // Declared first, so it is dropped after every WIC object `decode` made.
    let _com = Com::start()?;
    // SAFETY: WIC calls on interfaces created and used on this thread only.
    unsafe { decode(source, out) }
}

/// How a picture is written out.
enum Plan {
    /// 8 or 16 bits a channel in sRGB.
    Integer { deep: bool, alpha: bool },
    /// scRGB, written as PQ.
    Hdr,
}

unsafe fn decode(source: &Path, out: &Path) -> Result<()> {
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(
            &CLSID_WICImagingFactory,
            None::<&IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
        .map_err(wic_error)?;
        let wide: Vec<u16> = source
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let decoder = factory
            .CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .map_err(wic_error)?;
        // Only the first frame: a JPEG XR file with more holds the same picture in other sizes.
        let frame = decoder.GetFrame(0).map_err(wic_error)?;
        let (mut width, mut height) = (0u32, 0u32);
        frame.GetSize(&mut width, &mut height).map_err(wic_error)?;
        check_dimensions(width, height)?;

        let converter = factory.CreateFormatConverter().map_err(wic_error)?;
        match plan(&factory, &frame)? {
            Plan::Hdr => {
                start(&converter, &frame, &GUID_WICPixelFormat128bppRGBAFloat)?;
                write_hdr(&converter, width, height, out)
            }
            Plan::Integer { deep, alpha } => {
                let (target, channels) = match (deep, alpha) {
                    (false, false) => (GUID_WICPixelFormat24bppRGB, 3),
                    (false, true) => (GUID_WICPixelFormat32bppRGBA, 4),
                    (true, false) => (GUID_WICPixelFormat48bppRGB, 3),
                    (true, true) => (GUID_WICPixelFormat64bppRGBA, 4),
                };
                start(&converter, &frame, &target)?;
                write_integer(&converter, width, height, deep, channels, out)
            }
        }
    }
}

unsafe fn plan(factory: &IWICImagingFactory, frame: &IWICBitmapFrameDecode) -> Result<Plan> {
    unsafe {
        let native = frame.GetPixelFormat().map_err(wic_error)?;
        let info: IWICPixelFormatInfo = factory
            .CreateComponentInfo(&native)
            .and_then(|c| c.cast())
            .map_err(wic_error)?;
        let more = info.cast::<IWICPixelFormatInfo2>().ok();
        let numeric = more
            .as_ref()
            .and_then(|i| i.GetNumericRepresentation().ok());
        if numeric == Some(WICPixelFormatNumericRepresentationFloat)
            || numeric == Some(WICPixelFormatNumericRepresentationFixed)
        {
            return Ok(Plan::Hdr);
        }
        let bits = info.GetBitsPerPixel().map_err(wic_error)?;
        let channels = info.GetChannelCount().map_err(wic_error)?.max(1);
        // 32 bits of 3 channels are padding, not 10 bit channels; the 10 bit format is the exception.
        let ten_bit = native == GUID_WICPixelFormat32bppRGBA1010102;
        let alpha = more
            .and_then(|i| i.SupportsTransparency().ok())
            .is_some_and(|b| b.as_bool());
        Ok(Plan::Integer {
            deep: bits / channels >= 16 || ten_bit,
            alpha,
        })
    }
}

unsafe fn start(
    converter: &IWICFormatConverter,
    frame: &IWICBitmapFrameDecode,
    target: &GUID,
) -> Result<()> {
    unsafe {
        converter
            .Initialize(
                frame,
                target,
                WICBitmapDitherTypeNone,
                None::<&IWICPalette>,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(wic_error)
    }
}

/// The rows of one band for pictures `row_bytes` wide.
fn band_rows(row_bytes: u64) -> u32 {
    (BAND_BYTES / row_bytes.max(1)).clamp(1, u64::from(u32::MAX)) as u32
}

/// A zeroed buffer of `len` bytes; too big a picture is an error, not an abort.
fn buffer(len: u64) -> Result<Vec<u8>> {
    let len = usize::try_from(len).map_err(|_| CoreError::Io("image is too large".into()))?;
    let mut v = Vec::new();
    v.try_reserve_exact(len)
        .map_err(|_| CoreError::Io("not enough memory for the image".into()))?;
    v.resize(len, 0);
    Ok(v)
}

unsafe fn copy_rows(
    converter: &IWICFormatConverter,
    width: u32,
    y: u32,
    rows: u32,
    stride: u32,
    into: &mut [u8],
) -> Result<()> {
    let rect = WICRect {
        X: 0,
        Y: y as i32,
        Width: width as i32,
        Height: rows as i32,
    };
    unsafe { converter.CopyPixels(&rect, stride, into).map_err(wic_error) }
}

unsafe fn write_integer(
    converter: &IWICFormatConverter,
    width: u32,
    height: u32,
    deep: bool,
    channels: u32,
    out: &Path,
) -> Result<()> {
    let pixel_bytes = u64::from(channels) * if deep { 2 } else { 1 };
    let stride = u64::from(width) * pixel_bytes;
    let mut pixels = buffer(stride * u64::from(height))?;
    let rows_per_band = band_rows(stride);
    let mut y = 0;
    while y < height {
        let rows = rows_per_band.min(height - y);
        let from = (u64::from(y) * stride) as usize;
        let to = from + (u64::from(rows) * stride) as usize;
        let band = &mut pixels[from..to];
        unsafe { copy_rows(converter, width, y, rows, stride as u32, band)? };
        if deep {
            // WIC gives little-endian 16 bit values, PNG wants big-endian.
            band.as_chunks_mut::<2>()
                .0
                .iter_mut()
                .for_each(|v| v.swap(0, 1));
        }
        y += rows;
    }
    let mut writer = PngWriter::create(
        out,
        PngSpec {
            width,
            height,
            color: if channels == 4 {
                png::ColorType::Rgba
            } else {
                png::ColorType::Rgb
            },
            depth: if deep {
                png::BitDepth::Sixteen
            } else {
                png::BitDepth::Eight
            },
            profile: ColorProfile::None,
            exif: None,
            animation: None,
        },
    )?;
    writer.write_frame(&pixels, None)?;
    writer.finish()
}

unsafe fn write_hdr(
    converter: &IWICFormatConverter,
    width: u32,
    height: u32,
    out: &Path,
) -> Result<()> {
    const FLOAT_PIXEL: u64 = 16;
    const OUT_PIXEL: u64 = 6;
    let in_stride = u64::from(width) * FLOAT_PIXEL;
    let out_stride = u64::from(width) * OUT_PIXEL;
    let mut pixels = buffer(out_stride * u64::from(height))?;
    let rows_per_band = band_rows(in_stride);
    let mut band = buffer(in_stride * u64::from(rows_per_band.min(height)))?;
    let mut y = 0;
    while y < height {
        let rows = rows_per_band.min(height - y);
        let read = &mut band[..(u64::from(rows) * in_stride) as usize];
        unsafe { copy_rows(converter, width, y, rows, in_stride as u32, read)? };
        let from = (u64::from(y) * out_stride) as usize;
        let into = &mut pixels[from..from + (u64::from(rows) * out_stride) as usize];
        into.par_chunks_exact_mut(OUT_PIXEL as usize)
            .zip(read.par_chunks_exact(FLOAT_PIXEL as usize))
            .for_each(|(dst, src)| {
                let value =
                    |i: usize| f32::from_le_bytes([src[i], src[i + 1], src[i + 2], src[i + 3]]);
                let rgb = scrgb_to_pq([value(0), value(4), value(8)]);
                for (channel, v) in rgb.into_iter().enumerate() {
                    dst[channel * 2..channel * 2 + 2].copy_from_slice(&v.to_be_bytes());
                }
            });
        y += rows;
    }
    let mut writer = PngWriter::create(
        out,
        PngSpec {
            width,
            height,
            color: png::ColorType::Rgb,
            depth: png::BitDepth::Sixteen,
            profile: ColorProfile::Cicp(CICP_BT2020_PQ),
            exif: None,
            animation: None,
        },
    )?;
    writer.write_frame(&pixels, None)?;
    writer.finish()
}

/// Linear scRGB (sRGB primaries, 1.0 = 80 nits) to BT.2020 PQ as 16 bit codes: the matrix first,
/// negative results clamped (colours outside the BT.2020 gamut), then the nits, then the curve.
fn scrgb_to_pq([r, g, b]: [f32; 3]) -> [u16; 3] {
    // Linear sRGB to linear BT.2020 (both D65).
    const M: [[f32; 3]; 3] = [
        [0.627_404, 0.329_283, 0.043_313],
        [0.069_097, 0.919_540, 0.011_362],
        [0.016_391, 0.088_013, 0.895_595],
    ];
    let clean = |v: f32| if v.is_finite() { v } else { 0.0 };
    let (r, g, b) = (clean(r), clean(g), clean(b));
    M.map(|row| {
        let linear = (row[0] * r + row[1] * g + row[2] * b).max(0.0);
        pq_code(linear * SCRGB_WHITE_NITS)
    })
}

/// The PQ curve (SMPTE ST 2084) of `nits`, 10 000 being the top, as a 16 bit code.
fn pq_code(nits: f32) -> u16 {
    let y = (f64::from(nits) / 10_000.0).clamp(0.0, 1.0);
    let p = y.powf(PQ_M1);
    let encoded = ((PQ_C1 + PQ_C2 * p) / (1.0 + PQ_C3 * p)).powf(PQ_M2);
    (encoded * 65_535.0).round() as u16
}

#[cfg(test)]
mod tests;
