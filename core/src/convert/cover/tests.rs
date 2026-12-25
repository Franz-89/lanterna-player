use super::*;

/// A PNG of one black pixel.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0x60, 0x60, 0x60, 0x00,
    0x00, 0x00, 0x04, 0x00, 0x01, 0x27, 0x34, 0x27, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E,
    0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn decode(text: &str) -> Vec<u8> {
    let digit = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => panic!("{c}"),
    };
    let mut bytes = Vec::new();
    let (mut bits, mut count) = (0u32, 0);
    for c in text.bytes().take_while(|&c| c != b'=') {
        bits = bits << 6 | u32::from(digit(c));
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
        }
    }
    bytes
}

#[test]
fn base64_pads_to_four() {
    let expected = [
        ("", ""),
        ("f", "Zg=="),
        ("fo", "Zm8="),
        ("foo", "Zm9v"),
        ("foobar", "Zm9vYmFy"),
    ];
    for (plain, encoded) in expected {
        assert_eq!(base64(plain.as_bytes()), encoded);
    }
}

#[test]
fn the_picture_block_is_the_one_of_the_flac_format() {
    let (width, height) = dimensions(PNG);
    assert_eq!((width, height), (1, 1));
    let block = decode(&vorbis_picture(PNG, "image/png", width, height));
    let mut expected = vec![0, 0, 0, 3, 0, 0, 0, 9];
    expected.extend(b"image/png");
    // Description, width, height, depth, colours, length of the data.
    for field in [0, 1, 1, 24, 0, PNG.len() as u32] {
        expected.extend(field.to_be_bytes());
    }
    expected.extend(PNG);
    assert_eq!(block, expected);
}

#[test]
fn special_characters_are_escaped() {
    assert_eq!(
        metadata_file("a=b;c#d\\e\nf"),
        ";FFMETADATA1\nMETADATA_BLOCK_PICTURE=a\\=b\\;c\\#d\\\\e\\\nf\n"
    );
}

#[test]
fn a_jpeg_says_its_size_after_its_other_segments() {
    let jpeg = [
        0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x4A, 0x46, 0xFF, 0xC4, 0x00, 0x03, 0x00, 0xFF, 0xC2,
        0x00, 0x0B, 0x08, 0x01, 0x2C, 0x02, 0x58, 0x01,
    ];
    assert_eq!(dimensions(&jpeg), (600, 300));
    assert_eq!(dimensions(&jpeg[..9]), (0, 0));
    assert_eq!(dimensions(b"RIFF....WEBP"), (0, 0));
}

#[test]
fn each_format_keeps_the_pictures_it_can_hold() {
    use Format::*;
    let all = [Mp3, M4a, Flac, Alac, Opus, Ogg, Wav, Aiff];
    let kept = |codec| {
        all.into_iter()
            .filter(|&f| keeps(f, codec))
            .collect::<Vec<_>>()
    };
    assert_eq!(kept("mjpeg"), [Mp3, M4a, Flac, Alac, Opus, Ogg, Aiff]);
    assert_eq!(kept("png"), kept("mjpeg"));
    assert_eq!(kept("webp"), [Mp3, Flac, Opus, Ogg, Aiff]);
    assert_eq!(kept("gif"), [Mp3, Opus, Ogg, Aiff]);
    assert_eq!(kept("jpeg2000"), []);
}

#[test]
fn tag_lines_are_escaped() {
    let tags = [("a=b".into(), "c;d\r\n".into())];
    assert_eq!(metadata_lines(&tags), "a\\=b=c\\;d\\\r\\\n\n");
}

#[test]
fn what_is_remembered_of_the_pictures_stays_within_its_budget() {
    let pictures = Pictures::default();
    for n in 0..3 {
        pictures.remembered(vec![n; LIMIT as usize], "image/png");
        let held: usize = lock(&pictures.made).iter().map(|m| m.1.len()).sum();
        assert!(held > LIMIT as usize && held <= BUDGET, "{held}");
    }
}

#[test]
fn a_picture_taken_again_is_not_encoded_again() {
    let pictures = Pictures::default();
    let first = pictures.remembered(PNG.to_vec(), "image/png");
    assert!(Arc::ptr_eq(
        &first,
        &pictures.remembered(PNG.to_vec(), "image/png")
    ));
    for n in 0..REMEMBERED as u8 {
        pictures.remembered(vec![n], "image/png");
    }
    assert_eq!(lock(&pictures.made).len(), REMEMBERED);
    assert!(!Arc::ptr_eq(
        &first,
        &pictures.remembered(PNG.to_vec(), "image/png")
    ));
}

#[test]
fn chapters_are_sections_of_a_metadata_file() {
    let chapters = [
        Chapter {
            start: 0.0,
            title: Some("A=B".into()),
        },
        Chapter {
            start: 1.5,
            title: None,
        },
    ];
    assert_eq!(
        chapter_sections(&chapters, 3.0),
        "[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1500\ntitle=A\\=B\n\
         [CHAPTER]\nTIMEBASE=1/1000\nSTART=1500\nEND=3000\n"
    );
}
