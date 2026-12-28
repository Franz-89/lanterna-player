//! `lanterna info` with the real libmpv, on files the tests make with the real `ffmpeg` (skipped
//! when one of the two is missing).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

#[allow(dead_code)]
#[path = "../../core/tests/common/heif.rs"]
mod heif;
#[allow(dead_code)]
#[path = "../../core/tests/common/mpv.rs"]
mod mpv;
#[allow(dead_code)]
#[path = "../../core/tests/common/paths.rs"]
mod paths;

/// The program, with the libmpv it is to use. On Windows it takes the one beside itself.
struct Program {
    path: PathBuf,
    libmpv: PathBuf,
}

impl Program {
    fn new(libmpv: PathBuf, scratch: &Path) -> Program {
        let built = PathBuf::from(env!("CARGO_BIN_EXE_lanterna-cli"));
        let path = if cfg!(windows) {
            let copy = scratch.join("lanterna-cli.exe");
            fs::copy(&built, &copy).unwrap();
            fs::copy(&libmpv, scratch.join("libmpv-2.dll")).unwrap();
            copy
        } else {
            built
        };
        Program { path, libmpv }
    }

    /// Runs `info` in `dir` with these arguments.
    fn info(&self, dir: &Path, args: &[&str]) -> Output {
        Command::new(&self.path)
            .arg("info")
            .args(args)
            .current_dir(dir)
            .env("LANTERNA_MPV_DLL", &self.libmpv)
            .output()
            .unwrap()
    }

    /// The document of `--json`, after the exit code it is to come with.
    #[track_caller]
    fn json(&self, dir: &Path, files: &[&str], code: i32) -> Value {
        let mut args = vec!["--json"];
        args.extend(files);
        let out = self.info(dir, &args);
        assert_eq!(out.status.code(), Some(code), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    #[track_caller]
    fn shown(&self, dir: &Path, files: &[&str]) -> String {
        let out = self.info(dir, files);
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    }
}

/// The name of the file an entry of the document is about.
fn name(entry: &Value) -> &str {
    let source = Path::new(entry["source"].as_str().unwrap());
    source.file_name().unwrap().to_str().unwrap()
}

/// Runs `body` with the program, a folder of its own and `ffmpeg`.
fn with_tools(body: impl FnOnce(Program, &Path, PathBuf) + Send + 'static) {
    let Some(ffmpeg) = paths::ffmpeg() else {
        return;
    };
    mpv::run_mpv(120, |libmpv| {
        let scratch = tempfile::tempdir().unwrap();
        let program = Program::new(libmpv, scratch.path());
        body(program, scratch.path(), ffmpeg);
    });
}

/// Runs `ffmpeg` in `dir`.
#[track_caller]
fn make(ffmpeg: &Path, dir: &Path, args: &str) {
    let out = Command::new(ffmpeg)
        .args(["-nostdin", "-v", "error", "-y"])
        .args(args.split_whitespace())
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args}: {out:?}");
}

/// A second of silence, 48 kHz mono.
fn silence(path: &Path) {
    let data = 96_000u32;
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + data).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    for field in [16, 0x0001_0001, 48_000, 96_000, 0x0010_0002_u32] {
        wav.extend(field.to_le_bytes());
    }
    wav.extend(b"data");
    wav.extend(data.to_le_bytes());
    wav.resize(wav.len() + data as usize, 0);
    fs::write(path, wav).unwrap();
}

/// A JPEG of 64 by 48 pixels.
fn jpeg(path: &Path) {
    let picture = image::RgbImage::from_pixel(64, 48, image::Rgb([200, 40, 40]));
    picture.save(path).unwrap();
}

/// A second of grey video frames of 320 by 240, 12 a second, as raw samples of `bytes` each.
fn frames(path: &Path, bytes: usize) {
    fs::write(path, vec![0x10; 320 * 240 * 3 / 2 * bytes * 12]).unwrap();
}

const RAW: &str = "-f rawvideo -s 320x240 -r 12";

#[test]
fn a_video_with_two_sounds_and_subtitles() {
    with_tools(|program, dir, ffmpeg| {
        frames(&dir.join("video.yuv"), 1);
        silence(&dir.join("sound.wav"));
        fs::write(
            dir.join("lines.srt"),
            "1\n00:00:00,000 --> 00:00:01,000\nSome words.\n",
        )
        .unwrap();
        fs::write(
            dir.join("chapters.txt"),
            ";FFMETADATA1\ntitle=The film\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=500\n\
             title=Intro\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=500\nEND=1000\ntitle=End\n",
        )
        .unwrap();
        make(
            &ffmpeg,
            dir,
            &format!(
                "{RAW} -pix_fmt yuv420p -i video.yuv -i sound.wav -i sound.wav -i lines.srt \
                 -f ffmetadata -i chapters.txt -map 0 -map 1 -map 2 -map 3 -map_metadata 4 \
                 -map_chapters 4 -c:v mjpeg -c:a aac -c:s srt -metadata:s:a:0 language=ita \
                 -metadata:s:a:1 language=eng -metadata:s:s:0 language=fre \
                 -disposition:a:0 default -disposition:a:1 0 film.mkv"
            ),
        );
        let said = program.json(dir, &["film.mkv"], 0);
        assert_eq!(said["failed"], json!([]));
        let film = &said["files"][0];
        assert!(film["source"].as_str().unwrap().ends_with("film.mkv"));
        assert!(Path::new(film["source"].as_str().unwrap()).is_absolute());
        assert_eq!(film["kind"], "video");
        assert_eq!(film["container"], "matroska");
        // The reader names the speakers of the track it opens alone: one channel is mono in both.
        for track in film["audio"].as_array().unwrap() {
            assert_eq!(
                (&track["channels"], &track["layout"]),
                (&json!(1), &json!("mono"))
            );
        }
        assert_eq!(film["title"], "The film");
        assert_eq!(
            film["bytes"],
            fs::metadata(dir.join("film.mkv")).unwrap().len()
        );
        assert!((0.9..1.2).contains(&film["duration"].as_f64().unwrap()));
        let video = &film["video"][0];
        assert_eq!(video["codec"], "mjpeg");
        assert_eq!(
            (&video["width"], &video["height"]),
            (&json!(320), &json!(240))
        );
        assert!((video["fps"].as_f64().unwrap() - 12.0).abs() < 0.001);
        assert_eq!(video["bit_depth"], 8);
        assert_eq!(video["hdr"], Value::Null);
        for (i, language) in ["ita", "eng"].into_iter().enumerate() {
            let audio = &film["audio"][i];
            assert_eq!(audio["track"], i + 1);
            assert_eq!(audio["codec"], "aac");
            assert_eq!(audio["language"], language);
            assert_eq!(audio["default"], i == 0);
            assert_eq!(audio["channels"], 1);
        }
        assert_eq!(film["subtitles"][0]["codec"], "subrip");
        assert_eq!(film["subtitles"][0]["language"], "fre");
        assert_eq!(film["subtitles"][0]["track"], 1);
        assert_eq!(film["chapters"][1]["title"], "End");
        assert_eq!(film["chapters"][1]["start"], 0.5);

        let shown = program.shown(dir, &["film.mkv"]);
        assert!(shown.starts_with("Container     Matroska\n"), "{shown}");
        for line in [
            "Duration      0:00:01",
            "Video 1       mjpeg",
            "320 \u{d7} 240, 12 fps, 8-bit",
            "Audio 2       aac, mono, 48000 Hz, eng",
            "Subtitles 1   subrip, fre",
            "Chapters      2",
        ] {
            assert!(shown.contains(line), "{line:?} in {shown}");
        }
    });
}

#[test]
fn an_hdr10_video() {
    with_tools(|program, dir, ffmpeg| {
        frames(&dir.join("video.yuv"), 2);
        make(
            &ffmpeg,
            dir,
            &format!(
                "{RAW} -pix_fmt yuv420p10le -i video.yuv -vf \
                 setparams=range=tv:colorspace=bt2020nc:color_primaries=bt2020:color_trc=smpte2084 \
                 -c:v libsvtav1 -preset 11 -svtav1-params lp=2 hdr.mp4"
            ),
        );
        let said = program.json(dir, &["hdr.mp4"], 0);
        let video = &said["files"][0]["video"][0];
        assert_eq!(said["files"][0]["container"], "mp4");
        assert_eq!(video["codec"], "av1");
        assert_eq!(video["bit_depth"], 10);
        assert_eq!(video["hdr"], "hdr10");
        assert_eq!(video["dolby_vision_profile"], Value::Null);
        assert!(program.shown(dir, &["hdr.mp4"]).contains("10-bit, HDR10"));
    });
}

#[test]
fn a_song_with_a_cover() {
    with_tools(|program, dir, ffmpeg| {
        silence(&dir.join("sound.wav"));
        jpeg(&dir.join("cover.jpg"));
        make(
            &ffmpeg,
            dir,
            "-i sound.wav -i cover.jpg -map 0 -map 1 -c:a aac -c:v copy \
             -disposition:v attached_pic -metadata title=Song song.m4a",
        );
        let said = program.json(dir, &["song.m4a"], 0);
        let song = &said["files"][0];
        assert_eq!(song["kind"], "audio");
        assert_eq!(song["cover"], true);
        assert_eq!(song["title"], "Song");
        assert_eq!(song["video"], json!([]));
        assert_eq!(song["audio"][0]["codec"], "aac");
    });
}

/// `jpeg` with an EXIF block that names a camera, a moment, an exposure and a place.
fn with_exif(jpeg: &[u8]) -> Vec<u8> {
    fn entry(tag: u16, kind: u16, count: u32, value: u32) -> [u8; 12] {
        let mut out = [0; 12];
        out[..2].copy_from_slice(&tag.to_le_bytes());
        out[2..4].copy_from_slice(&kind.to_le_bytes());
        out[4..8].copy_from_slice(&count.to_le_bytes());
        out[8..].copy_from_slice(&value.to_le_bytes());
        out
    }
    /// A folder of the TIFF at `at`, with the values that do not fit an entry after it.
    fn folder(at: u32, fields: &[(u16, u16, u32, Vec<u8>)]) -> Vec<u8> {
        let mut entries = Vec::new();
        let mut data: Vec<u8> = Vec::new();
        let data_at = at + 2 + 12 * fields.len() as u32 + 4;
        for (tag, kind, count, value) in fields {
            let held = if value.len() <= 4 {
                let mut short = value.clone();
                short.resize(4, 0);
                u32::from_le_bytes(short.try_into().unwrap())
            } else {
                let offset = data_at + data.len() as u32;
                data.extend(value);
                offset
            };
            entries.extend(entry(*tag, *kind, *count, held));
        }
        let mut out = (fields.len() as u16).to_le_bytes().to_vec();
        out.extend(entries);
        out.extend([0; 4]);
        out.extend(data);
        out
    }
    let text = |tag, value: &str| {
        let bytes = [value.as_bytes(), b"\0"].concat();
        (tag, 2, bytes.len() as u32, bytes)
    };
    let long = |tag, value: u32| (tag, 4, 1, value.to_le_bytes().to_vec());
    let rationals = |tag, values: &[(u32, u32)]| {
        let bytes: Vec<u8> = values
            .iter()
            .flat_map(|(n, d)| [n.to_le_bytes(), d.to_le_bytes()].concat())
            .collect();
        (tag, 5, values.len() as u32, bytes)
    };
    let first = |exif_at, gps_at| {
        folder(
            8,
            &[
                text(0x010F, "Lanterna"),
                text(0x0110, "Lanterna One"),
                long(0x8769, exif_at),
                long(0x8825, gps_at),
            ],
        )
    };
    let exif_at = 8 + first(0, 0).len() as u32;
    let exif = folder(
        exif_at,
        &[
            rationals(0x829A, &[(1, 250)]),
            rationals(0x829D, &[(28, 10)]),
            (0x8827, 3, 1, 200u16.to_le_bytes().to_vec()),
            text(0x9003, "2024:05:31 18:04:09"),
        ],
    );
    let gps_at = exif_at + exif.len() as u32;
    let gps = folder(
        gps_at,
        &[
            text(0x0001, "N"),
            rationals(0x0002, &[(67, 1), (41, 1), (5321, 100)]),
            text(0x0003, "E"),
            rationals(0x0004, &[(73, 1), (38, 1), (8867, 100)]),
        ],
    );
    let tiff = [
        b"II*\0".as_slice(),
        &8u32.to_le_bytes(),
        &first(exif_at, gps_at),
        &exif,
        &gps,
    ]
    .concat();
    let block = [b"Exif\0\0".as_slice(), &tiff].concat();
    let length = (block.len() as u16 + 2).to_be_bytes();
    [&jpeg[..2], &[0xFF, 0xE1], &length, &block, &jpeg[2..]].concat()
}

#[test]
fn a_photo_says_there_is_a_place_and_never_which() {
    with_tools(|program, dir, _| {
        jpeg(&dir.join("plain.jpg"));
        let plain = fs::read(dir.join("plain.jpg")).unwrap();
        fs::write(dir.join("photo.jpg"), with_exif(&plain)).unwrap();
        let said = program.json(dir, &["photo.jpg", "plain.jpg"], 0);
        let photo = &said["files"][0];
        assert_eq!(photo["kind"], "picture");
        assert_eq!(photo["format"], "jpeg");
        assert_eq!(
            (&photo["width"], &photo["height"]),
            (&json!(64), &json!(48))
        );
        assert_eq!(photo["camera_model"], "Lanterna One");
        assert_eq!(photo["taken"], "2024-05-31T18:04:09");
        assert_eq!(photo["exposure_seconds"], 0.004);
        assert_eq!(photo["f_number"], 2.8);
        assert_eq!(photo["iso"], 200);
        assert_eq!(photo["gps"], true);
        assert_eq!(photo["lens"], Value::Null);
        assert_eq!(said["files"][1]["gps"], false);
        assert_eq!(said["files"][1]["camera_model"], Value::Null);

        let both = program.info(dir, &["photo.jpg", "plain.jpg"]);
        let shown = String::from_utf8(both.stdout).unwrap();
        for line in [
            "photo.jpg\nFormat        JPEG\nDimensions    64 \u{d7} 48\n",
            "Camera        Lanterna One",
            "Exposure      1/250 s \u{b7} f/2.8 \u{b7} ISO 200",
            "Location      saved in the photo",
            "\n\nplain.jpg\n",
        ] {
            assert!(shown.contains(line), "{line:?} in {shown}");
        }
        // Not a figure of the place in any output.
        let document = said.to_string();
        let said = String::from_utf8(both.stderr).unwrap();
        for output in [&shown, &document, &said] {
            for figure in ["67\u{b0}", "67.6", "73.6", "5321", "53.21", "88.67"] {
                assert!(!output.contains(figure), "{figure} in {output}");
            }
        }
    });
}

#[test]
fn a_heic_has_its_size() {
    with_tools(|program, dir, _| {
        let turned = heif::Turned {
            left_turns: 1,
            mirror: None,
        };
        let file = heif::heif(heif::Codec::Hevc, true, turned);
        fs::write(dir.join("photo.heic"), file).unwrap();
        let said = program.json(dir, &["photo.heic"], 0);
        let photo = &said["files"][0];
        assert_eq!(photo["format"], "heif");
        // Upright: the file turns it a quarter.
        let (width, height) = heif::STORED;
        assert_eq!(photo["width"], height);
        assert_eq!(photo["height"], width);
    });
}

#[test]
fn what_cannot_be_described_is_told_and_the_rest_is_described() {
    with_tools(|program, dir, _| {
        jpeg(&dir.join("photo.jpg"));
        fs::create_dir(dir.join("folder")).unwrap();
        fs::write(dir.join("notes.txt"), "Some words.\n").unwrap();
        fs::write(dir.join("cube.stl"), "solid cube\nendsolid cube\n").unwrap();
        let files = ["folder", "notes.txt", "photo.jpg", "cube.stl"];
        let said = program.json(dir, &files, 1);
        assert_eq!(said["files"].as_array().unwrap().len(), 1);
        assert_eq!(name(&said["files"][0]), "photo.jpg");
        let failed: Vec<_> = said["failed"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| (name(f), f["reason"].as_str().unwrap()))
            .collect();
        assert_eq!(
            failed,
            [
                ("folder", "folder"),
                ("notes.txt", "convert_unreadable"),
                ("cube.stl", "model"),
            ]
        );
        let out = program.info(dir, &["folder"]);
        assert_eq!(out.status.code(), Some(1));
        let told = String::from_utf8(out.stderr).unwrap();
        assert!(told.contains("info wants files"), "{told}");

        let gone = program.info(dir, &["photo.jpg", "gone.mkv"]);
        assert_eq!(gone.status.code(), Some(2), "{gone:?}");
        assert_eq!(gone.stdout, b"");
    });
}

/// As a terminal does on Ctrl+C, while the command is held by a pipe nobody reads.
#[cfg(unix)]
#[test]
fn ctrl_c_stops_between_files_and_leaves_one_document() {
    use std::io::{BufRead, BufReader, Read};
    use std::process::Stdio;
    use std::time::Duration;

    let scratch = tempfile::tempdir().unwrap();
    // Each folder is a line on standard error: far more than a pipe holds.
    let folders = 5000;
    let mut command = Command::new(env!("CARGO_BIN_EXE_lanterna-cli"));
    command
        .args(["info", "--json"])
        .args(std::iter::repeat_n(".", folders))
        .current_dir(scratch.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    // Read all along: the document can be more than a pipe holds, and the command would wait for a
    // reader while the test waits for the command.
    let mut document = child.stdout.take().unwrap();
    let document = std::thread::spawn(move || {
        let mut text = String::new();
        document.read_to_string(&mut text).map(|_| text)
    });
    let mut said = BufReader::new(child.stderr.take().unwrap());
    let mut first = String::new();
    said.read_line(&mut first).unwrap();
    let pid = child.id().to_string();
    let killed = Command::new("kill").args(["-INT", &pid]).status().unwrap();
    assert!(killed.success());
    std::thread::sleep(Duration::from_millis(300));
    said.read_to_string(&mut first).unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(130));
    let document = document.join().unwrap().unwrap();
    let document: Value = serde_json::from_str(&document).unwrap();
    let failed = document["failed"].as_array().unwrap().len();
    assert!(failed > 0 && failed < folders, "{failed}");
    assert_eq!(document["files"], json!([]));
}
