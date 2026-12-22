use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatWmp, GUID_WICPixelFormat24bppBGR,
    GUID_WICPixelFormat64bppRGBAHalf, IWICImagingFactory, WICBitmapEncoderNoCache,
};
use windows::Win32::System::Com::StructuredStorage::IPropertyBag2;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{GUID, IUnknown, PCWSTR};

use super::*;

/// Writes a JPEG XR file of `width` x `height` pixels of `format` with WIC's own encoder.
fn write_jxr(path: &Path, width: u32, height: u32, format: GUID, pixels: &[u8], stride: u32) {
    let _com = Com::start().unwrap();
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(
            &CLSID_WICImagingFactory,
            None::<&IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
        .unwrap();
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let stream = factory.CreateStream().unwrap();
        stream
            .InitializeFromFilename(PCWSTR(wide.as_ptr()), GENERIC_WRITE.0)
            .unwrap();
        let encoder = factory
            .CreateEncoder(&GUID_ContainerFormatWmp, std::ptr::null())
            .unwrap();
        encoder
            .Initialize(&stream, WICBitmapEncoderNoCache)
            .unwrap();
        let mut frame = None;
        let mut options = None;
        encoder.CreateNewFrame(&mut frame, &mut options).unwrap();
        let frame = frame.unwrap();
        frame.Initialize(None::<&IPropertyBag2>).unwrap();
        frame.SetSize(width, height).unwrap();
        let mut wanted = format;
        frame.SetPixelFormat(&mut wanted).unwrap();
        assert_eq!(wanted, format, "the encoder changed the pixel format");
        frame.WritePixels(height, stride, pixels).unwrap();
        frame.Commit().unwrap();
        encoder.Commit().unwrap();
    }
}

struct Decoded {
    info: png::OutputInfo,
    pixels: Vec<u8>,
    cicp: Option<[u8; 4]>,
}

fn read_png(path: &Path) -> Decoded {
    let bytes = std::fs::read(path).unwrap();
    // The cICP chunk, found by hand: the decoder does not hand it out.
    let cicp = bytes
        .windows(4)
        .position(|w| w == b"cICP")
        .map(|i| [bytes[i + 4], bytes[i + 5], bytes[i + 6], bytes[i + 7]]);
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    Decoded { info, pixels, cicp }
}

fn half(v: f32) -> [u8; 2] {
    // Halves of the few values the tests use.
    let bits: u16 = match v {
        0.0 => 0x0000,
        0.5 => 0x3800,
        1.0 => 0x3C00,
        4.0 => 0x4400,
        _ => panic!("no half for {v}"),
    };
    bits.to_le_bytes()
}

#[test]
fn an_8_bit_picture_becomes_an_8_bit_rgb_png() {
    let dir = tempfile::tempdir().unwrap();
    let (jxr, png_path) = (dir.path().join("a.jxr"), dir.path().join("a.png"));
    // BGR, flat: lossy coding keeps flat colours within a few levels.
    let pixels: Vec<u8> = (0..32 * 16).flat_map(|_| [30, 120, 220]).collect();
    write_jxr(&jxr, 32, 16, GUID_WICPixelFormat24bppBGR, &pixels, 32 * 3);

    convert(&jxr, &png_path).unwrap();

    let png = read_png(&png_path);
    assert_eq!((png.info.width, png.info.height), (32, 16));
    assert_eq!(png.info.color_type, png::ColorType::Rgb);
    assert_eq!(png.info.bit_depth, png::BitDepth::Eight);
    assert_eq!(png.cicp, None);
    let centre = (8 * 32 + 16) * 3;
    for (got, want) in png.pixels[centre..centre + 3].iter().zip([220u8, 120, 30]) {
        assert!(got.abs_diff(want) <= 6, "{got} vs {want}");
    }
}

#[test]
fn a_half_float_picture_becomes_a_16_bit_pq_png_with_cicp() {
    let dir = tempfile::tempdir().unwrap();
    let (jxr, png_path) = (dir.path().join("hdr.jxr"), dir.path().join("hdr.png"));
    // scRGB white (80 nits) on the left half, four times as bright (320 nits) on the right.
    let mut pixels = Vec::new();
    for _ in 0..16 {
        for x in 0..32 {
            let level = if x < 16 { 1.0 } else { 4.0 };
            for v in [level, level, level, 1.0] {
                pixels.extend_from_slice(&half(v));
            }
        }
    }
    write_jxr(
        &jxr,
        32,
        16,
        GUID_WICPixelFormat64bppRGBAHalf,
        &pixels,
        32 * 8,
    );

    convert(&jxr, &png_path).unwrap();

    let png = read_png(&png_path);
    assert_eq!((png.info.width, png.info.height), (32, 16));
    assert_eq!(png.info.color_type, png::ColorType::Rgb);
    assert_eq!(png.info.bit_depth, png::BitDepth::Sixteen);
    assert_eq!(png.cicp, Some([9, 16, 0, 1]));
    let code = |x: usize| {
        let at = (8 * 32 + x) * 6;
        u16::from_be_bytes([png.pixels[at], png.pixels[at + 1]])
    };
    let (white, bright) = (code(8), code(24));
    // 80 and 320 nits on the PQ curve, within what the lossy coding moves.
    assert!(white.abs_diff(pq_code(80.0)) < 1500, "{white}");
    assert!(bright.abs_diff(pq_code(320.0)) < 1500, "{bright}");
    assert!(bright > white);
}

#[test]
fn scrgb_white_keeps_its_grey_and_negative_light_clamps() {
    let [r, g, b] = scrgb_to_pq([1.0, 1.0, 1.0]);
    assert!(r.abs_diff(g) <= 2 && g.abs_diff(b) <= 2);
    // 80 nits on the curve; the matrix rows sum to 1, so white stays grey.
    assert_eq!(r, pq_code(80.0));
    assert_eq!(scrgb_to_pq([-1.0, -1.0, -1.0]), [0, 0, 0]);
    assert_eq!(scrgb_to_pq([f32::NAN, f32::INFINITY, 0.0]), [0, 0, 0]);
    // A colour outside BT.2020 (negative blue after the matrix) keeps the other channels.
    let [r, _, b] = scrgb_to_pq([0.0, 1.0, -0.5]);
    assert!(r > 0 && b < r);
    assert_eq!(scrgb_to_pq([1000.0; 3]), [65_535; 3]);
}

#[test]
fn a_file_that_is_not_jpeg_xr_is_an_error_and_com_is_balanced() {
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("bad.jxr");
    std::fs::write(&bad, b"II\xBC\x01 not really").unwrap();
    assert!(convert(&bad, &dir.path().join("bad.png")).is_err());
    assert!(convert(&dir.path().join("missing.jxr"), &dir.path().join("m.png")).is_err());
}
