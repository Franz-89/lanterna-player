use std::path::{Path, PathBuf};

use super::*;
use crate::image::meta;
use crate::video360::test_support::{mp4_box, mp4_full_box};

const ID: &str = "6E8C1A2B-3D4F-4A5B-8C7D-9E0F1A2B3C4D";
const XMP_HEADER: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
/// The movie of a real Live Photo clip, made by ffmpeg with the identifier above.
const REAL_MOVIE: &[u8] = include_bytes!("../../../tests/fixtures/image/motion-clip.mov");

/// A movie of no use but for the `ftyp` the finders look for.
fn fake_clip() -> Vec<u8> {
    mp4_box(b"ftyp", b"isom\0\0\0\0isom")
}

/// A JPEG with the given APP1 payloads (header included) and a scan.
fn jpeg(app1: &[Vec<u8>]) -> Vec<u8> {
    let mut v = vec![0xFF, 0xD8];
    for payload in app1 {
        v.extend_from_slice(&[0xFF, 0xE1]);
        v.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
        v.extend_from_slice(payload);
    }
    v.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02, 0x12, 0x34, 0xFF, 0xD9]);
    v
}

fn xmp_packet(attributes: &str) -> Vec<u8> {
    let xml = format!(
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF><rdf:Description {attributes}/></rdf:RDF></x:xmpmeta>"
    );
    [XMP_HEADER, xml.as_bytes()].concat()
}

fn motion_xmp_items(items: &str) -> Vec<u8> {
    let xml = format!(
        "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF><rdf:Description GCamera:MotionPhoto=\"1\">\
         <Container:Directory><rdf:Seq>{items}</rdf:Seq></Container:Directory>\
         </rdf:Description></rdf:RDF></x:xmpmeta>"
    );
    [XMP_HEADER, xml.as_bytes()].concat()
}

fn item(semantic: &str, length: u64, padding: u64) -> String {
    format!(
        "<rdf:li rdf:parseType=\"Resource\"><Container:Item Item:Mime=\"x/y\" \
         Item:Semantic=\"{semantic}\" Item:Length=\"{length}\" Item:Padding=\"{padding}\"/></rdf:li>"
    )
}

/// An EXIF APP1 payload whose MakerNote is an iPhone's, naming `id` (or no identifier).
fn exif_with_apple_note(id: Option<&str>) -> Vec<u8> {
    let mut note = b"Apple iOS\0\0\x01MM".to_vec();
    let value = id.map(|id| [id.as_bytes(), b"\0"].concat());
    note.extend_from_slice(&u16::to_be_bytes(u16::from(value.is_some())));
    if let Some(value) = &value {
        // Entries start at 14 + 2; the value follows the entry and the end-of-IFD offset.
        let at = 14 + 2 + 12 + 4;
        note.extend_from_slice(&0x0011u16.to_be_bytes());
        note.extend_from_slice(&2u16.to_be_bytes());
        note.extend_from_slice(&(value.len() as u32).to_be_bytes());
        note.extend_from_slice(&(at as u32).to_be_bytes());
    }
    note.extend_from_slice(&[0; 4]);
    if let Some(value) = &value {
        note.extend_from_slice(value);
    }
    // TIFF: IFD0 with the EXIF pointer, the EXIF IFD with the MakerNote.
    let ifd0_at = 8u32;
    let exif_at = ifd0_at + 2 + 12 + 4;
    let note_at = exif_at + 2 + 12 + 4;
    let mut t = b"MM\0\x2A".to_vec();
    t.extend_from_slice(&ifd0_at.to_be_bytes());
    t.extend_from_slice(&1u16.to_be_bytes());
    for field in [
        0x8769u16.to_be_bytes().to_vec(),
        4u16.to_be_bytes().to_vec(),
    ] {
        t.extend_from_slice(&field);
    }
    t.extend_from_slice(&1u32.to_be_bytes());
    t.extend_from_slice(&exif_at.to_be_bytes());
    t.extend_from_slice(&[0; 4]);
    t.extend_from_slice(&1u16.to_be_bytes());
    t.extend_from_slice(&0x927Cu16.to_be_bytes());
    t.extend_from_slice(&7u16.to_be_bytes());
    t.extend_from_slice(&(note.len() as u32).to_be_bytes());
    t.extend_from_slice(&note_at.to_be_bytes());
    t.extend_from_slice(&[0; 4]);
    t.extend_from_slice(&note);
    [b"Exif\0\0".to_vec(), t].concat()
}

/// A QuickTime movie whose `moov/meta` names `id` as its content identifier.
fn movie_with_identifier(id: &str, full_meta: bool) -> Vec<u8> {
    let key = [
        b"mdta".as_slice(),
        b"com.apple.quicktime.content.identifier",
    ]
    .concat();
    let mut keys = 1u32.to_be_bytes().to_vec();
    keys.extend_from_slice(&((key.len() + 4) as u32).to_be_bytes());
    keys.extend_from_slice(&key);
    let value = [&[0, 0, 0, 1, 0, 0, 0, 0][..], id.as_bytes()].concat();
    let ilst = mp4_box(
        b"ilst",
        &mp4_box(&1u32.to_be_bytes(), &mp4_box(b"data", &value)),
    );
    let hdlr = mp4_full_box(b"hdlr", &[&[0u8; 4][..], b"mdta", &[0; 12]].concat());
    let inner = [hdlr, mp4_full_box(b"keys", &keys), ilst].concat();
    let meta = if full_meta {
        mp4_full_box(b"meta", &inner)
    } else {
        mp4_box(b"meta", &inner)
    };
    [fake_clip(), mp4_box(b"moov", &meta)].concat()
}

/// A Samsung trailer after `body`: a block called `name` holding `clip`, its directory and the end.
fn samsung_file(body: &[u8], name: &str, clip: &[u8]) -> Vec<u8> {
    let mut block = vec![0, 0, 0x30, 0x0A];
    block.extend_from_slice(&(name.len() as u32).to_le_bytes());
    block.extend_from_slice(name.as_bytes());
    block.extend_from_slice(clip);
    let mut file = body.to_vec();
    let start = file.len();
    file.extend_from_slice(&block);
    let directory = file.len();
    file.extend_from_slice(b"SEFH");
    file.extend_from_slice(&107u32.to_le_bytes());
    file.extend_from_slice(&1u32.to_le_bytes());
    file.extend_from_slice(&[0, 0, 0x30, 0x0A]);
    file.extend_from_slice(&((directory - start) as u32).to_le_bytes());
    file.extend_from_slice(&(block.len() as u32).to_le_bytes());
    let size = (file.len() - directory) as u32;
    file.extend_from_slice(&size.to_le_bytes());
    file.extend_from_slice(b"SEFT");
    file
}

/// A HEIF file: `ftyp`, a `meta` box and an `mpvd` box with `clip`.
fn heif_file(clip: &[u8]) -> Vec<u8> {
    [
        mp4_box(b"ftyp", b"heic\0\0\0\0mif1heic"),
        mp4_full_box(b"meta", &[0; 20]),
        mp4_box(b"mpvd", clip),
    ]
    .concat()
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn find_in(dir: &Path, name: &str, bytes: &[u8]) -> Option<MotionSource> {
    let path = write(dir, name, bytes);
    find_motion(&path, &meta::read(&path))
}

#[test]
fn the_older_google_format_counts_the_clip_from_the_end() {
    let dir = tempfile::tempdir().unwrap();
    let clip = fake_clip();
    let attrs = format!(
        "GCamera:MicroVideo=\"1\" GCamera:MicroVideoOffset=\"{}\"",
        clip.len()
    );
    let head = jpeg(&[xmp_packet(&attrs)]);
    let found = find_in(dir.path(), "a.jpg", &[head.clone(), clip.clone()].concat());
    assert_eq!(
        found,
        Some(MotionSource::Embedded {
            offset: head.len() as u64,
            len: clip.len() as u64,
        })
    );
}

#[test]
fn the_newer_google_format_counts_from_the_end_through_the_items_after_the_primary() {
    let dir = tempfile::tempdir().unwrap();
    let clip = fake_clip();
    let items = [
        item("Primary", 0, 0),
        item("MotionPhoto", clip.len() as u64, 0),
    ]
    .concat();
    let head = jpeg(&[motion_xmp_items(&items)]);
    let file = [head.clone(), clip.clone()].concat();
    assert_eq!(
        find_in(dir.path(), "a.jpg", &file),
        Some(MotionSource::Embedded {
            offset: head.len() as u64,
            len: clip.len() as u64,
        })
    );

    // Another item after the clip, with padding after it: the clip is that much before the end.
    let depth = [7u8; 10];
    let items = [
        item("Primary", 0, 0),
        item("MotionPhoto", clip.len() as u64, 0),
        item("Depth", depth.len() as u64, 2),
    ]
    .concat();
    let head = jpeg(&[motion_xmp_items(&items)]);
    let file = [head.clone(), clip.clone(), depth.to_vec(), vec![0, 0]].concat();
    assert_eq!(
        find_in(dir.path(), "b.jpg", &file),
        Some(MotionSource::Embedded {
            offset: head.len() as u64,
            len: clip.len() as u64,
        })
    );
}

#[test]
fn google_lengths_that_are_off_give_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let clip = fake_clip();
    let jpeg_with = |attrs: &str| jpeg(&[xmp_packet(attrs)]);
    let micro =
        |offset: u64| format!("GCamera:MicroVideo=\"1\" GCamera:MicroVideoOffset=\"{offset}\"");
    // Longer than the file, zero, one byte too long (the range starts before the `ftyp`), one
    // short (it starts inside it).
    for (n, offset) in [
        (0, 100_000),
        (1, 0),
        (2, clip.len() as u64 + 1),
        (3, clip.len() as u64 - 1),
    ] {
        let file = [jpeg_with(&micro(offset)), clip.clone()].concat();
        assert_eq!(
            find_in(dir.path(), &format!("m{n}.jpg"), &file),
            None,
            "{n}"
        );
    }
    // The new format without the flag, with a wrong length, with a clip that is no movie.
    let items = |len: u64| [item("Primary", 0, 0), item("MotionPhoto", len, 0)].concat();
    let no_flag = jpeg(&[xmp_packet("GCamera:Other=\"1\"")]);
    assert_eq!(
        find_in(dir.path(), "f.jpg", &[no_flag, clip.clone()].concat()),
        None
    );
    for (n, len) in [(0, 100_000), (1, clip.len() as u64 + 3)] {
        let file = [jpeg(&[motion_xmp_items(&items(len))]), clip.clone()].concat();
        assert_eq!(
            find_in(dir.path(), &format!("i{n}.jpg"), &file),
            None,
            "{n}"
        );
    }
    let file = [
        jpeg(&[motion_xmp_items(&items(20))]),
        b"not a movie at all!".to_vec(),
        vec![0],
    ]
    .concat();
    assert_eq!(find_in(dir.path(), "g.jpg", &file), None);
}

#[test]
fn samsung_keeps_the_clip_in_a_named_block_before_its_directory() {
    let dir = tempfile::tempdir().unwrap();
    let clip = fake_clip();
    let body = jpeg(&[]);
    let file = samsung_file(&body, "MotionPhoto_Data", &clip);
    let found = find_in(dir.path(), "s.jpg", &file);
    // The block's head is 8 bytes and the name 16.
    assert_eq!(
        found,
        Some(MotionSource::Embedded {
            offset: (body.len() + 8 + 16) as u64,
            len: clip.len() as u64,
        })
    );
    // Another block, a clip that is no movie, a trailer that lies.
    let other = samsung_file(&body, "Image_UTC_Data", &clip);
    assert_eq!(find_in(dir.path(), "o.jpg", &other), None);
    let junk = samsung_file(&body, "MotionPhoto_Data", b"junkjunkjunk");
    assert_eq!(find_in(dir.path(), "j.jpg", &junk), None);
    let mut lying = file.clone();
    let at = lying.len() - 8;
    lying[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(find_in(dir.path(), "l.jpg", &lying), None);
}

#[test]
fn heif_and_avif_keep_the_clip_in_an_mpvd_box() {
    let dir = tempfile::tempdir().unwrap();
    let clip = fake_clip();
    let file = heif_file(&clip);
    let found = find_in(dir.path(), "a.heic", &file);
    assert_eq!(
        found,
        Some(MotionSource::Embedded {
            offset: (file.len() - clip.len()) as u64,
            len: clip.len() as u64,
        })
    );
    assert_eq!(find_in(dir.path(), "a.avif", &file), found);
    // Not a movie, an empty box, a box that claims more than the file holds.
    assert_eq!(
        find_in(dir.path(), "b.heic", &heif_file(b"0123456789abcdef")),
        None
    );
    assert_eq!(find_in(dir.path(), "c.heic", &heif_file(b"")), None);
    let mut cut = file.clone();
    cut.truncate(file.len() - 4);
    assert_eq!(find_in(dir.path(), "d.heic", &cut), None);
}

#[test]
fn an_iphone_photo_and_the_movie_beside_it_with_the_same_identifier_are_a_pair() {
    let dir = tempfile::tempdir().unwrap();
    let photo = jpeg(&[exif_with_apple_note(Some(ID))]);
    let path = write(dir.path(), "IMG_0001.jpg", &photo);
    assert_eq!(meta::read(&path).content_id.as_deref(), Some(ID));
    // No movie yet.
    assert_eq!(find_motion(&path, &meta::read(&path)), None);

    let movie = write(
        dir.path(),
        "IMG_0001.MOV",
        &movie_with_identifier(ID, false),
    );
    // A file system that ignores case finds it under whichever spelling comes first.
    let Some(MotionSource::Sidecar(found)) = find_motion(&path, &meta::read(&path)) else {
        panic!("no clip found");
    };
    assert!(
        found
            .to_string_lossy()
            .eq_ignore_ascii_case(&movie.to_string_lossy())
    );
    assert!(clip_belongs_to(&movie, &path));
    // A full-box `meta` (ISO) reads the same.
    std::fs::write(&movie, movie_with_identifier(ID, true)).unwrap();
    assert!(clip_belongs_to(&movie, &path));
}

#[test]
fn the_identifier_of_a_real_clip_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(
        dir.path(),
        "IMG_0002.jpg",
        &jpeg(&[exif_with_apple_note(Some(ID))]),
    );
    let movie = write(dir.path(), "IMG_0002.mov", REAL_MOVIE);
    assert_eq!(
        find_motion(&path, &meta::read(&path)),
        Some(MotionSource::Sidecar(movie))
    );
}

#[test]
fn another_identifier_or_none_is_no_pair() {
    let dir = tempfile::tempdir().unwrap();
    let write_photo =
        |name: &str, id: Option<&str>| write(dir.path(), name, &jpeg(&[exif_with_apple_note(id)]));
    let movie_for =
        |name: &str, id: &str| write(dir.path(), name, &movie_with_identifier(id, false));

    let photo = write_photo("a.jpg", Some(ID));
    movie_for("a.mov", "00000000-0000-0000-0000-000000000000");
    assert_eq!(find_motion(&photo, &meta::read(&photo)), None);

    let photo = write_photo("b.jpg", None);
    movie_for("b.mov", ID);
    assert_eq!(find_motion(&photo, &meta::read(&photo)), None);

    // A clip without an identifier, and one that is no movie.
    let photo = write_photo("c.jpg", Some(ID));
    write(
        dir.path(),
        "c.mov",
        &[fake_clip(), mp4_box(b"moov", b"")].concat(),
    );
    assert_eq!(find_motion(&photo, &meta::read(&photo)), None);
    let photo = write_photo("d.jpg", Some(ID));
    write(dir.path(), "d.mov", b"just text, no boxes in here");
    assert_eq!(find_motion(&photo, &meta::read(&photo)), None);
    // A movie of another name beside the photo.
    let photo = write_photo("e.jpg", Some(ID));
    movie_for("other.mov", ID);
    assert_eq!(find_motion(&photo, &meta::read(&photo)), None);
}

#[test]
fn damaged_files_give_nothing_and_never_panic() {
    let dir = tempfile::tempdir().unwrap();
    for (n, bytes) in [
        vec![],
        vec![0xFF, 0xD8],
        vec![0; 64],
        b"SEFT".to_vec(),
        [fake_clip(), vec![0xFF; 40]].concat(),
        [
            jpeg(&[xmp_packet(
                "GCamera:MicroVideo=\"1\" GCamera:MicroVideoOffset=\"99999999999999999999\"",
            )]),
            vec![1; 20],
        ]
        .concat(),
    ]
    .into_iter()
    .enumerate()
    {
        for name in ["j.jpg", "h.heic", "a.avif"] {
            let path = write(dir.path(), &format!("{n}{name}"), &bytes);
            assert_eq!(find_motion(&path, &meta::read(&path)), None, "{n} {name}");
        }
    }
    let missing = dir.path().join("missing.jpg");
    assert_eq!(find_motion(&missing, &ImageMeta::default()), None);
}

#[test]
fn only_the_photos_of_the_same_name_in_the_same_folder_can_own_a_movie() {
    let entries: Vec<PathBuf> = [
        "/p/IMG_1.heic",
        "/p/img_1.JPG",
        "/p/IMG_1.png",
        "/p/IMG_10.heic",
        "/q/IMG_1.heic",
        "/p/IMG_1.mov",
    ]
    .map(PathBuf::from)
    .into();
    assert_eq!(
        photos_beside(Path::new("/p/IMG_1.MOV"), &entries),
        [
            PathBuf::from("/p/IMG_1.heic"),
            PathBuf::from("/p/img_1.JPG")
        ]
    );
    assert!(photos_beside(Path::new("/p/IMG_1.mp4"), &entries).is_empty());
    assert!(photos_beside(Path::new("/p/none.mov"), &entries).is_empty());
}

#[test]
fn mpv_is_given_a_slice_of_the_photo_or_the_clip_file() {
    let embedded = MotionSource::Embedded {
        offset: 100,
        len: 50,
    };
    assert_eq!(
        embedded.url(Path::new("/p/a.jpg")),
        "slice://100-150@/p/a.jpg"
    );
    let sidecar = MotionSource::Sidecar(PathBuf::from("/p/a.mov"));
    assert_eq!(sidecar.url(Path::new("/p/a.jpg")), "/p/a.mov");
}

#[test]
fn the_photo_fixture_names_the_identifier_of_the_clip_fixture() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(
        dir.path(),
        "live.jpg",
        include_bytes!("../../../tests/fixtures/image/motion-live.jpg"),
    );
    assert_eq!(meta::read(&path).content_id.as_deref(), Some(ID));
}
