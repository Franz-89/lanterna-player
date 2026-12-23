//! Captions, keywords, comments and texts that travel with the picture, and what is said when they
//! cannot.

use std::path::{Path, PathBuf};

use super::common::*;
use super::save::{copy, run};
use crate::image::edit::Adjustments;
use crate::image::save::jpeg_out::{Metadata, QUALITY, encode_jpeg};
use crate::image::save::{Dropped, FileIdentity, Mode};

const XMP_NAME: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";

/// The segments of a JPEG up to its scan: marker code and payload.
fn segments(bytes: &[u8]) -> Vec<(u8, Vec<u8>)> {
    let mut out = Vec::new();
    let mut pos = 2;
    while pos + 4 <= bytes.len() && bytes[pos] == 0xFF {
        let code = bytes[pos + 1];
        let len = usize::from(u16::from_be_bytes([bytes[pos + 2], bytes[pos + 3]]));
        out.push((code, bytes[pos + 4..pos + 2 + len].to_vec()));
        pos += 2 + len;
        if code == 0xDA {
            break;
        }
    }
    out
}

/// `segments` put after the JFIF segment of the JPEG `bytes`.
fn with_segments(bytes: &[u8], extra: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let at = 4 + usize::from(u16::from_be_bytes([bytes[4], bytes[5]]));
    let mut out = bytes[..at].to_vec();
    for (code, payload) in extra {
        out.extend_from_slice(&[0xFF, *code]);
        out.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(payload);
    }
    out.extend_from_slice(&bytes[at..]);
    out
}

fn plain_jpeg() -> Vec<u8> {
    encode_jpeg(&gradient(32, 24), QUALITY, Metadata::default()).unwrap()
}

/// An APP13 payload with the given resources `(id, data)`.
fn photoshop(resources: &[(u16, Vec<u8>)]) -> Vec<u8> {
    let mut out = b"Photoshop 3.0\0".to_vec();
    for (id, data) in resources {
        out.extend_from_slice(b"8BIM");
        out.extend_from_slice(&id.to_be_bytes());
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(data);
        if data.len() % 2 == 1 {
            out.push(0);
        }
    }
    out
}

/// IPTC-IIM records: a caption (2:120) and a keyword (2:25).
fn iptc() -> Vec<u8> {
    let mut out = Vec::new();
    for (record, text) in [(120u8, "A caption of the picture"), (25, "sunset")] {
        out.extend_from_slice(&[0x1C, 2, record]);
        out.extend_from_slice(&(text.len() as u16).to_be_bytes());
        out.extend_from_slice(text.as_bytes());
    }
    out
}

fn xmp_packet(description: &str) -> String {
    format!(
        "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?><x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\
         <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
         <rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:tiff=\"http://ns.adobe.com/tiff/1.0/\" xmlns:crs=\"http://ns.adobe.com/camera-raw-settings/1.0/\" \
         xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" xmp:Rating=\"5\" tiff:Orientation=\"6\" \
         crs:Exposure2012=\"+1.0\" {description}><dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">Sea at dusk</rdf:li></rdf:Alt></dc:title>\
         </rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end=\"w\"?>"
    )
}

fn xmp_segment(packet: &str) -> (u8, Vec<u8>) {
    (0xE1, [XMP_NAME, packet.as_bytes()].concat())
}

fn written(path: &Path) -> Vec<(u8, Vec<u8>)> {
    segments(&std::fs::read(path).unwrap())
}

fn resources_of(payload: &[u8]) -> Vec<(u16, Vec<u8>)> {
    let mut rest = payload.strip_prefix(b"Photoshop 3.0\0").unwrap();
    let mut out = Vec::new();
    while let Some(after) = rest.strip_prefix(b"8BIM") {
        let id = u16::from_be_bytes([after[0], after[1]]);
        let size = u32::from_be_bytes(after[4..8].try_into().unwrap()) as usize;
        out.push((id, after[8..8 + size].to_vec()));
        rest = &after[8 + size + size % 2..];
    }
    out
}

fn source(dir: &Path, extra: &[(u8, Vec<u8>)]) -> PathBuf {
    file(dir, "in.jpg", &with_segments(&plain_jpeg(), extra))
}

#[test]
fn iptc_and_comments_stay_and_the_stale_parts_of_the_segment_go() {
    let dir = folder();
    let digest = vec![9u8; 16];
    let path = source(
        dir.path(),
        &[
            (
                0xED,
                photoshop(&[(0x0425, digest), (0x0409, vec![1; 40]), (0x0404, iptc())]),
            ),
            (0xFE, b"Shot on a rainy day".to_vec()),
        ],
    );
    let saved = copy(&path, &Adjustments::default());
    assert!(saved.dropped.is_empty(), "{:?}", saved.dropped);
    let parts = written(&saved.path);
    let app13: Vec<_> = parts.iter().filter(|(c, _)| *c == 0xED).collect();
    assert_eq!(app13.len(), 1);
    assert_eq!(resources_of(&app13[0].1), [(0x0404, iptc())]);
    let comments: Vec<_> = parts.iter().filter(|(c, _)| *c == 0xFE).collect();
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0].1, b"Shot on a rainy day");
}

#[test]
fn other_photoshop_resources_are_reported() {
    let dir = folder();
    let path = source(
        dir.path(),
        &[(0xED, photoshop(&[(0x0404, iptc()), (0x03ED, vec![0; 16])]))],
    );
    let saved = copy(&path, &Adjustments::default());
    assert_eq!(saved.dropped, [Dropped::Iptc]);
    assert_eq!(
        resources_of(
            &written(&saved.path)
                .iter()
                .find(|(c, _)| *c == 0xED)
                .unwrap()
                .1
        ),
        [(0x0404, iptc())]
    );
}

#[test]
fn a_comment_that_is_too_much_is_reported_and_the_rest_stay() {
    let dir = folder();
    let many: Vec<(u8, Vec<u8>)> = (0..10).map(|i| (0xFE, vec![b'a' + i; 60_000])).collect();
    let path = source(dir.path(), &many);
    let saved = copy(&path, &Adjustments::default());
    assert_eq!(saved.dropped, [Dropped::Comments]);
    let kept = written(&saved.path)
        .iter()
        .filter(|(c, _)| *c == 0xFE)
        .count();
    assert!((1..10).contains(&kept), "{kept}");
}

#[test]
fn the_xmp_of_a_jpeg_stays_with_its_orientation_and_without_the_develop_settings() {
    let dir = folder();
    let path = source(dir.path(), &[xmp_segment(&xmp_packet(""))]);
    let saved = copy(&path, &Adjustments::default());
    assert!(saved.dropped.is_empty(), "{:?}", saved.dropped);
    let parts = written(&saved.path);
    let (_, payload) = parts
        .iter()
        .find(|(c, p)| *c == 0xE1 && p.starts_with(XMP_NAME))
        .expect("an XMP segment");
    let text = std::str::from_utf8(&payload[XMP_NAME.len()..]).unwrap();
    assert!(text.contains("Sea at dusk") && text.contains("xmp:Rating=\"5\""));
    assert!(text.contains("tiff:Orientation=\"1\"") && !text.contains("Exposure2012"));
    // The viewer's reader sees one packet.
    assert_eq!(crate::image::meta::read(&saved.path).xmp.len(), 1);
}

#[test]
fn an_xmp_that_describes_a_gain_map_or_does_not_fit_is_reported() {
    let dir = folder();
    let hdr = source(
        dir.path(),
        &[xmp_segment(&xmp_packet(
            "xmlns:hdrgm=\"http://ns.adobe.com/hdr-gain-map/1.0/\" hdrgm:Version=\"1.0\"",
        ))],
    );
    let saved = copy(&hdr, &Adjustments::default());
    assert_eq!(saved.dropped, [Dropped::Xmp]);
    assert!(
        written(&saved.path)
            .iter()
            .all(|(_, p)| !p.starts_with(XMP_NAME))
    );
}

fn png_with(
    dir: &Path,
    name: &str,
    exif: Option<&[u8]>,
    build: impl FnOnce(&mut png::Encoder<std::io::BufWriter<std::fs::File>>),
) -> PathBuf {
    let path = dir.join(name);
    let mut encoder = png::Encoder::new(
        std::io::BufWriter::new(std::fs::File::create(&path).unwrap()),
        4,
        4,
    );
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    build(&mut encoder);
    let mut writer = encoder.write_header().unwrap();
    if let Some(exif) = exif {
        writer.write_chunk(png::chunk::eXIf, exif).unwrap();
    }
    writer.write_image_data(&[90; 48]).unwrap();
    writer.finish().unwrap();
    path
}

fn read_png_info(path: &Path) -> png::Info<'static> {
    let mut reader = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).unwrap()))
        .read_info()
        .unwrap();
    let mut buffer = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut buffer).unwrap();
    let _ = reader.finish();
    reader.info().clone()
}

#[test]
fn a_png_keeps_its_texts_its_physical_size_and_its_xmp() {
    let dir = folder();
    let packet = xmp_packet("");
    let path = png_with(dir.path(), "t.png", None, |e| {
        e.add_text_chunk("Title".into(), "Sea at dusk".into())
            .unwrap();
        e.add_ztxt_chunk("Description".into(), "A long description ".repeat(20))
            .unwrap();
        e.add_itxt_chunk("Author".into(), "Zoe Müller".into())
            .unwrap();
        e.add_itxt_chunk("XML:com.adobe.xmp".into(), packet.clone())
            .unwrap();
        e.set_pixel_dims(Some(png::PixelDimensions {
            xppu: 11811,
            yppu: 11811,
            unit: png::Unit::Meter,
        }));
    });
    let saved = copy(&path, &Adjustments::default());
    assert!(saved.dropped.is_empty(), "{:?}", saved.dropped);
    let info = read_png_info(&saved.path);
    assert_eq!(info.uncompressed_latin1_text[0].text, "Sea at dusk");
    assert_eq!(
        info.compressed_latin1_text[0].get_text().unwrap(),
        "A long description ".repeat(20)
    );
    let author = info
        .utf8_text
        .iter()
        .find(|t| t.keyword == "Author")
        .unwrap();
    assert_eq!(author.get_text().unwrap(), "Zoe Müller");
    let xmp = info
        .utf8_text
        .iter()
        .find(|t| t.keyword == "XML:com.adobe.xmp")
        .unwrap();
    let text = xmp.get_text().unwrap();
    assert!(text.contains("tiff:Orientation=\"1\"") && !text.contains("crs:Exposure2012"));
    assert_eq!(
        info.utf8_text
            .iter()
            .filter(|t| t.keyword == "XML:com.adobe.xmp")
            .count(),
        1
    );
    assert_eq!(info.pixel_dims.unwrap().xppu, 11811);
}

#[test]
fn a_png_turned_by_its_exif_turns_its_physical_size_and_what_is_too_much_is_reported() {
    let dir = folder();
    let block = exif(Fixture {
        orientation: 6,
        size: (4, 4),
        thumbnail: false,
        ..Fixture::default()
    });
    let path = png_with(dir.path(), "t.png", Some(&block), |e| {
        e.add_text_chunk("Raw profile type exif".into(), "4578696600".into())
            .unwrap();
        e.add_text_chunk("Keep".into(), "yes".into()).unwrap();
        e.set_pixel_dims(Some(png::PixelDimensions {
            xppu: 100,
            yppu: 200,
            unit: png::Unit::Meter,
        }));
        e.add_ztxt_chunk("Big".into(), "x".repeat(300_000)).unwrap();
    });
    let saved = copy(&path, &Adjustments::default());
    assert_eq!(saved.dropped, [Dropped::Comments]);
    let info = read_png_info(&saved.path);
    let keywords: Vec<_> = info
        .uncompressed_latin1_text
        .iter()
        .map(|t| t.keyword.as_str())
        .collect();
    assert_eq!(keywords, ["Keep"]);
    assert!(info.compressed_latin1_text.is_empty());
    // The picture was turned a quarter by the EXIF block, and the physical size with it.
    assert_eq!((info.width, info.height), (4, 4));
    let dims = info.pixel_dims.unwrap();
    assert_eq!((dims.xppu, dims.yppu), (200, 100));
}

#[test]
fn overwriting_keeps_the_captions_as_well() {
    let dir = folder();
    let path = source(
        dir.path(),
        &[
            (0xED, photoshop(&[(0x0404, iptc())])),
            (0xFE, b"hello".to_vec()),
            xmp_segment(&xmp_packet("")),
        ],
    );
    let expected = FileIdentity::of(&path).unwrap();
    let saved = run(
        &path,
        &Adjustments::default(),
        Mode::Overwrite { expected },
        &super::common::running(),
    )
    .unwrap();
    assert!(saved.dropped.is_empty(), "{:?}", saved.dropped);
    let parts = written(&path);
    assert!(
        parts
            .iter()
            .any(|(c, p)| *c == 0xE1 && p.starts_with(XMP_NAME))
    );
    assert!(
        parts.iter().any(|(c, _)| *c == 0xED)
            && parts.iter().any(|(c, p)| *c == 0xFE && p == b"hello")
    );
    assert_eq!(names(dir.path()), ["in.jpg"]);
}
