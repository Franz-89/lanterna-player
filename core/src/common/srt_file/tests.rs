use super::*;

#[test]
fn srt_decoding() {
    assert_eq!(decode_srt(b"plain"), b"plain");
    assert_eq!(
        decode_srt(b"\xEF\xBB\xBFcaff\xC3\xA8"),
        "caff\u{e8}".as_bytes()
    );
    // Latin-1: 0xE8 is e-grave, 0xFC is u-umlaut.
    assert_eq!(decode_srt(b"caff\xE8 \xFC"), "caff\u{e8} \u{fc}".as_bytes());
    // A BOM followed by Latin-1 text still works.
    assert_eq!(decode_srt(b"\xEF\xBB\xBF\xE8"), "\u{e8}".as_bytes());
}

#[test]
fn srt_decoding_of_utf16_and_old_code_pages() {
    let utf16 = |text: &str, big: bool| -> Vec<u8> {
        let mut out = if big {
            vec![0xFE, 0xFF]
        } else {
            vec![0xFF, 0xFE]
        };
        for u in text.encode_utf16() {
            out.extend(if big {
                u.to_be_bytes()
            } else {
                u.to_le_bytes()
            });
        }
        out
    };
    assert_eq!(
        decode_srt(&utf16(
            "1\n00:00:01,000 --> 00:00:02,000\ncaff\u{e8} \u{43f}\u{440}\n",
            false
        )),
        "1\n00:00:01,000 --> 00:00:02,000\ncaff\u{e8} \u{43f}\u{440}\n".as_bytes()
    );
    assert_eq!(
        decode_srt(&utf16("caff\u{e8}", true)),
        "caff\u{e8}".as_bytes()
    );
    // Windows-1251: "Привет, мир!" and the 0x93/0x94 quotes shared with Windows-1252.
    let russian = b"\xCF\xF0\xE8\xE2\xE5\xF2, \xEC\xE8\xF0! \x93\xE4\xE0\x94";
    assert_eq!(
        String::from_utf8(decode_srt(russian)).unwrap(),
        "\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}, \u{43c}\u{438}\u{440}! \u{201c}\u{434}\u{430}\u{201d}"
    );
    // Windows-1252 keeps its punctuation, and an Italian sentence with accents stays Latin.
    assert_eq!(
        String::from_utf8(decode_srt(
            b"E' cos\xEC, perch\xE9 \x93s\xEC\x94 \x96 \xE0 \xF2"
        ))
        .unwrap(),
        "E' cos\u{ec}, perch\u{e9} \u{201c}s\u{ec}\u{201d} \u{2013} \u{e0} \u{f2}"
    );
    // Valid UTF-8 is never touched.
    assert_eq!(
        decode_srt("\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}".as_bytes()),
        "\u{41f}\u{440}\u{438}\u{432}\u{435}\u{442}".as_bytes()
    );
}

#[test]
fn srt_file_over_the_limit_is_refused_and_a_normal_one_is_read() {
    let dir = std::env::temp_dir().join(format!("lanterna-srt-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let small = dir.join("small.srt");
    std::fs::write(&small, b"1\n00:00:01,000 --> 00:00:02,000\nhi\n").unwrap();
    assert_eq!(read_srt_file(&small).unwrap().len(), 35);
    let big = dir.join("big.srt");
    std::fs::write(&big, vec![b'x'; MAX_SRT_BYTES as usize + 1]).unwrap();
    assert!(read_srt_file(&big).unwrap_err().contains("too large"));
    assert!(read_srt_file(&dir.join("missing.srt")).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
