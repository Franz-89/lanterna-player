//! Originals of 360° cameras unrolled into spheres, from lens pictures made here.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::{Duration, Instant};

use lanterna_core::convert::{
    Batch, Choice, Choices, Destination, Event, Failure, Format, Kind, MediaFacts, Quality, Reader,
    Refusal, Saved, Session, Size, Summary, Tools, folder_files,
};
use lanterna_core::engine::mpv::MpvLib;
use lanterna_core::speech::events::EventQueue;

use super::{LONGEST, tones, with_tools};

/// Side of a lens picture.
const SIDE: u32 = 256;
const FRAMES: u32 = 20;
/// The pictures of the two lenses: the background of the first grows by [`STEP`] at each frame.
const FRONT: u32 = 80;
const STEP: u32 = 5;
const BACK: u32 = 40;
const SQUARE: u32 = 230;

/// The trailer of an Insta360 camera that the alignment does not know: two circles that fill their
/// pictures, the first lens ahead.
fn trailer() -> Vec<u8> {
    let side = f64::from(SIDE);
    let (half, second) = (side / 2.0, side * 1.5);
    let calibration = format!(
        "2_{half}_{half}_{half}_0_0_90_{half}_{second}_{half}_0_0_90_{}_{SIDE}_1",
        2 * SIDE
    );
    let mut metadata = Vec::new();
    for (number, text) in [(2u8, "Insta360 Synthetic"), (5, calibration.as_str())] {
        metadata.extend([number << 3 | 2, text.len() as u8]);
        metadata.extend(text.as_bytes());
    }
    let mut trailer = metadata.clone();
    trailer.extend([1, 1]);
    trailer.extend((metadata.len() as u32).to_le_bytes());
    let length = trailer.len() as u32 + 72;
    trailer.extend([0; 32]);
    trailer.extend(length.to_le_bytes());
    trailer.extend(3u32.to_le_bytes());
    trailer.extend(b"8db42d694ccc418790edff439fe026bf");
    trailer
}

fn append_trailer(path: &Path) {
    let mut bytes = fs::read(path).unwrap();
    bytes.extend(trailer());
    fs::write(path, bytes).unwrap();
}

/// `count` gray PNG pictures one after the other: a background with a square around `square`.
fn pictures(path: &Path, count: u32, background: impl Fn(u32) -> u32, square: (u32, u32)) {
    let mut all = Vec::new();
    for n in 0..count {
        let pixels: Vec<u8> = (0..SIDE * SIDE)
            .map(|i| {
                let (x, y) = (i % SIDE, i / SIDE);
                let inside = x.abs_diff(square.0) < 16 && y.abs_diff(square.1) < 16;
                if inside {
                    SQUARE as u8
                } else {
                    background(n) as u8
                }
            })
            .collect();
        let mut encoder = png::Encoder::new(&mut all, SIDE, SIDE);
        encoder.set_color(png::ColorType::Grayscale);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&pixels).unwrap();
        writer.finish().unwrap();
    }
    fs::write(path, all).unwrap();
}

#[derive(Clone, Copy, PartialEq)]
enum Lie {
    Pair,
    Tracks,
    SideBySide,
}

/// An original with `count` frames at 29.97, its sound in the first file. Returns that file.
fn original(ffmpeg: &Path, dir: &Path, lie: Lie, ten_bit: bool, count: u32) -> PathBuf {
    let scratch = tempfile::tempdir().unwrap();
    let front = scratch.path().join("front");
    let back = scratch.path().join("back");
    // The square of the first lens is above its centre, that of the second to the right.
    pictures(
        &front,
        count,
        |n| FRONT + STEP * (n % 20),
        (SIDE / 2, SIDE / 4),
    );
    pictures(&back, count, |_| BACK, (3 * SIDE / 4, SIDE / 2));
    let sound = scratch.path().join("sound.wav");
    tones(&sound, 1 << 2);
    let pixels = if ten_bit { "yuv420p10le" } else { "yuv420p" };
    let make = |inputs: &[&Path], more: &[&str], output: &Path| {
        let mut command = Command::new(ffmpeg);
        command.args(["-nostdin", "-v", "error", "-y"]);
        for input in inputs {
            command.args(["-f", "image2pipe", "-framerate", "30000/1001", "-i"]);
            command.arg(input);
        }
        command.arg("-i").arg(&sound).args(more);
        command.args([
            "-c:v",
            "libsvtav1",
            "-preset",
            "11",
            "-crf",
            "8",
            "-pix_fmt",
            pixels,
        ]);
        command.args(["-c:a", "aac", "-f", "mp4"]).arg(output);
        assert!(command.status().unwrap().success(), "{output:?}");
        append_trailer(output);
    };
    let seconds = format!("{}", f64::from(count) * 1.001 / 30.0);
    let cut = ["-t", seconds.as_str()];
    let first = dir.join("VID_20990101_000000_00_001.insv");
    match lie {
        Lie::Pair => {
            make(
                &[&front],
                &["-map", "0:v", "-map", "1:a", cut[0], cut[1]],
                &first,
            );
            let second = dir.join("VID_20990101_000000_10_001.insv");
            make(&[&back], &["-map", "0:v", cut[0], cut[1]], &second);
        }
        Lie::Tracks => {
            let maps = ["-map", "0:v", "-map", "1:v", "-map", "2:a", cut[0], cut[1]];
            make(&[&front, &back], &maps, &first);
        }
        Lie::SideBySide => {
            let lrv = dir.join("LRV_20990101_000000_11_001.lrv");
            let maps = [
                "-filter_complex",
                "[0:v][1:v]hstack[v]",
                "-map",
                "[v]",
                "-map",
                "2:a",
                cut[0],
                cut[1],
            ];
            make(&[&front, &back], &maps, &lrv);
            return lrv;
        }
    }
    first
}

fn tools(ffmpeg: &Path, lib: &Arc<MpvLib>, cache: &Path) -> Tools {
    Tools {
        ffmpeg: Some(ffmpeg.to_path_buf()),
        mpv: Some(Arc::clone(lib)),
        cache_dir: cache.to_path_buf(),
    }
}

/// Converts `file` to a video of `format`; `cancel` stops it once it advances.
fn convert(
    ffmpeg: &Path,
    lib: &Arc<MpvLib>,
    file: &Path,
    format: Format,
    out: &Path,
    cancel: bool,
) -> Summary {
    let video = Choice {
        format,
        quality: Quality::High,
        size: Size::default(),
    };
    let choices = Choices {
        video,
        ..Choices::default()
    };
    let cache = tempfile::tempdir().unwrap();
    let tools = Arc::new(tools(ffmpeg, lib, cache.path()));
    let events = EventQueue::new();
    let files = vec![(file.to_path_buf(), Kind::Video)];
    let dest = Destination::Folder(out.to_path_buf());
    let batch = Batch::start(files, choices, dest, tools, Arc::clone(&events));
    let deadline = Instant::now() + LONGEST;
    loop {
        for event in events.take() {
            if let Event::Finished(summary) = event {
                return summary;
            }
        }
        if cancel && batch.progress().share > 0.0 {
            batch.cancel();
        }
        assert!(Instant::now() < deadline, "the batch does not end");
        thread::sleep(Duration::from_millis(5));
    }
}

fn facts(lib: &Arc<MpvLib>, path: &Path) -> MediaFacts {
    let mut reader = Reader::new(lib).unwrap();
    reader.media(path, &AtomicBool::new(false)).unwrap()
}

/// The frames of `path`, gray, and the time of each.
fn frames(ffmpeg: &Path, path: &Path, (width, height): (u32, u32)) -> (Vec<Vec<u8>>, Vec<f64>) {
    let made = Command::new(ffmpeg)
        .args(["-nostdin", "-v", "info", "-i"])
        .arg(path)
        .args([
            "-map",
            "0:v",
            "-fps_mode",
            "passthrough",
            "-vf",
            "showinfo,format=gray",
        ])
        .args(["-c:v", "png", "-f", "image2pipe", "pipe:1"])
        .output()
        .unwrap();
    assert!(made.status.success());
    let times = String::from_utf8_lossy(&made.stderr)
        .split("pts_time:")
        .skip(1)
        .map(|rest| {
            let time = rest.split_whitespace().next().unwrap();
            time.parse().unwrap()
        })
        .collect();
    let mut left = std::io::Cursor::new(made.stdout);
    let mut frames = Vec::new();
    while (left.position() as usize) < left.get_ref().len() {
        let mut reader = png::Decoder::new(&mut left).read_info().unwrap();
        assert_eq!((reader.info().width, reader.info().height), (width, height));
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut pixels).unwrap();
        reader.finish().unwrap();
        frames.push(pixels);
    }
    (frames, times)
}

/// The sphere made of `file` is of the size of its lenses, holds every frame at its time, shows
/// each lens in its direction, says that it is a sphere and has the sound.
fn check_sphere(ffmpeg: &Path, lib: &Arc<MpvLib>, file: &Path, format: Format) {
    let out = tempfile::tempdir().unwrap();
    let summary = convert(ffmpeg, lib, file, format, out.path(), false);
    assert_eq!(
        (summary.made.len(), summary.failed.len()),
        (1, 0),
        "{summary:?}"
    );
    let name = file.file_stem().unwrap().to_string_lossy();
    let extension = match format {
        Format::Mp4 => "mp4",
        Format::WebM => "webm",
        _ => "mkv",
    };
    let made = out.path().join(format!("{name}.{extension}"));

    let read = facts(lib, &made);
    let picture = read.media.video.as_ref().unwrap();
    assert_eq!((picture.width, picture.height), (2 * SIDE, SIDE));
    assert!(read.video_facts.spherical, "{read:?}");
    assert_eq!(read.media.audio.len(), 1);

    let (frames, times) = frames(ffmpeg, &made, (2 * SIDE, SIDE));
    assert_eq!(frames.len(), FRAMES as usize);
    for (n, time) in times.iter().enumerate() {
        let want = n as f64 * 1.001 / 30.0;
        assert!((time - want).abs() < 0.002, "frame {n} at {time}");
    }
    // By longitude from straight ahead and latitude, in degrees.
    let at = |frame: &Vec<u8>, lon: f64, lat: f64| {
        let x = ((lon / 360.0 + 0.5) * f64::from(2 * SIDE)) as usize;
        let y = ((0.5 - lat / 180.0) * f64::from(SIDE)) as usize;
        u32::from(frame[y * 2 * SIDE as usize + x.min(2 * SIDE as usize - 1)])
    };
    // What the same steps make of the grays of the pictures: the range may have changed.
    let near = |got: u32, want: u32| got.abs_diff(want) <= 6;
    for (n, frame) in frames.iter().enumerate() {
        let ahead = FRONT + STEP * n as u32;
        assert!(
            near(at(frame, 0.0, 0.0), ahead),
            "{n}: {}",
            at(frame, 0.0, 0.0)
        );
        assert!(
            near(at(frame, 179.0, 0.0), BACK),
            "{}",
            at(frame, 179.0, 0.0)
        );
        // The square of the first lens is 47.5° up, that of the second 47.5° to its right.
        assert!(
            near(at(frame, 0.0, 47.5), SQUARE),
            "{}",
            at(frame, 0.0, 47.5)
        );
        assert!(near(at(frame, 0.0, -47.5), ahead));
        assert!(
            near(at(frame, -132.5, 0.0), SQUARE),
            "{}",
            at(frame, -132.5, 0.0)
        );
        assert!(near(at(frame, 132.5, 0.0), BACK));
    }
}

#[test]
fn a_pair_of_camera_files_becomes_one_sphere() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let first = original(&ffmpeg, dir.path(), Lie::Pair, false, FRAMES);
        check_sphere(&ffmpeg, &lib, &first, Format::Mp4);
        check_sphere(&ffmpeg, &lib, &first, Format::Mkv);
    });
}

#[test]
fn camera_files_of_ten_bits_and_of_one_file_become_spheres() {
    with_tools(|ffmpeg, lib| {
        for (lie, ten_bit) in [(Lie::Tracks, true), (Lie::SideBySide, false)] {
            let dir = tempfile::tempdir().unwrap();
            let file = original(&ffmpeg, dir.path(), lie, ten_bit, FRAMES);
            check_sphere(&ffmpeg, &lib, &file, Format::Mp4);
            // SVT-AV1, which keeps the ten bits.
            if ten_bit {
                check_sphere(&ffmpeg, &lib, &file, Format::WebM);
            }
        }
    });
}

#[test]
fn a_camera_file_that_cannot_be_unrolled_is_refused() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let first = original(&ffmpeg, dir.path(), Lie::Pair, false, 4);
        let second = dir.path().join("VID_20990101_000000_10_001.insv");
        let out = tempfile::tempdir().unwrap();
        let refused = |file: &Path, format| {
            let summary = convert(&ffmpeg, &lib, file, format, out.path(), false);
            assert_eq!(summary.made.len(), 0, "{summary:?}");
            summary.failed[0].1.clone()
        };
        let camera = Failure::Refused(Refusal::Camera360);
        assert_eq!(refused(&first, Format::Gif), camera);

        fs::write(&second, b"not a video").unwrap();
        let why = refused(&first, Format::Mp4);
        assert!(
            matches!(why, Failure::Refused(Refusal::Unreadable(_))),
            "{why:?}"
        );

        fs::remove_file(&second).unwrap();
        let missing = Failure::Refused(Refusal::MissingLens);
        assert_eq!(refused(&first, Format::Mp4), missing);

        // With no trailer and no second track there is nothing to go by.
        let plain = dir.path().join("plain.insv");
        let bytes = fs::read(&first).unwrap();
        fs::write(&plain, &bytes[..bytes.len() - trailer().len()]).unwrap();
        assert_eq!(refused(&plain, Format::Mp4), camera);
    });
}

#[test]
fn a_second_file_that_cannot_be_decoded_fails_the_conversion() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let first = original(&ffmpeg, dir.path(), Lie::Pair, false, FRAMES);
        let second = dir.path().join("VID_20990101_000000_10_001.insv");
        // Its index stays, and says where pictures are that are no pictures.
        let mut bytes = fs::read(&second).unwrap();
        let data = bytes.windows(4).position(|w| w == b"mdat").unwrap() + 4;
        let length = u32::from_be_bytes(bytes[data - 8..data - 4].try_into().unwrap());
        bytes[data..data - 8 + length as usize].fill(0);
        fs::write(&second, bytes).unwrap();
        let out = tempfile::tempdir().unwrap();
        let summary = convert(&ffmpeg, &lib, &first, Format::Mp4, out.path(), false);
        assert_eq!(
            (summary.made.len(), summary.failed.len()),
            (0, 1),
            "{summary:?}"
        );
        assert_eq!(fs::read_dir(out.path()).unwrap().count(), 0);
    });
}

#[test]
fn a_cancelled_sphere_leaves_no_file() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let first = original(&ffmpeg, dir.path(), Lie::Pair, false, 900);
        let out = tempfile::tempdir().unwrap();
        let summary = convert(&ffmpeg, &lib, &first, Format::Mp4, out.path(), true);
        assert_eq!((summary.made.len(), summary.left), (0, 1), "{summary:?}");
        assert_eq!(fs::read_dir(out.path()).unwrap().count(), 0);
    });
}

#[test]
fn the_two_files_of_a_pair_are_one_entry() {
    with_tools(|ffmpeg, lib| {
        let dir = tempfile::tempdir().unwrap();
        let first = original(&ffmpeg, dir.path(), Lie::Pair, false, 4);
        let second = dir.path().join("VID_20990101_000000_10_001.insv");
        let listed: Vec<PathBuf> = folder_files(dir.path(), &[Kind::Video])
            .unwrap()
            .into_iter()
            .map(|(path, _)| path)
            .collect();
        assert_eq!(listed, std::slice::from_ref(&first));
        let cache = tempfile::tempdir().unwrap();
        for added in [
            vec![first.clone(), second.clone()],
            vec![second.clone(), first.clone()],
            vec![second.clone()],
        ] {
            let tools = tools(&ffmpeg, &lib, cache.path());
            let mut session = Session::new(tools, Saved::default());
            assert_eq!(session.add(&added).new, 1, "{added:?}");
            assert_eq!(session.add(std::slice::from_ref(&second)).new, 0);
        }
    });
}
