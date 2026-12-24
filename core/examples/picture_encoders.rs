//! Compares the picture encoders a batch conversion could use: time on one thread, size at the same
//! measured quality, transparency and odd sizes.
//!
//! ```text
//! cargo run --release -p lanterna-core --example picture_encoders -- [options]
//!   --long          the 12 megapixel set, every picture and quality level (tens of minutes)
//!   --runs N        timed runs per candidate (default 5, one for AVIF without `--long`); the median
//!                   and the spread are shown
//!   --only LIST     of jpg,webp,avif,png
//!   --dir FOLDER    adds the JPEG and PNG files of a folder (repeatable)
//! ```
//!
//! libjpeg-turbo needs cmake and, for its SIMD code, nasm, so it is compared only with
//! `--features picture-trial-turbojpeg`. AVIF files are decoded by the `ffmpeg` of `LANTERNA_FFMPEG`,
//! else the one in `vendor/libmpv`, else the one on the path.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

type Bytes = Vec<u8>;
/// A named encode of one picture, ready to be timed.
type Candidate<'a> = (String, Box<dyn Fn() -> Bytes + 'a>);

/// An 8 bit picture, three or four channels.
#[derive(Clone)]
struct Raster {
    width: usize,
    height: usize,
    channels: usize,
    data: Vec<u8>,
}

impl Raster {
    fn megapixels(&self) -> f64 {
        (self.width * self.height) as f64 / 1e6
    }

    /// The colours laid over a gray level, three channels.
    fn over(&self, back: u8) -> Raster {
        if self.channels == 3 {
            return self.clone();
        }
        let mut data = Vec::with_capacity(self.width * self.height * 3);
        for p in self.data.as_chunks::<4>().0 {
            let a = u32::from(p[3]);
            data.extend(
                p[..3]
                    .iter()
                    .map(|&c| ((u32::from(c) * a + u32::from(back) * (255 - a) + 127) / 255) as u8),
            );
        }
        Raster {
            channels: 3,
            data,
            ..*self
        }
    }
}

struct Picture {
    name: String,
    pixels: Raster,
    /// The 16 bit samples of a deep picture, as PNG stores them.
    deep: Option<Vec<u8>>,
}

// ---------------------------------------------------------------- measures

/// The luma and the two chroma planes, BT.601 full range.
fn planes(r: &Raster) -> [Vec<f32>; 3] {
    let n = r.width * r.height;
    let mut out = [vec![0.0; n], vec![0.0; n], vec![0.0; n]];
    for (i, p) in r.data.chunks_exact(r.channels).enumerate() {
        let (r, g, b) = (f32::from(p[0]), f32::from(p[1]), f32::from(p[2]));
        out[0][i] = 0.299 * r + 0.587 * g + 0.114 * b;
        out[1][i] = 128.0 - 0.168_736 * r - 0.331_264 * g + 0.5 * b;
        out[2][i] = 128.0 + 0.5 * r - 0.418_688 * g - 0.081_312 * b;
    }
    out
}

/// Mean SSIM of one plane over 8×8 windows placed every 4 samples.
fn ssim_plane(a: &[f32], b: &[f32], width: usize, height: usize) -> f64 {
    const C1: f64 = (0.01 * 255.0) * (0.01 * 255.0);
    const C2: f64 = (0.03 * 255.0) * (0.03 * 255.0);
    let (w, h) = (8.min(width), 8.min(height));
    let count = (w * h) as f64;
    let (mut total, mut windows) = (0.0, 0u64);
    for y in (0..=height - h).step_by(4) {
        for x in (0..=width - w).step_by(4) {
            let (mut sa, mut sb, mut saa, mut sbb, mut sab) = (0f32, 0f32, 0f32, 0f32, 0f32);
            for row in y..y + h {
                let start = row * width + x;
                for (&p, &q) in a[start..start + w].iter().zip(&b[start..start + w]) {
                    sa += p;
                    sb += q;
                    saa += p * p;
                    sbb += q * q;
                    sab += p * q;
                }
            }
            let (ma, mb) = (f64::from(sa) / count, f64::from(sb) / count);
            let va = f64::from(saa) / count - ma * ma;
            let vb = f64::from(sbb) / count - mb * mb;
            let cov = f64::from(sab) / count - ma * mb;
            total += ((2.0 * ma * mb + C1) * (2.0 * cov + C2))
                / ((ma * ma + mb * mb + C1) * (va + vb + C2));
            windows += 1;
        }
    }
    total / windows as f64
}

/// SSIM of the colours, luma weighted six times each chroma plane, so that lost colour resolution
/// counts.
struct Reference {
    planes: [Vec<f32>; 3],
    width: usize,
    height: usize,
}

impl Reference {
    fn new(r: &Raster) -> Self {
        Self {
            planes: planes(r),
            width: r.width,
            height: r.height,
        }
    }

    fn ssim(&self, decoded: &Raster) -> f64 {
        assert_eq!(
            (decoded.width, decoded.height),
            (self.width, self.height),
            "the decoded picture changed size"
        );
        let other = planes(decoded);
        let each: Vec<f64> = (0..3)
            .map(|i| ssim_plane(&self.planes[i], &other[i], self.width, self.height))
            .collect();
        (6.0 * each[0] + each[1] + each[2]) / 8.0
    }
}

/// The largest difference of the alpha channel.
fn alpha_error(a: &Raster, b: &Raster) -> u8 {
    a.data
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.data.as_chunks::<4>().0)
        .map(|(p, q)| p[3].abs_diff(q[3]))
        .max()
        .unwrap_or(0)
}

/// The size a candidate needs to reach `target`: the lowest quality that reaches it, with the size
/// read between that quality and the one below. Returns `(quality, bytes, reached)`.
fn size_at_quality(target: f64, mut measure: impl FnMut(u8) -> (usize, f64)) -> (u8, f64, bool) {
    let (mut low, mut high) = (1u8, 100u8);
    let top = measure(100);
    if top.1 < target {
        return (100, top.0 as f64, false);
    }
    let mut at_high = top;
    let mut below: Option<(usize, f64)> = None;
    while low < high {
        let mid = low + (high - low) / 2;
        let found = measure(mid);
        if found.1 >= target {
            high = mid;
            at_high = found;
        } else {
            low = mid + 1;
            below = Some(found);
        }
    }
    let size = match below {
        Some((size, ssim)) if at_high.1 > ssim => {
            let t = (target - ssim) / (at_high.1 - ssim);
            (size as f64) + t * (at_high.0 as f64 - size as f64)
        }
        _ => at_high.0 as f64,
    };
    (high, size, true)
}

#[derive(Clone, Copy)]
struct Timing {
    median: Duration,
    min: Duration,
    max: Duration,
}

fn timing(mut runs: Vec<Duration>) -> Timing {
    runs.sort();
    Timing {
        median: runs[runs.len() / 2],
        min: runs[0],
        max: runs[runs.len() - 1],
    }
}

impl std::fmt::Display for Timing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        write!(
            f,
            "{:8.0} ms ({:.0}–{:.0})",
            ms(self.median),
            ms(self.min),
            ms(self.max)
        )
    }
}

/// Times every candidate `runs` times, one after the other in each round, so that a busy moment of
/// the computer falls on all of them. Returns the timing and the bytes of each.
fn race(runs: usize, candidates: &[Candidate]) -> Vec<(Timing, Bytes)> {
    let mut times = vec![Vec::new(); candidates.len()];
    let mut outputs = vec![Vec::new(); candidates.len()];
    for round in 0..runs {
        for turn in 0..candidates.len() {
            let i = (turn + round) % candidates.len();
            let start = Instant::now();
            outputs[i] = std::hint::black_box((candidates[i].1)());
            times[i].push(start.elapsed());
        }
    }
    times.into_iter().map(timing).zip(outputs).collect()
}

// ---------------------------------------------------------------- encoders and decoders

fn jpeg_image(p: &Raster, quality: u8) -> Bytes {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
        .encode(
            &p.data,
            p.width as u32,
            p.height as u32,
            image::ExtendedColorType::Rgb8,
        )
        .expect("image JPEG");
    out
}

fn jpeg_encoder_crate(p: &Raster, quality: u8, full_colour: bool, optimized: bool) -> Bytes {
    use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
    let mut out = Vec::new();
    let mut encoder = Encoder::new(&mut out, quality);
    encoder.set_sampling_factor(if full_colour {
        SamplingFactor::F_1_1
    } else {
        SamplingFactor::F_2_2
    });
    encoder.set_optimized_huffman_tables(optimized);
    encoder
        .encode(&p.data, p.width as u16, p.height as u16, ColorType::Rgb)
        .expect("jpeg-encoder");
    out
}

#[cfg(feature = "picture-trial-turbojpeg")]
fn jpeg_turbo(p: &Raster, quality: u8, full_colour: bool) -> Bytes {
    let mut compressor = turbojpeg::Compressor::new().expect("libjpeg-turbo");
    compressor.set_quality(i32::from(quality)).expect("quality");
    compressor
        .set_subsamp(if full_colour {
            turbojpeg::Subsamp::None
        } else {
            turbojpeg::Subsamp::Sub2x2
        })
        .expect("subsampling");
    compressor
        .compress_to_vec(turbojpeg::Image {
            pixels: p.data.as_slice(),
            width: p.width,
            pitch: p.width * 3,
            height: p.height,
            format: turbojpeg::PixelFormat::RGB,
        })
        .expect("libjpeg-turbo")
}

fn decode_jpeg(bytes: &[u8]) -> Raster {
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg)
        .expect("decode JPEG")
        .into_rgb8();
    Raster {
        width: image.width() as usize,
        height: image.height() as usize,
        channels: 3,
        data: image.into_raw(),
    }
}

/// libwebp with one thread. `method` is its effort, 0 to 6.
fn webp(p: &Raster, quality: u8, method: i32) -> Bytes {
    use libwebp_sys as w;
    let mut config = w::WebPConfig::new().expect("libwebp version");
    config.quality = f32::from(quality);
    config.method = method;
    config.thread_level = 0;
    let mut picture = w::WebPPicture::new().expect("libwebp version");
    picture.width = p.width as i32;
    picture.height = p.height as i32;
    // SAFETY: the writer and the picture outlive the encode, the pixel buffer holds
    // `height` rows of `stride` bytes, and both libwebp allocations are freed once.
    unsafe {
        let mut writer = std::mem::zeroed::<w::WebPMemoryWriter>();
        w::WebPMemoryWriterInit(&mut writer);
        picture.writer = Some(w::WebPMemoryWrite);
        picture.custom_ptr = (&raw mut writer).cast();
        let stride = (p.width * p.channels) as i32;
        let imported = if p.channels == 4 {
            w::WebPPictureImportRGBA(&mut picture, p.data.as_ptr(), stride)
        } else {
            w::WebPPictureImportRGB(&mut picture, p.data.as_ptr(), stride)
        };
        assert!(
            imported != 0 && w::WebPEncode(&config, &mut picture) != 0,
            "libwebp"
        );
        let out = std::slice::from_raw_parts(writer.mem, writer.size).to_vec();
        w::WebPPictureFree(&mut picture);
        w::WebPMemoryWriterClear(&mut writer);
        out
    }
}

fn decode_webp(bytes: &[u8]) -> Raster {
    let (mut width, mut height) = (0, 0);
    // SAFETY: libwebp returns `width * height * 4` bytes, copied before they are freed.
    unsafe {
        let pixels =
            libwebp_sys::WebPDecodeRGBA(bytes.as_ptr(), bytes.len(), &mut width, &mut height);
        assert!(!pixels.is_null(), "decode WebP");
        let data =
            std::slice::from_raw_parts(pixels, width as usize * height as usize * 4).to_vec();
        libwebp_sys::WebPFree(pixels.cast());
        Raster {
            width: width as usize,
            height: height as usize,
            channels: 4,
            data,
        }
    }
}

fn avif(p: &Raster, quality: u8, speed: u8) -> Bytes {
    use rgb::FromSlice;
    let encoder = ravif::Encoder::new()
        .with_quality(f32::from(quality))
        .with_alpha_quality(f32::from(quality))
        .with_speed(speed)
        .with_num_threads(Some(1));
    let done = if p.channels == 4 {
        encoder.encode_rgba(imgref::Img::new(p.data.as_rgba(), p.width, p.height))
    } else {
        encoder.encode_rgb(imgref::Img::new(p.data.as_rgb(), p.width, p.height))
    };
    done.expect("ravif").avif_file
}

fn ffmpeg_path() -> PathBuf {
    if let Some(path) = std::env::var_os("LANTERNA_FFMPEG") {
        return path.into();
    }
    let name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    let vendored = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../vendor/libmpv")
        .join(name);
    if vendored.is_file() {
        vendored
    } else {
        name.into()
    }
}

/// Decodes an AVIF file, its alpha stream merged in. The `ffmpeg` of Lanterna has few muxers, so
/// the picture comes out as a PNG inside an MP4 file and is cut out of it.
fn decode_avif(bytes: &[u8], width: usize, height: usize, alpha: bool) -> Option<Raster> {
    let temp =
        |kind: &str| std::env::temp_dir().join(format!("pictures-{}.{kind}", std::process::id()));
    let (input, output) = (temp("avif"), temp("mp4"));
    std::fs::write(&input, bytes).ok()?;
    let mut ffmpeg = Command::new(ffmpeg_path());
    ffmpeg.args(["-v", "error", "-y", "-i"]).arg(&input);
    if alpha {
        ffmpeg.args([
            "-filter_complex",
            "[0:v:0]format=rgb24[c];[0:v:1]format=gray[a];[c][a]alphamerge",
        ]);
    } else {
        ffmpeg.args(["-map", "0:v:0", "-pix_fmt", "rgb24"]);
    }
    let status = ffmpeg
        .args(["-frames:v", "1", "-c:v", "png"])
        .arg(&output)
        .status();
    let file = std::fs::read(&output);
    let _ = std::fs::remove_file(&input);
    let _ = std::fs::remove_file(&output);
    if !status.ok()?.success() {
        return None;
    }
    let file = file.ok()?;
    let start = file.windows(8).position(|w| w == b"\x89PNG\r\n\x1a\n")?;
    let mut reader = png::Decoder::new(std::io::Cursor::new(&file[start..]))
        .read_info()
        .ok()?;
    let mut data = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut data).ok()?;
    assert_eq!(
        (frame.width as usize, frame.height as usize),
        (width, height),
        "the decoded AVIF changed size"
    );
    data.truncate(frame.buffer_size());
    let channels = if alpha { 4 } else { 3 };
    assert_eq!(
        data.len(),
        width * height * channels,
        "unexpected PNG layout"
    );
    Some(Raster {
        width,
        height,
        channels,
        data,
    })
}

/// What the `png` crate is asked for: one of its levels, or a deflate level with a filter chosen
/// row by row.
#[derive(Clone, Copy)]
enum Png {
    Named(png::Compression),
    Deflate(u8),
}

fn png_bytes(picture: &Picture, level: Png) -> Bytes {
    let p = &picture.pixels;
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, p.width as u32, p.height as u32);
    encoder.set_color(if p.channels == 4 {
        png::ColorType::Rgba
    } else {
        png::ColorType::Rgb
    });
    encoder.set_depth(if picture.deep.is_some() {
        png::BitDepth::Sixteen
    } else {
        png::BitDepth::Eight
    });
    match level {
        Png::Named(named) => encoder.set_compression(named),
        Png::Deflate(n) => {
            encoder.set_deflate_compression(png::DeflateCompression::Level(n));
            encoder.set_filter(png::Filter::Adaptive);
        }
    }
    let mut writer = encoder.write_header().expect("PNG header");
    writer
        .write_image_data(picture.deep.as_deref().unwrap_or(&p.data))
        .expect("PNG data");
    writer.finish().expect("PNG end");
    out
}

// ---------------------------------------------------------------- pictures

struct Noise(u64);

impl Noise {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// A value in `-1..1`.
    fn signed(&mut self) -> f32 {
        (self.next() % 2001) as f32 / 1000.0 - 1.0
    }
}

/// Smooth random values: a grid every `cell` pixels, interpolated.
fn layer(
    width: usize,
    height: usize,
    cell: usize,
    noise: &mut Noise,
) -> impl Fn(usize, usize) -> f32 + use<> {
    let columns = width / cell + 2;
    let grid: Vec<f32> = (0..columns * (height / cell + 2))
        .map(|_| noise.signed())
        .collect();
    move |x, y| {
        let (gx, gy) = (x / cell, y / cell);
        let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
        let fx = smooth((x % cell) as f32 / cell as f32);
        let fy = smooth((y % cell) as f32 / cell as f32);
        let at = |x: usize, y: usize| grid[y * columns + x];
        let top = at(gx, gy) + (at(gx + 1, gy) - at(gx, gy)) * fx;
        let bottom = at(gx, gy + 1) + (at(gx + 1, gy + 1) - at(gx, gy + 1)) * fx;
        top + (bottom - top) * fy
    }
}

/// Something like a photograph: soft light, textures at several sizes, hard edges, sensor grain.
/// Samples are in `0..1`, three per pixel.
fn photo_samples(width: usize, height: usize, seed: u64) -> Vec<f32> {
    let mut noise = Noise(seed);
    let layers: Vec<_> = [512, 96, 24, 6]
        .iter()
        .map(|&cell| layer(width, height, cell, &mut noise))
        .collect();
    let tints = [
        layer(width, height, 384, &mut noise),
        layer(width, height, 160, &mut noise),
    ];
    let mut out = Vec::with_capacity(width * height * 3);
    for y in 0..height {
        for x in 0..width {
            let base = 0.5
                + 0.25 * layers[0](x, y)
                + 0.12 * layers[1](x, y)
                + 0.07 * layers[2](x, y) * layers[0](x, y).max(0.0)
                + 0.05 * layers[3](x, y) * layers[1](x, y).max(0.0);
            // A few "objects" with hard edges.
            let object = if layers[1](x, y) > 0.45 { 0.18 } else { 0.0 };
            let grain = 0.012 * noise.signed();
            let (warm, cool) = (0.18 * tints[0](x, y), 0.14 * tints[1](x, y));
            for tint in [warm, cool - warm * 0.5, -cool] {
                out.push((base + object + tint + grain + 0.004 * noise.signed()).clamp(0.0, 1.0));
            }
        }
    }
    out
}

fn photo(name: &str, width: usize, height: usize, seed: u64) -> Picture {
    let data = photo_samples(width, height, seed)
        .iter()
        .map(|v| (v * 255.0 + 0.5) as u8)
        .collect();
    Picture {
        name: name.into(),
        pixels: Raster {
            width,
            height,
            channels: 3,
            data,
        },
        deep: None,
    }
}

fn deep_photo(width: usize, height: usize) -> Picture {
    let samples = photo_samples(width, height, 77);
    let deep = samples
        .iter()
        .flat_map(|v| ((v * 65_535.0 + 0.5) as u16).to_be_bytes())
        .collect();
    let data = samples.iter().map(|v| (v * 255.0 + 0.5) as u8).collect();
    Picture {
        name: "16 bit photo".into(),
        pixels: Raster {
            width,
            height,
            channels: 3,
            data,
        },
        deep: Some(deep),
    }
}

/// An SVG drawn with the fonts of the computer, so that text is anti-aliased as on a screen.
fn drawn(svg: &str, fonts: &resvg::usvg::Resolvers, alpha: bool) -> Raster {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default(), fonts).expect("SVG");
    let size = tree.size().to_int_size();
    let mut map = tiny_skia::Pixmap::new(size.width(), size.height()).expect("pixmap");
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut map.as_mut());
    let channels = if alpha { 4 } else { 3 };
    let mut data = Vec::with_capacity(map.pixels().len() * channels);
    for pixel in map.pixels() {
        let c = pixel.demultiply();
        data.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()][..channels]);
    }
    Raster {
        width: size.width() as usize,
        height: size.height() as usize,
        channels,
        data,
    }
}

fn screenshot_svg() -> String {
    let (width, height) = (2560, 1440);
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" font-family="Segoe UI, DejaVu Sans, Helvetica" font-size="17"><rect width="100%" height="100%" fill="#f5f6f8"/><rect width="100%" height="56" fill="#2b2f3a"/><rect y="56" width="300" height="1384" fill="#e6e8ee"/><text x="24" y="36" fill="#fff" font-size="21">Project settings — Build and release</text>"##
    );
    for i in 0..44 {
        let y = 100 + i * 30;
        svg += &format!(
            r##"<text x="24" y="{y}" fill="#333a4a">Folder {i:02} · sources</text><text x="340" y="{y}" fill="#1d2129">{i:3}  let result = encode(&amp;picture, Quality::High)?; // keeps EXIF, ICC and 0O1lI|</text><text x="1500" y="{y}" fill="#c0392b">warning: unused variable `quality_{i}`</text><rect x="2300" y="{}" width="200" height="22" rx="4" fill="#{}"/>"##,
            y - 17,
            ["2e86de", "27ae60", "8e44ad", "e67e22"][i % 4]
        );
    }
    svg + "</svg>"
}

/// A drawing with flat shapes, gradients and soft, transparent edges, of odd size.
fn drawing_svg() -> String {
    let mut svg = String::from(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="2001" height="1999"><defs><radialGradient id="g"><stop offset="0" stop-color="#ffd54a"/><stop offset="1" stop-color="#e5484d" stop-opacity="0"/></radialGradient></defs><circle cx="700" cy="700" r="620" fill="url(#g)"/>"##,
    );
    for i in 0..24 {
        let (x, y) = (200 + (i * 397) % 1600, 200 + (i * 631) % 1600);
        svg += &format!(
            r##"<circle cx="{x}" cy="{y}" r="{}" fill="#{}" fill-opacity="0.{}" stroke="#111" stroke-width="5"/>"##,
            40 + (i * 53) % 160,
            ["1f77b4", "2ca02c", "9467bd", "ff7f0e"][i % 4],
            4 + i % 6
        );
    }
    svg + "</svg>"
}

fn from_file(path: &Path) -> Option<Picture> {
    let image = image::load_from_memory(&std::fs::read(path).ok()?)
        .ok()?
        .into_rgb8();
    // A JPEG compressed again on its own 8×8 grid gives a score that jumps with the quality, so
    // the first rows and columns go. The size is left odd too.
    let (skip, width, height) = (3, image.width() - 3, image.height() - 3);
    let image = image::imageops::crop_imm(&image, skip, skip, width, height).to_image();
    Some(Picture {
        name: path.file_name()?.to_string_lossy().into_owned(),
        pixels: Raster {
            width: image.width() as usize,
            height: image.height() as usize,
            channels: 3,
            data: image.into_raw(),
        },
        deep: None,
    })
}

fn folder(path: &Path) -> Vec<Picture> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| {
            p.extension().is_some_and(|e| {
                ["jpg", "jpeg", "png"]
                    .iter()
                    .any(|k| e.eq_ignore_ascii_case(k))
            })
        })
        .collect();
    files.sort();
    files.iter().filter_map(|p| from_file(p)).collect()
}

/// Twelve pictures with `long`, else three small ones that show the differences.
fn pictures(long: bool, dirs: &[PathBuf]) -> Vec<Picture> {
    let mut db = resvg::usvg::fontdb::Database::new();
    db.load_system_fonts();
    let font = resvg::usvg::FontdbResolver::new(move || db);
    let fonts = resvg::usvg::Resolvers {
        font: &font,
        ..Default::default()
    };
    let shot = Picture {
        name: "screenshot".into(),
        pixels: drawn(&screenshot_svg(), &fonts, false),
        deep: None,
    };
    let drawing = Picture {
        name: "drawing with alpha".into(),
        pixels: drawn(&drawing_svg(), &fonts, true),
        deep: None,
    };
    let first = if long {
        photo("photo 12 MP", 4000, 3000, 1)
    } else {
        photo("photo 3 MP", 2000, 1500, 1)
    };
    let mut out = vec![first, shot, drawing];
    if long {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let real = |name: &str| from_file(&repo.join(name));
        out.extend(real("video/public/stills/06-desert-360.jpg"));
        out.push(deep_photo(3000, 2000));
        out.push(photo("photo odd 12 MP", 3023, 4031, 5));
        out.extend(
            [
                "video/public/stills/02-train.jpg",
                "video/public/stills/03-lighthouse.jpg",
                "video/public/stills/04-desert.jpg",
                "video/public/stills/05-ocean.jpg",
                "site/assets/layout/img/photo-465.jpg",
                "site/assets/layout/img/photo-1081.jpg",
            ]
            .iter()
            .filter_map(|n| real(n)),
        );
    }
    let env = ["LANTERNA_HDR_SAMPLES", "LANTERNA_RAW_SAMPLES"]
        .iter()
        .filter_map(|v| std::env::var_os(v).map(PathBuf::from));
    for dir in env.chain(dirs.iter().cloned()) {
        out.extend(folder(&dir));
    }
    out
}

// ---------------------------------------------------------------- the trials

/// JPEG quality of `image` behind High (the one saving uses), Medium and Small file.
const JPEG_LEVELS: [(&str, u8); 3] = [("High", 92), ("Medium", 80), ("Small", 65)];
const WEBP_LEVELS: [(&str, u8); 3] = [("High", 90), ("Medium", 80), ("Small", 65)];
const AVIF_LEVELS: [(&str, u8); 3] = [("High", 80), ("Medium", 65), ("Small", 50)];

fn kib(bytes: f64) -> f64 {
    bytes / 1024.0
}

fn jpeg_trial(picture: &Picture, level: (&str, u8), runs: usize) {
    type Encode<'a> = Box<dyn Fn(u8) -> Bytes + 'a>;
    let p = &picture.pixels.over(255);
    let mut candidates: Vec<(String, Encode)> = vec![
        ("image 4:4:4 (today)".into(), Box::new(|q| jpeg_image(p, q))),
        (
            "jpeg-encoder 4:4:4".into(),
            Box::new(|q| jpeg_encoder_crate(p, q, true, false)),
        ),
        (
            "jpeg-encoder 4:4:4 optimized".into(),
            Box::new(|q| jpeg_encoder_crate(p, q, true, true)),
        ),
    ];
    #[cfg(feature = "picture-trial-turbojpeg")]
    candidates.push((
        "libjpeg-turbo 4:4:4".into(),
        Box::new(|q| jpeg_turbo(p, q, true)),
    ));
    if level.0 != "High" {
        candidates.push((
            "jpeg-encoder 4:2:0".into(),
            Box::new(|q| jpeg_encoder_crate(p, q, false, false)),
        ));
        #[cfg(feature = "picture-trial-turbojpeg")]
        candidates.push((
            "libjpeg-turbo 4:2:0".into(),
            Box::new(|q| jpeg_turbo(p, q, false)),
        ));
    }
    let reference = Reference::new(p);
    let today = jpeg_image(p, level.1);
    let target = reference.ssim(&decode_jpeg(&today));
    let measure = |encode: &Encode, q: u8| {
        let bytes = encode(q);
        (bytes.len(), reference.ssim(&decode_jpeg(&bytes)))
    };
    let mut matched = vec![(level.1, today.len() as f64, true)];
    matched.extend(
        candidates[1..]
            .iter()
            .map(|(_, encode)| size_at_quality(target, |q| measure(encode, q))),
    );
    let timed: Vec<Candidate> = candidates
        .iter()
        .zip(&matched)
        .map(|((name, encode), &(q, ..))| {
            let run: Box<dyn Fn() -> Bytes + '_> = Box::new(move || encode(q));
            (name.clone(), run)
        })
        .collect();
    let results = race(runs, &timed);
    let base = matched[0].1;
    println!("  JPG {} (SSIM {target:.5})", level.0);
    for (((name, _), (q, size, reached)), (time, _)) in timed.iter().zip(&matched).zip(results) {
        println!(
            "    {name:30} q{q:<3} {time}  {:8.0} KiB {:+6.1}%{}",
            kib(*size),
            (size / base - 1.0) * 100.0,
            if *reached {
                ""
            } else {
                "  (target not reached)"
            }
        );
    }
}

fn webp_trial(picture: &Picture, level: (&str, u8), runs: usize) {
    let p = &picture.pixels;
    // Transparency is judged over mid gray, where both dark and light colours show.
    let reference = Reference::new(&p.over(128));
    let measure = |method: i32, q: u8| {
        let bytes = webp(p, q, method);
        (bytes.len(), reference.ssim(&decode_webp(&bytes).over(128)))
    };
    let (size, target) = measure(4, level.1);
    let mut matched: Vec<(u8, f64, bool)> = (0..4)
        .map(|method| size_at_quality(target, |q| measure(method, q)))
        .collect();
    matched.push((level.1, size as f64, true));
    let timed: Vec<Candidate> = matched
        .iter()
        .enumerate()
        .map(|(method, &(q, ..))| {
            let run: Box<dyn Fn() -> Bytes + '_> = Box::new(move || webp(p, q, method as i32));
            (format!("libwebp method {method}"), run)
        })
        .collect();
    let results = race(runs, &timed);
    let base = matched[4].1;
    println!("  WebP {} (SSIM {target:.5})", level.0);
    for (((name, _), (q, size, _)), (time, bytes)) in timed.iter().zip(&matched).zip(results) {
        let alpha = if p.channels == 4 {
            format!("  alpha error {}", alpha_error(p, &decode_webp(&bytes)))
        } else {
            String::new()
        };
        println!(
            "    {name:30} q{q:<3} {time}  {:8.0} KiB {:+6.1}%{alpha}",
            kib(*size),
            (size / base - 1.0) * 100.0
        );
    }
}

fn avif_trial(picture: &Picture, level: (&str, u8), runs: usize) {
    let p = &picture.pixels;
    let timed: Vec<Candidate> = (6..=10u8)
        .map(|speed| {
            let run: Box<dyn Fn() -> Bytes + '_> = Box::new(move || avif(p, level.1, speed));
            (format!("ravif speed {speed}"), run)
        })
        .collect();
    let results = race(runs, &timed);
    let reference = Reference::new(&p.over(128));
    println!("  AVIF {} (quality {})", level.0, level.1);
    for ((name, _), (time, bytes)) in timed.iter().zip(results) {
        let quality = match decode_avif(&bytes, p.width, p.height, p.channels == 4) {
            Some(back) if p.channels == 4 => format!(
                "SSIM {:.5}  alpha error {}",
                reference.ssim(&back.over(128)),
                alpha_error(p, &back)
            ),
            Some(back) => format!("SSIM {:.5}", reference.ssim(&back)),
            None => "not decoded (no ffmpeg)".into(),
        };
        println!(
            "    {name:30}      {time}  {:8.0} KiB  {quality}",
            kib(bytes.len() as f64)
        );
    }
}

fn png_trial(picture: &Picture, runs: usize) {
    use png::Compression::{Balanced, Fast, Fastest};
    let levels = [
        ("png Fastest", Png::Named(Fastest)),
        ("png Fast (today)", Png::Named(Fast)),
        ("png deflate 1", Png::Deflate(1)),
        ("png deflate 3", Png::Deflate(3)),
        ("png Balanced (default)", Png::Named(Balanced)),
    ];
    let timed: Vec<Candidate> = levels
        .iter()
        .map(|&(name, level)| {
            let run: Box<dyn Fn() -> Bytes + '_> = Box::new(move || png_bytes(picture, level));
            (name.to_string(), run)
        })
        .collect();
    let results = race(runs, &timed);
    let base = results[levels.len() - 1].1.len() as f64;
    println!("  PNG");
    for ((name, _), (time, bytes)) in timed.iter().zip(results) {
        println!(
            "    {name:30}      {time}  {:8.0} KiB {:+6.1}%",
            kib(bytes.len() as f64),
            (bytes.len() as f64 / base - 1.0) * 100.0
        );
    }
}

struct Options {
    long: bool,
    runs: usize,
    only: Vec<String>,
    dirs: Vec<PathBuf>,
}

fn options(args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut out = Options {
        long: false,
        runs: 5,
        only: Vec::new(),
        dirs: Vec::new(),
    };
    let mut args = args;
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--long" => out.long = true,
            "--runs" => {
                out.runs = value()?
                    .parse()
                    .ok()
                    .filter(|&n| n > 0)
                    .ok_or("--runs needs a positive number")?;
            }
            "--only" => out.only = value()?.split(',').map(str::to_owned).collect(),
            "--dir" => out.dirs.push(value()?.into()),
            _ => return Err(format!("unknown option {arg}")),
        }
    }
    Ok(out)
}

fn main() {
    let options = match options(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    };
    let wanted = |f: &str| options.only.is_empty() || options.only.iter().any(|o| o == f);
    let pictures = pictures(options.long, &options.dirs);
    let levels = if options.long { 3 } else { 1 };
    if wanted("avif") && !options.long {
        // One run of each speed on a small picture; the times for 12 megapixels need `--long`.
        let small = photo("photo 0.3 MP", 641, 479, 1);
        println!("\n{}", small.name);
        avif_trial(&small, AVIF_LEVELS[0], 1);
    }
    for (index, picture) in pictures.iter().enumerate() {
        let p = &picture.pixels;
        println!(
            "\n{} — {}×{}, {:.1} MP",
            picture.name,
            p.width,
            p.height,
            p.megapixels()
        );
        for level in 0..levels {
            if wanted("jpg") {
                jpeg_trial(picture, JPEG_LEVELS[level], options.runs);
            }
            if wanted("webp") {
                webp_trial(picture, WEBP_LEVELS[level], options.runs);
            }
            // AVIF takes seconds a run: the long trial does it on the first photo and on the
            // transparent drawing.
            if wanted("avif") && options.long && (index == 0 || p.channels == 4) {
                avif_trial(picture, AVIF_LEVELS[level], options.runs);
            }
        }
        if wanted("png") {
            png_trial(picture, options.runs);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_matches_itself_and_noise_lowers_the_score() {
        let p = photo("p", 64, 48, 3).pixels;
        let reference = Reference::new(&p);
        assert!((reference.ssim(&p) - 1.0).abs() < 1e-6);
        let mut noisy = p.clone();
        noisy.data.iter_mut().step_by(7).for_each(|v| *v ^= 32);
        assert!(reference.ssim(&noisy) < 0.99);
    }

    #[test]
    fn lost_colour_lowers_the_score() {
        let p = photo("p", 64, 48, 3).pixels;
        let mut gray = p.clone();
        for c in gray.data.chunks_exact_mut(3) {
            let y = planes(&Raster {
                width: 1,
                height: 1,
                channels: 3,
                data: c.to_vec(),
            })[0][0];
            c.fill(y.round() as u8);
        }
        assert!(Reference::new(&p).ssim(&gray) < 0.999);
    }

    #[test]
    fn the_size_is_read_between_the_two_nearest_qualities() {
        let (q, size, reached) =
            size_at_quality(0.505, |q| (usize::from(q) * 100, f64::from(q) / 100.0));
        assert_eq!((q, reached), (51, true));
        assert!((size - 5050.0).abs() < 1.0);
        assert!(!size_at_quality(2.0, |q| (usize::from(q), 1.0)).2);
    }

    /// Needs the `ffmpeg` of `ffmpeg_path`.
    #[test]
    fn an_avif_of_odd_size_with_alpha_comes_back() {
        let colour = photo("p", 65, 47, 9).pixels;
        let data = colour
            .data
            .chunks_exact(3)
            .enumerate()
            .flat_map(|(i, c)| [c[0], c[1], c[2], if i % 65 < 30 { 0 } else { 255 }])
            .collect();
        let p = Raster {
            channels: 4,
            data,
            ..colour
        };
        let back = decode_avif(&avif(&p, 95, 10), 65, 47, true).expect("ffmpeg");
        assert!(alpha_error(&p, &back) <= 8);
        let ssim = Reference::new(&p.over(128)).ssim(&back.over(128));
        assert!(ssim > 0.98, "{ssim}");
    }

    #[test]
    fn an_avif_can_carry_exif() {
        use rgb::FromSlice;
        let p = photo("p", 16, 16, 9).pixels;
        let exif = b"II*\0\x08\0\0\0\0\0\0\0\0\0marker";
        let file = ravif::Encoder::new()
            .with_speed(10)
            .with_exif(exif.as_slice())
            .encode_rgb(imgref::Img::new(p.data.as_rgb(), 16, 16))
            .expect("ravif")
            .avif_file;
        assert!(file.windows(exif.len()).any(|w| w == exif));
        assert!(file.windows(4).any(|w| w == b"Exif"));
    }

    #[test]
    fn the_median_is_the_middle_run() {
        let runs = [5, 1, 9].map(Duration::from_millis).to_vec();
        assert_eq!(timing(runs).median, Duration::from_millis(5));
    }
}
