//! SVG and SVGZ rasterizer producing a transparent-background PNG.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;
use std::sync::OnceLock;

use flate2::read::GzDecoder;
use resvg::{tiny_skia, usvg};

use crate::error::{CoreError, Result};

use super::png_out::{ColorProfile, PngSpec, PngWriter};
use super::{MAX_SVG_BYTES, check_dimensions, check_file_size};

/// Target length of the longer side for small SVGs.
const TARGET_LONG_SIDE: f64 = 4096.0;
/// Maximum length of the longer side for large SVGs.
const MAX_LONG_SIDE: f64 = 8192.0;

/// Draws `source` into `out`. `long_side` is the wanted length of the longer side; without it the
/// default size rule applies.
pub(super) fn convert(source: &Path, out: &Path, long_side: Option<u32>) -> Result<()> {
    check_file_size(source, MAX_SVG_BYTES)?;
    let bytes = read_svg_bytes(source)?;
    let text =
        std::str::from_utf8(&bytes).map_err(|_| CoreError::Io("SVG is not valid UTF-8".into()))?;
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);

    let options = usvg::Options {
        resources_dir: None,
        ..usvg::Options::default()
    };
    let mut resolvers = usvg::Resolvers {
        image_href: usvg::ImageHrefResolver {
            resolve_data: usvg::ImageHrefResolver::default_data_resolver(),
            // Never follow external paths or URLs (e.g. UNC shares or local files).
            resolve_string: Box::new(|_, _, _| None),
        },
        ..usvg::Resolvers::default()
    };
    if has_text_element(text) {
        resolvers.font = system_fonts();
    }

    let tree = usvg::Tree::from_str(text, &options, &resolvers)
        .map_err(|e| CoreError::Io(e.to_string()))?;
    let src = tree.size();
    let (out_w, out_h) = target_size(src.width(), src.height(), long_side)?;
    check_dimensions(out_w, out_h)?;

    let mut pixmap = tiny_skia::Pixmap::new(out_w, out_h)
        .ok_or_else(|| CoreError::Io("cannot allocate SVG render surface".into()))?;
    let transform =
        tiny_skia::Transform::from_scale(out_w as f32 / src.width(), out_h as f32 / src.height());
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    let rgba = pixmap.take_demultiplied();
    let mut writer = PngWriter::create(
        out,
        PngSpec {
            width: out_w,
            height: out_h,
            color: png::ColorType::Rgba,
            depth: png::BitDepth::Eight,
            profile: ColorProfile::None,
            exif: None,
            animation: None,
        },
    )?;
    writer.write_frame(&rgba, None)?;
    writer.finish()
}

/// Most bytes of a drawing parsed for its size alone.
const MAX_SIZED_BYTES: u64 = 1024 * 1024;

/// The size [`convert`] draws `source` at: parsed with no fonts and no images, which do not change it.
pub(super) fn size(source: &Path) -> Result<(u32, u32)> {
    check_file_size(source, MAX_SIZED_BYTES)?;
    let bytes = read_svg_bytes(source)?;
    if bytes.len() as u64 > MAX_SIZED_BYTES {
        return Err(CoreError::Io("the drawing is too large to size".into()));
    }
    let text =
        std::str::from_utf8(&bytes).map_err(|_| CoreError::Io("SVG is not valid UTF-8".into()))?;
    let resolvers = usvg::Resolvers {
        image_href: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
        ..usvg::Resolvers::default()
    };
    let options = usvg::Options {
        resources_dir: None,
        ..usvg::Options::default()
    };
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let tree = usvg::Tree::from_str(text, &options, &resolvers)
        .map_err(|e| CoreError::Io(e.to_string()))?;
    target_size(tree.size().width(), tree.size().height(), None)
}

/// Reads an SVG or gzip-compressed SVGZ with a strict byte limit on the decompressed output.
fn read_svg_bytes(source: &Path) -> Result<Vec<u8>> {
    let mut file = File::open(source)?;
    let mut magic = [0u8; 2];
    let n = file.read(&mut magic)?;
    let mut rest = std::io::Read::chain(&magic[..n], BufReader::new(file));
    if n == 2 && magic == [0x1F, 0x8B] {
        let mut decoder = GzDecoder::new(rest);
        read_bounded(&mut decoder, MAX_SVG_BYTES)
    } else {
        read_bounded(&mut rest, MAX_SVG_BYTES)
    }
}

fn read_bounded<R: Read>(reader: &mut R, limit: u64) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    reader.take(limit + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 > limit {
        return Err(CoreError::Io("SVG exceeds size limit".into()));
    }
    Ok(buf)
}

fn has_text_element(text: &str) -> bool {
    text.contains("<text") || text.contains(":text")
}

/// Computes the output pixel dimensions, preserving aspect ratio with at least 1 pixel per side:
/// the wanted `long_side`, else 4096 for small SVGs and their own size up to 8192 for larger ones.
pub(super) fn target_size(src_w: f32, src_h: f32, long_side: Option<u32>) -> Result<(u32, u32)> {
    let (w, h) = (f64::from(src_w), f64::from(src_h));
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return Err(CoreError::Io("SVG has invalid dimensions".into()));
    }
    let long = w.max(h);
    let desired_long = long_side.map_or_else(
        || long.clamp(TARGET_LONG_SIDE, MAX_LONG_SIDE),
        |side| f64::from(side.max(1)),
    );
    let scale = desired_long / long;
    let out_w = (w * scale).round().clamp(1.0, desired_long) as u32;
    let out_h = (h * scale).round().clamp(1.0, desired_long) as u32;
    Ok((out_w, out_h))
}

fn system_fonts() -> &'static usvg::FontdbResolver {
    static FONTS: OnceLock<usvg::FontdbResolver> = OnceLock::new();
    FONTS.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        ensure_generic_families(&mut db);
        usvg::FontdbResolver::new(move || db)
    })
}

fn ensure_generic_families(db: &mut usvg::fontdb::Database) {
    let has_family = |db: &usvg::fontdb::Database, fam: usvg::fontdb::Family<'_>| {
        db.query(&usvg::fontdb::Query {
            families: &[fam],
            ..Default::default()
        })
        .is_some()
    };
    let first_matching = |db: &usvg::fontdb::Database, candidates: &[&str]| -> Option<String> {
        candidates
            .iter()
            .find(|name| has_family(db, usvg::fontdb::Family::Name(name)))
            .map(|name| (*name).to_owned())
            .or_else(|| {
                db.faces()
                    .next()
                    .and_then(|f| f.families.first().map(|(n, _)| n.clone()))
            })
    };

    if !has_family(db, usvg::fontdb::Family::Serif)
        && let Some(name) = first_matching(
            db,
            &[
                "Times New Roman",
                "Liberation Serif",
                "DejaVu Serif",
                "Noto Serif",
                "Times",
            ],
        )
    {
        db.set_serif_family(name);
    }
    if !has_family(db, usvg::fontdb::Family::SansSerif)
        && let Some(name) = first_matching(
            db,
            &[
                "Segoe UI",
                "Arial",
                "Helvetica Neue",
                "Liberation Sans",
                "DejaVu Sans",
                "Noto Sans",
            ],
        )
    {
        db.set_sans_serif_family(name);
    }
    if !has_family(db, usvg::fontdb::Family::Monospace)
        && let Some(name) = first_matching(
            db,
            &[
                "Consolas",
                "Menlo",
                "Liberation Mono",
                "DejaVu Sans Mono",
                "Noto Sans Mono",
                "Courier New",
            ],
        )
    {
        db.set_monospace_family(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use std::io::Write;

    #[test]
    fn size_rule_handles_small_large_and_very_wide_drawings() {
        assert_eq!(target_size(100.0, 50.0, None).unwrap(), (4096, 2048));
        assert_eq!(target_size(6000.0, 3000.0, None).unwrap(), (6000, 3000));
        assert_eq!(target_size(16384.0, 8192.0, None).unwrap(), (8192, 4096));
        assert_eq!(target_size(100_000.0, 1.0, None).unwrap(), (8192, 1));
    }

    #[test]
    fn a_wanted_long_side_is_followed_exactly() {
        assert_eq!(target_size(100.0, 50.0, Some(8192)).unwrap(), (8192, 4096));
        assert_eq!(
            target_size(6000.0, 3000.0, Some(16384)).unwrap(),
            (16384, 8192)
        );
        assert_eq!(target_size(50.0, 100.0, Some(512)).unwrap(), (256, 512));
        assert_eq!(
            target_size(100_000.0, 1.0, Some(16384)).unwrap(),
            (16384, 1)
        );
    }

    #[test]
    fn red_rectangle_renders_red_inside_and_transparent_outside() {
        let dir = tempfile::tempdir().unwrap();
        let svg = dir.path().join("rect.svg");
        let out = dir.path().join("rect.png");
        std::fs::write(
            &svg,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
                <rect x="0" y="0" width="50" height="50" fill="rgb(255,0,0)"/>
            </svg>"#,
        )
        .unwrap();
        convert(&svg, &out, None).unwrap();

        let decoder = png::Decoder::new(BufReader::new(File::open(&out).unwrap()));
        let mut reader = decoder.read_info().unwrap();
        let info = reader.info();
        assert_eq!((info.width, info.height), (4096, 4096));
        let mut buf = vec![0u8; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut buf).unwrap();
        // Top-left pixel inside rectangle: opaque red.
        assert_eq!(&buf[0..4], &[255, 0, 0, 255]);
        // Bottom-right pixel outside rectangle: fully transparent.
        let last = buf.len() - 4;
        assert_eq!(buf[last + 3], 0);
    }

    #[test]
    fn external_image_references_load_nothing() {
        let dir = tempfile::tempdir().unwrap();
        // Write a real local PNG next to the SVG and verify file:/// and UNC paths are ignored.
        let secret = dir.path().join("secret.png");
        {
            let mut w = PngWriter::create(
                &secret,
                PngSpec {
                    width: 4,
                    height: 4,
                    color: png::ColorType::Rgba,
                    depth: png::BitDepth::Eight,
                    profile: ColorProfile::None,
                    exif: None,
                    animation: None,
                },
            )
            .unwrap();
            let green = [0u8, 255, 0, 255].repeat(16);
            w.write_frame(&green, None).unwrap();
            w.finish().unwrap();
        }
        let file_uri = format!("file:///{}", secret.to_string_lossy().replace('\\', "/"));
        let svg = dir.path().join("ext.svg");
        let out = dir.path().join("ext.png");
        std::fs::write(
            &svg,
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10">
                    <image href="{file_uri}" width="10" height="10"/>
                    <image href="\\server\share\a.png" width="10" height="10"/>
                </svg>"#
            ),
        )
        .unwrap();
        convert(&svg, &out, None).unwrap();

        let decoder = png::Decoder::new(BufReader::new(File::open(&out).unwrap()));
        let mut reader = decoder.read_info().unwrap();
        let mut buf = vec![0u8; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut buf).unwrap();
        // Nothing was loaded, so every pixel stays transparent.
        assert!(buf.as_chunks::<4>().0.iter().all(|px| px[3] == 0));
    }

    #[test]
    fn gzip_bomb_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let bomb = dir.path().join("bomb.svgz");
        let out = dir.path().join("bomb.png");
        let mut enc = GzEncoder::new(File::create(&bomb).unwrap(), Compression::fast());
        let chunk = vec![b' '; 1024 * 1024];
        for _ in 0..65 {
            enc.write_all(&chunk).unwrap();
        }
        enc.finish().unwrap();
        assert!(convert(&bomb, &out, None).is_err());
    }

    #[test]
    fn malformed_xml_returns_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("bad.svg");
        let out = dir.path().join("bad.png");
        std::fs::write(&bad, b"<svg><unclosed>").unwrap();
        assert!(convert(&bad, &out, None).is_err());
    }
}
