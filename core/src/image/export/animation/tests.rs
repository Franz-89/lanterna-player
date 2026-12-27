//! The animations made are read back by decoders other than the ones that write them: `gif` for a
//! GIF, `image-webp` for a WebP.

use std::cell::Cell;
use std::fs::{self, File};
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::{convert_animation, is_kept};
use crate::convert::{Choice, Failure, Format, Loss, Quality, Refusal, Size};
use crate::image::export::tests::{ffmpeg, icc, with_png_chunk, with_profile};
use crate::image::export::{Encoders, PictureReader, picture_facts, will_lose, write};

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const CLEAR: [u8; 4] = [0; 4];
const PALETTE: [u8; 12] = [255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0];
/// The index of `PALETTE` the test GIFs leave transparent.
const HOLE: u8 = 3;

/// One frame of a test file: the rectangle it covers, its pixels and how it is shown.
struct Frame {
    at: (u32, u32),
    size: (u32, u32),
    colour: [u8; 4],
    delay: (u16, u16),
    dispose: png::DisposeOp,
    blend: png::BlendOp,
}

fn frame(colour: [u8; 4], delay: (u16, u16)) -> Frame {
    Frame {
        at: (0, 0),
        size: (8, 6),
        colour,
        delay,
        dispose: png::DisposeOp::None,
        blend: png::BlendOp::Source,
    }
}

fn apng(path: &Path, (width, height): (u32, u32), plays: u32, frames: &[Frame]) {
    let mut encoder = png::Encoder::new(File::create(path).unwrap(), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_animated(frames.len() as u32, plays).unwrap();
    let mut writer = encoder.write_header().unwrap();
    for frame in frames {
        writer.reset_frame_position().unwrap();
        writer
            .set_frame_dimension(frame.size.0, frame.size.1)
            .unwrap();
        writer.set_frame_position(frame.at.0, frame.at.1).unwrap();
        writer
            .set_frame_delay(frame.delay.0, frame.delay.1)
            .unwrap();
        writer.set_dispose_op(frame.dispose).unwrap();
        writer.set_blend_op(frame.blend).unwrap();
        let pixels = (frame.size.0 * frame.size.1) as usize;
        writer
            .write_image_data(&frame.colour.repeat(pixels))
            .unwrap();
    }
    writer.finish().unwrap();
}

/// A GIF frame: rectangle, colour index, hundredths of a second and disposal.
type GifFrame = ([u16; 4], u8, u16, ::gif::DisposalMethod);

fn gif_bytes(
    width: u16,
    height: u16,
    repeat: Option<::gif::Repeat>,
    frames: &[GifFrame],
) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut encoder = ::gif::Encoder::new(&mut out, width, height, &PALETTE).unwrap();
        if let Some(repeat) = repeat {
            encoder.set_repeat(repeat).unwrap();
        }
        for &([left, top, w, h], index, delay, dispose) in frames {
            encoder
                .write_frame(&::gif::Frame {
                    left,
                    top,
                    width: w,
                    height: h,
                    delay,
                    dispose,
                    transparent: Some(HOLE),
                    buffer: vec![index; usize::from(w) * usize::from(h)].into(),
                    ..Default::default()
                })
                .unwrap();
        }
    }
    out
}

/// A frame read back: how long it lasts, in the units of its file, and the canvas as RGBA.
type Shown = (u32, Vec<u8>);

fn read_webp(path: &Path) -> (image_webp::LoopCount, Vec<Shown>) {
    let file = BufReader::new(File::open(path).unwrap());
    let mut decoder = image_webp::WebPDecoder::new(file).unwrap();
    assert!(decoder.is_animated());
    let mut buffer = vec![0; decoder.output_buffer_size().unwrap()];
    let alpha = decoder.has_alpha();
    let frames = (0..decoder.num_frames())
        .map(|_| {
            let lasts = decoder.read_frame(&mut buffer).unwrap();
            let rgba = if alpha {
                buffer.clone()
            } else {
                buffer
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .flat_map(|p| [p[0], p[1], p[2], 255])
                    .collect()
            };
            (lasts, rgba)
        })
        .collect();
    (decoder.loop_count(), frames)
}

/// The frames of a GIF as a browser draws them.
fn read_gif(path: &Path) -> (::gif::Repeat, Vec<Shown>) {
    let mut options = ::gif::DecodeOptions::new();
    options.set_color_output(::gif::ColorOutput::RGBA);
    let mut decoder = options
        .read_info(BufReader::new(File::open(path).unwrap()))
        .unwrap();
    let width = usize::from(decoder.width());
    let mut canvas = vec![0; width * usize::from(decoder.height()) * 4];
    let mut frames = Vec::new();
    while let Some(frame) = decoder.read_next_frame().unwrap() {
        let (left, top) = (usize::from(frame.left), usize::from(frame.top));
        let w = usize::from(frame.width);
        for (y, row) in frame.buffer.chunks_exact(w * 4).enumerate() {
            for (x, pixel) in row.as_chunks::<4>().0.iter().enumerate() {
                if pixel[3] > 0 {
                    canvas[((top + y) * width + left + x) * 4..][..4].copy_from_slice(pixel);
                }
            }
        }
        frames.push((u32::from(frame.delay), canvas.clone()));
        assert_ne!(frame.dispose, ::gif::DisposalMethod::Previous);
        if frame.dispose == ::gif::DisposalMethod::Background {
            for y in 0..usize::from(frame.height) {
                canvas[((top + y) * width + left) * 4..][..w * 4].fill(0);
            }
        }
    }
    (decoder.repeat(), frames)
}

fn lasts(frames: &[Shown]) -> Vec<u32> {
    frames.iter().map(|(lasts, _)| *lasts).collect()
}

/// Times the tests of what is drawn over what are larger than 8x6: WebP is lossy, and blurs the
/// colours of pixels side by side.
const LARGER: u32 = 8;

/// The pixel in the middle of the square at `x`, `y` of a canvas of 8x6 squares is near `colour`.
#[track_caller]
fn near(frames: &[Shown], frame: usize, (x, y): (usize, usize), colour: [u8; 4]) {
    let side = (frames[frame].1.len() / (8 * 6 * 4)).isqrt();
    let at = (y * side + side / 2) * 8 * side + x * side + side / 2;
    let got = &frames[frame].1[at * 4..][..4];
    let close = if colour[3] == 0 {
        got[3] == 0
    } else {
        got.iter().zip(colour).all(|(g, c)| g.abs_diff(c) <= 40)
    };
    assert!(close, "frame {frame} at {x},{y}: {got:?}, not {colour:?}");
}

struct Bench(tempfile::TempDir);

impl Bench {
    fn new() -> Bench {
        Bench(tempfile::tempdir().unwrap())
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn bytes(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.path(name);
        fs::write(&path, bytes).unwrap();
        path
    }
}

fn choice(format: Format) -> Choice {
    Choice {
        format,
        quality: Quality::High,
        size: Default::default(),
    }
}

fn convert(from: &Path, format: Format, to: &Path) -> Result<Vec<Loss>, Failure> {
    let cancel = AtomicBool::new(false);
    convert_animation(from, choice(format), to, &cancel, &|_| {})
}

#[test]
fn durations_and_loops_stay() {
    let bench = Bench::new();
    let from = bench.path("a.png");
    let thirds = [
        frame(RED, (1, 30)),
        frame(GREEN, (1, 30)),
        frame(BLUE, (1, 30)),
    ];
    apng(&from, (8, 6), 3, &thirds);
    let webp = bench.path("a.webp");
    assert_eq!(convert(&from, Format::WebP, &webp), Ok(Vec::new()));
    let (loops, frames) = read_webp(&webp);
    assert_eq!(loops, image_webp::LoopCount::Times(3.try_into().unwrap()));
    // The rounding is of the time since the start: 100 ms in all.
    assert_eq!(lasts(&frames), [33, 34, 33]);
    near(&frames, 1, (3, 3), GREEN);

    let gif = bench.path("a.gif");
    assert_eq!(convert(&from, Format::Gif, &gif), Ok(Vec::new()));
    let (repeat, frames) = read_gif(&gif);
    // A GIF counts the passes after the first.
    assert_eq!(repeat, ::gif::Repeat::Finite(2));
    assert_eq!(lasts(&frames), [3, 4, 3]);
    assert_eq!(frames[2].1[..4], BLUE);

    use ::gif::DisposalMethod::Keep;
    let full = [0, 0, 8, 6];
    let frames_of = |delays: &[u16]| -> Vec<GifFrame> {
        delays
            .iter()
            .enumerate()
            .map(|(i, &delay)| (full, (i % 3) as u8, delay, Keep))
            .collect()
    };
    for (repeat, loops) in [
        (
            Some(::gif::Repeat::Infinite),
            image_webp::LoopCount::Forever,
        ),
        (None, image_webp::LoopCount::Times(1.try_into().unwrap())),
    ] {
        // A browser shows delays of 0 and 1 hundredths as 10.
        let from = bench.bytes(
            "b.gif",
            &gif_bytes(8, 6, repeat, &frames_of(&[5, 0, 1, 100])),
        );
        let to = bench.path("b.webp");
        assert_eq!(convert(&from, Format::WebP, &to), Ok(Vec::new()));
        let (got, frames) = read_webp(&to);
        assert_eq!(got, loops);
        assert_eq!(lasts(&frames), [50, 100, 100, 1000]);
    }
}

#[test]
fn rounding_does_not_add_up() {
    let bench = Bench::new();
    let from = bench.path("a.png");
    let frames: Vec<Frame> = (0..100)
        .map(|i| frame([RED, GREEN, BLUE][i % 3], (1, 60)))
        .collect();
    apng(&from, (8, 6), 0, &frames);
    let to = bench.path("a.gif");
    convert(&from, Format::Gif, &to).unwrap();
    let (repeat, frames) = read_gif(&to);
    assert_eq!(repeat, ::gif::Repeat::Infinite);
    // 100 frames of a sixtieth are 1.667 s; a frame of one hundredth would be slowed to ten.
    assert_eq!(lasts(&frames).iter().sum::<u32>(), 167);
    assert!(lasts(&frames).iter().all(|&cs| cs >= 2));
    // The last picture is there.
    assert_eq!(frames.last().unwrap().1[..4], [RED, GREEN, BLUE][99 % 3]);

    let to = bench.path("a.webp");
    convert(&from, Format::WebP, &to).unwrap();
    let (_, frames) = read_webp(&to);
    assert_eq!(frames.len(), 100);
    assert_eq!(lasts(&frames).iter().sum::<u32>(), 1667);
}

#[test]
fn frames_that_change_nothing_make_the_one_before_last_longer() {
    let bench = Bench::new();
    let from = bench.path("a.png");
    apng(
        &from,
        (8, 6),
        0,
        &[
            frame(RED, (1, 10)),
            frame(RED, (1, 10)),
            frame(GREEN, (1, 10)),
        ],
    );
    let to = bench.path("a.webp");
    convert(&from, Format::WebP, &to).unwrap();
    assert_eq!(lasts(&read_webp(&to).1), [200, 100]);
}

#[test]
fn partial_frames_are_drawn_over_the_previous_ones() {
    let bench = Bench::new();
    let from = bench.path("a.png");
    let part = |(x, y): (u32, u32), colour, dispose, blend| Frame {
        at: (x * LARGER, y * LARGER),
        size: (3 * LARGER, 3 * LARGER),
        dispose,
        blend,
        ..frame(colour, (1, 10))
    };
    use png::BlendOp::{Over, Source};
    use png::DisposeOp::{Background, None as Keep, Previous};
    apng(
        &from,
        (8 * LARGER, 6 * LARGER),
        0,
        &[
            Frame {
                size: (8 * LARGER, 6 * LARGER),
                ..frame(RED, (1, 10))
            },
            part((1, 1), GREEN, Previous, Source),
            // The red is back where the green was.
            part((5, 3), BLUE, Background, Over),
            // What was blue is now a hole.
            part((0, 0), GREEN, Keep, Over),
            // A transparent rectangle that replaces makes a hole; one blended over changes nothing.
            part((1, 3), CLEAR, Keep, Source),
            part((0, 0), CLEAR, Keep, Over),
        ],
    );
    for format in [Format::WebP, Format::Gif] {
        let to = bench.path("out");
        assert_eq!(convert(&from, format, &to), Ok(Vec::new()), "{format:?}");
        let frames = match format {
            Format::Gif => read_gif(&to).1,
            _ => read_webp(&to).1,
        };
        near(&frames, 1, (2, 2), GREEN);
        near(&frames, 1, (6, 4), RED);
        near(&frames, 2, (2, 2), RED);
        near(&frames, 2, (6, 4), BLUE);
        near(&frames, 3, (6, 4), CLEAR);
        near(&frames, 3, (1, 1), GREEN);
        near(&frames, 3, (4, 4), RED);
        near(&frames, 4, (2, 4), CLEAR);
        near(&frames, 4, (1, 1), GREEN);
        near(&frames, 4, (6, 4), CLEAR);
        // The last one changes nothing, and its time goes to the one before.
        assert_eq!(frames.len(), 5, "{format:?}");
    }
}

#[test]
fn the_frames_of_a_gif_are_disposed_and_clipped() {
    use ::gif::DisposalMethod::{Background, Keep, Previous};
    let bench = Bench::new();
    let from = bench.bytes(
        "a.gif",
        &gif_bytes(
            8 * LARGER as u16,
            6 * LARGER as u16,
            Some(::gif::Repeat::Infinite),
            &[
                ([0, 0, 8, 6], 0, 10, Keep),
                ([1, 1, 3, 3], 1, 10, Previous),
                // Past the canvas on two sides.
                ([6, 4, 5, 5], 2, 10, Background),
                ([0, 0, 2, 2], 1, 10, Keep),
                ([0, 0, 2, 2], HOLE, 10, Keep),
                ([3, 0, 2, 2], 2, 10, Keep),
            ]
            .map(|(area, index, delay, dispose)| {
                (area.map(|v| v * LARGER as u16), index, delay, dispose)
            }),
        ),
    );
    let to = bench.path("a.webp");
    assert_eq!(convert(&from, Format::WebP, &to), Ok(Vec::new()));
    let (_, frames) = read_webp(&to);
    near(&frames, 1, (2, 2), GREEN);
    near(&frames, 2, (2, 2), RED);
    near(&frames, 2, (7, 5), BLUE);
    near(&frames, 3, (7, 5), CLEAR);
    near(&frames, 3, (0, 0), GREEN);
    near(&frames, 4, (3, 0), BLUE);
    assert_eq!(lasts(&frames), [100, 100, 100, 200, 100]);
}

#[test]
fn an_animated_webp_is_read() {
    let bench = Bench::new();
    let from = bench.path("a.png");
    apng(
        &from,
        (8, 6),
        2,
        &[frame(RED, (7, 100)), frame(CLEAR, (9, 100))],
    );
    let webp = bench.path("a.webp");
    convert(&from, Format::WebP, &webp).unwrap();
    assert!(is_kept(&webp, Format::Gif));
    let gif = bench.path("a.gif");
    assert_eq!(convert(&webp, Format::Gif, &gif), Ok(Vec::new()));
    let (repeat, frames) = read_gif(&gif);
    assert_eq!(repeat, ::gif::Repeat::Finite(1));
    assert_eq!(lasts(&frames), [7, 9]);
    near(&frames, 0, (4, 4), RED);
    near(&frames, 1, (4, 4), CLEAR);
    // Made again, as at the levels under High.
    let again = bench.path("b.webp");
    convert(&webp, Format::WebP, &again).unwrap();
    assert_eq!(lasts(&read_webp(&again).1), [70, 90]);
}

#[test]
fn what_is_neither_opaque_nor_gone_is_a_loss_in_a_gif() {
    let bench = Bench::new();
    let from = bench.path("a.png");
    for (alpha, lost) in [
        (128, vec![Loss::Transparency]),
        // Nobody sees it.
        (252, Vec::new()),
    ] {
        let soft = [0, 0, 255, alpha];
        apng(
            &from,
            (8, 6),
            0,
            &[frame(RED, (1, 10)), frame(soft, (1, 10))],
        );
        assert_eq!(convert(&from, Format::Gif, &bench.path("a.gif")), Ok(lost));
        assert_eq!(
            convert(&from, Format::WebP, &bench.path("a.webp")),
            Ok(Vec::new())
        );
    }
}

#[test]
fn an_animation_to_jpg_gives_the_first_frame_and_says_so() {
    let bench = Bench::new();
    let from = bench.path("a.png");
    apng(
        &from,
        (8, 6),
        0,
        &[frame(RED, (1, 10)), frame(BLUE, (1, 10))],
    );
    let facts = picture_facts(&from).unwrap();
    assert!(will_lose(&facts, Format::Jpg).contains(&Loss::Animation));
    for kept in [Format::Gif, Format::WebP] {
        assert!(!will_lose(&facts, kept).contains(&Loss::Animation));
        assert!(is_kept(&from, kept));
    }
    assert!(!is_kept(&from, Format::Jpg));
    let cancel = AtomicBool::new(false);
    let mut reader = PictureReader::new(None, &bench.path("cache"));
    let picture = reader.read(&from, &cancel).unwrap();
    let to = bench.path("a.jpg");
    let lost = write(
        &picture,
        choice(Format::Jpg),
        &Encoders::default(),
        &to,
        &cancel,
    );
    assert_eq!(lost, Ok(vec![Loss::Animation]));
    let made = image::open(&to).unwrap().to_rgb8();
    let [r, g, b] = made.get_pixel(3, 3).0;
    assert!(r > 240 && g < 16 && b < 16, "{r} {g} {b}");
}

/// Such a file is converted as any still picture, to the same bytes as before.
#[test]
fn a_still_in_a_format_that_can_move_is_not_an_animation() {
    let bench = Bench::new();
    let png = bench.path("one.png");
    apng(&png, (8, 6), 0, &[frame(RED, (1, 10))]);
    assert!(!is_kept(&png, Format::WebP));
    let gif = bench.bytes(
        "one.gif",
        &gif_bytes(
            8,
            6,
            None,
            &[([0, 0, 8, 6], 0, 10, ::gif::DisposalMethod::Keep)],
        ),
    );
    assert!(!is_kept(&gif, Format::WebP));
    let cancel = AtomicBool::new(false);
    let mut reader = PictureReader::new(None, &bench.path("cache"));
    let picture = reader.read(&png, &cancel).unwrap();
    let webp = bench.path("still.webp");
    write(
        &picture,
        choice(Format::WebP),
        &Encoders::default(),
        &webp,
        &cancel,
    )
    .unwrap();
    assert!(!is_kept(&webp, Format::Gif));
}

#[test]
fn two_thousand_frames_are_all_there() {
    use ::gif::DisposalMethod::Keep;
    let bench = Bench::new();
    let frames: Vec<GifFrame> = (0..2000)
        .map(|i| ([(i % 7) as u16, 0, 2, 2], (i % 3) as u8, 2, Keep))
        .collect();
    let from = bench.bytes(
        "a.gif",
        &gif_bytes(8, 6, Some(::gif::Repeat::Infinite), &frames),
    );
    let done = Cell::new(0.0f32);
    let to = bench.path("a.webp");
    let cancel = AtomicBool::new(false);
    convert_animation(&from, choice(Format::WebP), &to, &cancel, &|part| {
        assert!(part >= done.get() && part <= 1.0);
        done.set(part);
    })
    .unwrap();
    assert_eq!(done.get(), 1.0);
    let (_, made) = read_webp(&to);
    assert_eq!(made.len(), 2000);
    assert_eq!(lasts(&made).iter().sum::<u32>(), 40_000);
}

/// Grain that takes long to encode.
fn noise(path: &Path, width: u16, height: u16, frames: u32) {
    let file = File::create(path).unwrap();
    let mut encoder = ::gif::Encoder::new(file, width, height, &[]).unwrap();
    encoder.set_repeat(::gif::Repeat::Infinite).unwrap();
    let palette: Vec<u8> = (0..=255u8)
        .flat_map(|v| [v, v.wrapping_mul(7), 255 - v])
        .collect();
    let mut state = 1u32;
    for _ in 0..frames {
        let buffer: Vec<u8> = (0..usize::from(width) * usize::from(height))
            .map(|_| {
                state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (state >> 24) as u8
            })
            .collect();
        encoder
            .write_frame(&::gif::Frame {
                width,
                height,
                delay: 4,
                palette: Some(palette.clone()),
                buffer: buffer.into(),
                ..Default::default()
            })
            .unwrap();
    }
}

#[test]
fn a_cancel_ends_in_the_middle_of_an_animation() {
    let bench = Bench::new();
    let from = bench.path("a.gif");
    noise(&from, 800, 600, 8);
    let webp = bench.path("a.webp");
    convert(&from, Format::WebP, &webp).unwrap();
    for (from, format) in [(&from, Format::WebP), (&webp, Format::Gif)] {
        // After the first frames, at several places of the next one.
        for wait in [0, 30, 100] {
            let cancel = AtomicBool::new(false);
            let started = AtomicBool::new(false);
            let (got, took) = std::thread::scope(|scope| {
                let work = scope.spawn(|| {
                    let to = bench.path("out");
                    convert_animation(from, choice(format), &to, &cancel, &|part| {
                        started.fetch_or(part > 0.25, Ordering::Relaxed);
                    })
                });
                while !started.load(Ordering::Relaxed) && !work.is_finished() {
                    std::thread::sleep(Duration::from_millis(1));
                }
                std::thread::sleep(Duration::from_millis(wait));
                let began = Instant::now();
                cancel.store(true, Ordering::Relaxed);
                (work.join().unwrap(), began.elapsed())
            });
            assert_eq!(got, Err(Failure::Cancelled), "{format:?} {wait}");
            assert!(took < Duration::from_millis(500), "{format:?} {took:?}");
        }
    }
}

/// The reason an animation is not converted.
fn refused(bench: &Bench, name: &str, bytes: &[u8], format: Format) -> Refusal {
    let from = bench.bytes(name, bytes);
    match convert(&from, format, &bench.path("out")) {
        Err(Failure::Refused(why)) => why,
        other => panic!("{name}: {other:?}"),
    }
}

fn cut_short() -> Refusal {
    Refusal::Unreadable("the file is cut short".into())
}

#[test]
fn broken_and_hostile_files_are_refused() {
    use ::gif::DisposalMethod::Keep;
    let bench = Bench::new();
    let two = [([0, 0, 8, 6], 0, 10, Keep), ([0, 0, 8, 6], 1, 10, Keep)];
    let good = gif_bytes(8, 6, None, &two);

    // A canvas of 65535x65535 that a tiny file announces.
    let mut huge = good.clone();
    huge[6..10].copy_from_slice(&[0xFF; 4]);
    for format in [Format::Gif, Format::WebP] {
        let why = refused(&bench, "huge.gif", &huge, format);
        assert!(matches!(why, Refusal::Unreadable(_)), "{why:?}");
    }
    // A frame of that size on a small canvas: the width and height of the second descriptor.
    let descriptors: Vec<usize> = (0..good.len() - 9)
        .filter(|&i| good[i..].starts_with(&[0x2C, 0, 0, 0, 0, 8, 0, 6, 0]))
        .collect();
    assert_eq!(descriptors.len(), 2);
    let mut wide = good.clone();
    wide[descriptors[1] + 5..][..4].copy_from_slice(&[0xFF; 4]);
    let why = refused(&bench, "wide.gif", &wide, Format::WebP);
    assert_eq!(
        why,
        Refusal::Unreadable("a frame is far larger than the animation".into())
    );
    // Cut in the data of the second frame.
    let cut = &good[..descriptors[1] + 12];
    let why = refused(&bench, "cut.gif", cut, Format::WebP);
    assert_eq!(why, cut_short());

    let png = bench.path("a.png");
    apng(
        &png,
        (8, 6),
        0,
        &[frame(RED, (1, 10)), frame(BLUE, (1, 10))],
    );
    let good = fs::read(&png).unwrap();
    let why = refused(&bench, "cut.png", &good[..good.len() - 20], Format::Gif);
    assert_eq!(why, cut_short());

    let webp = bench.path("a.webp");
    convert(&png, Format::WebP, &webp).unwrap();
    let good = fs::read(&webp).unwrap();
    let why = refused(&bench, "cut.webp", &good[..good.len() - 20], Format::Gif);
    assert_eq!(why, cut_short());
    // Said to move, with no frame.
    let empty = &good[..30 + 14];
    let mut empty = empty.to_vec();
    let length = (empty.len() - 8) as u32;
    empty[4..8].copy_from_slice(&length.to_le_bytes());
    refused(&bench, "empty.webp", &empty, Format::Gif);

    // A GIF with no picture at all is not an animation, and the still road says why.
    let none = gif_bytes(8, 6, None, &[]);
    assert!(!is_kept(&bench.bytes("none.gif", &none), Format::WebP));
}

#[test]
fn a_webp_holds_no_more_than_16383() {
    let bench = Bench::new();
    let frames = [
        ([0, 0, 2, 1], 0, 10, ::gif::DisposalMethod::Keep),
        ([0, 0, 2, 1], 1, 10, ::gif::DisposalMethod::Keep),
    ];
    let wide = gif_bytes(16_384, 1, None, &frames);
    assert_eq!(
        refused(&bench, "a.gif", &wide, Format::WebP),
        Refusal::TooLarge
    );
}

#[test]
fn a_frame_longer_than_a_gif_can_say_is_shown_again() {
    let bench = Bench::new();
    let from = bench.path("a.png");
    // 2000 s, 655.36 s and a tenth.
    let long = [
        frame(RED, (2000, 1)),
        frame(GREEN, (16_384, 25)),
        frame(BLUE, (1, 10)),
    ];
    apng(&from, (8, 6), 0, &long);
    let to = bench.path("a.gif");
    assert_eq!(convert(&from, Format::Gif, &to), Ok(Vec::new()));
    let (_, frames) = read_gif(&to);
    let mut shown: Vec<([u8; 4], u32)> = Vec::new();
    for (lasts, canvas) in &frames {
        let colour = canvas[..4].try_into().unwrap();
        assert!(canvas.as_chunks::<4>().0.iter().all(|p| *p == colour));
        assert!(*lasts >= 2);
        match shown.last_mut() {
            Some((last, sum)) if *last == colour => *sum += lasts,
            _ => shown.push((colour, *lasts)),
        }
    }
    assert_eq!(shown, [(RED, 200_000), (GREEN, 65_536), (BLUE, 10)]);
}

#[test]
fn a_file_that_is_gone_is_missing() {
    let bench = Bench::new();
    let got = convert(&bench.path("no.gif"), Format::WebP, &bench.path("out"));
    assert_eq!(got, Err(Failure::Missing));
}

/// An APNG of two frames with one more chunk before them.
fn with_chunk(path: &Path, kind: [u8; 4], data: &[u8], frames: &[(u32, u32, Vec<u8>)]) {
    let (width, height) = (frames[0].0, frames[0].1);
    let mut encoder = png::Encoder::new(File::create(path).unwrap(), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_animated(frames.len() as u32, 0).unwrap();
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_chunk(png::chunk::ChunkType(kind), data)
        .unwrap();
    for (_, _, pixels) in frames {
        writer.set_frame_delay(1, 10).unwrap();
        writer.write_image_data(pixels).unwrap();
    }
    writer.finish().unwrap();
}

#[test]
fn a_turned_animation_arrives_upright() {
    let bench = Bench::new();
    // Orientation 6: the left of what is stored is the top of what is seen.
    let exif = b"II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    let halves = |left: [u8; 4], right: [u8; 4]| {
        let row = [left.repeat(32), right.repeat(32)].concat();
        (64, 48, row.repeat(48))
    };
    let from = bench.path("a.png");
    with_chunk(
        &from,
        *b"eXIf",
        exif,
        &[halves(RED, BLUE), halves(GREEN, BLUE)],
    );
    for format in [Format::Gif, Format::WebP] {
        let to = bench.path("out");
        convert(&from, format, &to).unwrap();
        let frames = match format {
            Format::Gif => read_gif(&to).1,
            _ => read_webp(&to).1,
        };
        // 48 wide and 64 high.
        assert_eq!(frames[0].1.len(), 48 * 64 * 4);
        let at =
            |frame: usize, x: usize, y: usize| frames[frame].1[(y * 48 + x) * 4..][..3].to_vec();
        for (frame, x, y, colour) in [(0, 24, 10, RED), (0, 24, 50, BLUE), (1, 24, 10, GREEN)] {
            let got = at(frame, x, y);
            assert!(
                got.iter().zip(colour).all(|(g, c)| g.abs_diff(c) <= 40),
                "{format:?} {frame} {x},{y}: {got:?}"
            );
        }
    }
}

/// As a still picture does: a GIF says nothing of its colours, a WebP carries the profile.
#[test]
fn the_colours_of_a_profile_are_followed() {
    let bench = Bench::new();
    let icc = crate::image::save::display_p3_icc();
    let mut data = b"p3\0\0".to_vec();
    let mut packed = flate2::write::ZlibEncoder::new(&mut data, flate2::Compression::default());
    packed.write_all(&icc).unwrap();
    packed.finish().unwrap();
    let orange = [200, 120, 40, 255];
    let square = |colour: [u8; 4]| (8, 6, colour.repeat(48));
    let from = bench.path("a.png");
    with_chunk(&from, *b"iCCP", &data, &[square(orange), square(BLUE)]);

    let gif = bench.path("a.gif");
    convert(&from, Format::Gif, &gif).unwrap();
    let cancel = AtomicBool::new(false);
    let mut reader = PictureReader::new(None, &bench.path("cache"));
    let picture = reader.read(&from, &cancel).unwrap();
    let still = bench.path("still.gif");
    write(
        &picture,
        choice(Format::Gif),
        &Encoders::default(),
        &still,
        &cancel,
    )
    .unwrap();
    let first = read_gif(&gif).1.remove(0).1;
    assert_eq!(first, read_gif(&still).1.remove(0).1);
    assert_ne!(first[..4], orange);

    let webp = bench.path("a.webp");
    assert_eq!(convert(&from, Format::WebP, &webp), Ok(Vec::new()));
    let file = BufReader::new(File::open(&webp).unwrap());
    let mut decoder = image_webp::WebPDecoder::new(file).unwrap();
    assert_eq!(decoder.icc_profile().unwrap(), Some(icc));
}

#[test]
fn a_gif_frame_past_the_canvas_draws_what_is_inside() {
    use ::gif::DisposalMethod::{Background, Keep};
    let bench = Bench::new();
    let off = [[100, 3, 2, 2], [65_535, 5, 2, 2], [3, 100, 2, 2]];
    for dispose in [Keep, Background] {
        let mut frames: Vec<GifFrame> = vec![([0, 0, 8, 6], 0, 10, Keep)];
        frames.extend(off.map(|area| (area, 1, 10, dispose)));
        // Over the right side, the bottom, the corner, and all of the canvas.
        for area in [[6, 0, 4, 2], [0, 4, 2, 4], [7, 5, 5, 5]] {
            frames.push((area, 2, 10, dispose));
        }
        frames.push(([0, 0, 10, 8], 1, 10, dispose));
        let from = bench.bytes("a.gif", &gif_bytes(8, 6, None, &frames));
        for format in [Format::Gif, Format::WebP] {
            let to = bench.path("out");
            assert_eq!(convert(&from, format, &to), Ok(Vec::new()), "{format:?}");
            let made = match format {
                Format::Gif => read_gif(&to).1,
                _ => read_webp(&to).1,
            };
            // The frames that are all outside only make the first one last.
            let unit = if format == Format::Gif { 10 } else { 100 };
            assert_eq!(lasts(&made)[0], 4 * unit, "{format:?} {dispose:?}");
            assert_eq!(made.len(), 5, "{format:?} {dispose:?}");
        }
    }
}

/// The frames `ffmpeg` shows for the animation `path`, as RGBA.
fn shown_by_ffmpeg(ffmpeg: &Path, path: &Path) -> Vec<image::RgbaImage> {
    let out = path.with_extension("frames");
    let done = std::process::Command::new(ffmpeg)
        .args(["-v", "error", "-y", "-i"])
        .arg(path)
        .args(["-fps_mode", "passthrough", "-pix_fmt", "rgba"])
        .args(["-c:v", "png", "-f", "image2pipe"])
        .arg(&out)
        .status()
        .unwrap();
    assert!(done.success());
    let bytes = fs::read(out).unwrap();
    let starts: Vec<usize> = (0..bytes.len())
        .filter(|at| bytes[*at..].starts_with(b"\x89PNG\r\n\x1a\n"))
        .collect();
    let ends = starts.iter().skip(1).copied().chain([bytes.len()]);
    starts
        .iter()
        .zip(ends)
        .map(|(start, end)| {
            image::load_from_memory(&bytes[*start..end])
                .unwrap()
                .to_rgba8()
        })
        .collect()
}

/// `ffmpeg`, as `libmpv` and so this program's viewer, clears a frame only when that frame has an
/// index that is transparent.
#[test]
fn a_hole_that_opens_in_a_gif_is_seen_by_ffmpeg() {
    let Some(ffmpeg) = ffmpeg() else { return };
    let bench = Bench::new();
    let from = bench.path("a.png");
    let hole = Frame {
        at: (2, 2),
        size: (3, 3),
        ..frame(CLEAR, (1, 10))
    };
    let whole = |colour| frame(colour, (1, 10));
    apng(
        &from,
        (8, 6),
        0,
        &[whole(RED), whole(BLUE), hole, whole(RED)],
    );
    let to = bench.path("a.gif");
    assert_eq!(convert(&from, Format::Gif, &to), Ok(Vec::new()));
    let frames = shown_by_ffmpeg(&ffmpeg, &to);
    assert_eq!(frames.len(), 4);
    for (at, frame) in frames.iter().enumerate() {
        for (x, y, got) in frame.enumerate_pixels() {
            let inside = (2..5).contains(&x) && (2..5).contains(&y);
            let wanted = match at {
                1 => BLUE,
                2 if inside => CLEAR,
                2 => BLUE,
                _ => RED,
            };
            // What is not there has no colour to compare.
            let same = if wanted == CLEAR {
                got[3] == 0
            } else {
                got.0 == wanted
            };
            let wanted = if at == 0 { RED } else { wanted };
            assert!(same, "frame {at} at {x},{y}: {got:?}, not {wanted:?}");
        }
    }
}

/// A first frame that leaves part of the canvas out must still leave it clear: without a
/// transparent index `ffmpeg` paints the rest black.
#[test]
fn what_the_first_frame_of_a_gif_does_not_cover_is_clear_for_ffmpeg() {
    use ::gif::DisposalMethod::Keep;
    let Some(ffmpeg) = ffmpeg() else { return };
    let bench = Bench::new();
    let frames = [([4, 4, 8, 4], 0, 10, Keep), ([4, 4, 8, 4], 1, 10, Keep)];
    let from = bench.bytes("a.gif", &gif_bytes(16, 12, None, &frames));
    let to = bench.path("out.gif");
    assert_eq!(convert(&from, Format::Gif, &to), Ok(Vec::new()));
    let made = shown_by_ffmpeg(&ffmpeg, &to);
    assert_eq!(made.len(), 2);
    for (at, (frame, colour)) in made.iter().zip([RED, GREEN]).enumerate() {
        for (x, y, got) in frame.enumerate_pixels() {
            if (4..12).contains(&x) && (4..8).contains(&y) {
                assert_eq!(got.0, colour, "frame {at} at {x},{y}");
            } else {
                assert_eq!(got[3], 0, "frame {at} at {x},{y}: {got:?}");
            }
        }
    }
}

/// Frames are turned without `rayon`: in a process of its own, its pool is never made.
#[test]
fn a_turned_animation_is_turned_on_the_worker_thread() {
    const CHILD: &str = "LANTERNA_TURN_ALONE";
    let name = "image::export::animation::tests::a_turned_animation_is_turned_on_the_worker_thread";
    if std::env::var_os(CHILD).is_none() {
        let done = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--nocapture"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&done.stdout);
        assert!(done.status.success() && said.contains("1 passed"), "{said}");
        return;
    }
    let bench = Bench::new();
    let from = bench.path("a.png");
    let exif = b"II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    let square = |colour: [u8; 4]| (64, 48, colour.repeat(64 * 48));
    with_chunk(&from, *b"eXIf", exif, &[square(RED), square(BLUE)]);
    for format in [Format::Gif, Format::WebP] {
        convert(&from, format, &bench.path("out")).unwrap();
    }
    assert!(
        rayon::ThreadPoolBuilder::new().build_global().is_ok(),
        "rayon's pool of all the cores was used"
    );
}

#[test]
fn the_last_of_the_frames_too_short_for_a_gif_is_the_one_shown() {
    let bench = Bench::new();
    let from = bench.path("a.png");
    let green = Frame {
        dispose: png::DisposeOp::Background,
        ..frame(GREEN, (1, 60))
    };
    apng(&from, (8, 6), 0, &[frame(RED, (1, 60)), green]);
    let to = bench.path("a.gif");
    assert_eq!(convert(&from, Format::Gif, &to), Ok(Vec::new()));
    let (_, frames) = read_gif(&to);
    assert_eq!(frames.len(), 2);
    near(&frames, 0, (4, 4), RED);
    near(&frames, 1, (4, 4), GREEN);
}

/// A frame of a WebP starts at even places: one that changes from an odd one is made wider.
#[test]
fn a_change_at_odd_places_arrives_where_it_is_in_a_webp() {
    const BLACK: [u8; 4] = [0, 0, 0, 255];
    const WHITE: [u8; 4] = [255; 4];
    let bench = Bench::new();
    let from = bench.path("a.png");
    let part = Frame {
        at: (9, 7),
        size: (9, 9),
        ..frame(WHITE, (1, 10))
    };
    let whole = Frame {
        size: (32, 24),
        ..frame(BLACK, (1, 10))
    };
    apng(&from, (32, 24), 0, &[whole, part]);
    let to = bench.path("a.webp");
    assert_eq!(convert(&from, Format::WebP, &to), Ok(Vec::new()));
    let (_, frames) = read_webp(&to);
    for y in 0..24 {
        for x in 0..32 {
            let inside = (9..18).contains(&x) && (7..16).contains(&y);
            let got = frames[1].1[(y * 32 + x) * 4];
            assert_eq!(got > 128, inside, "{x},{y}: {got}");
        }
    }
}

#[test]
fn an_animation_in_hdr_cannot_be_converted() {
    let bench = Bench::new();
    let plain = bench.path("plain.png");
    apng(
        &plain,
        (8, 6),
        0,
        &[frame(RED, (1, 10)), frame(BLUE, (1, 10))],
    );
    let bytes = with_png_chunk(&fs::read(&plain).unwrap(), b"cICP", &[9, 16, 0, 1]);
    let from = bench.bytes("pq.png", &bytes);
    for format in [Format::Gif, Format::WebP] {
        let got = convert(&from, format, &bench.path("out"));
        assert!(
            matches!(got, Err(Failure::Refused(Refusal::Unsupported(_)))),
            "{got:?}"
        );
    }
}

#[test]
fn a_profile_that_cannot_be_followed_does_not_stop_an_animation() {
    let bench = Bench::new();
    let plain = bench.path("plain.png");
    apng(
        &plain,
        (8, 6),
        0,
        &[frame(RED, (1, 10)), frame(BLUE, (1, 10))],
    );
    let plain = fs::read(&plain).unwrap();
    let tables = icc::profile(b"RGB ", &[(b"A2B0", vec![7; 64])]);
    let grey = icc::profile(b"GRAY", &[(b"kTRC", icc::gamma_curve(2.2))]);
    let cut = &tables[..tables.len() - 20];
    for (profile, held) in [(&tables[..], true), (&grey, false), (cut, false)] {
        let from = bench.bytes("a.png", &with_profile(&plain, profile));
        let to = bench.path("a.webp");
        let lost = convert(&from, Format::WebP, &to).unwrap();
        let mut decoder =
            image_webp::WebPDecoder::new(BufReader::new(File::open(&to).unwrap())).unwrap();
        let written = decoder.icc_profile().unwrap();
        if held {
            assert_eq!((lost, written.as_deref()), (vec![], Some(profile)));
        } else {
            assert_eq!((lost, written), (vec![Loss::Metadata], None));
        }
        near(&read_webp(&to).1, 1, (3, 3), BLUE);
        let to = bench.path("a.gif");
        assert_eq!(convert(&from, Format::Gif, &to), Ok(vec![Loss::Metadata]));
        assert_eq!(read_gif(&to).1[0].1[..4], RED);
    }
    // Primaries that are followed: red of BT.2020 is more than sRGB has, and white stays.
    let from = bench.bytes("a.png", &with_png_chunk(&plain, b"cICP", &[9, 14, 0, 1]));
    let to = bench.path("a.webp");
    assert_eq!(convert(&from, Format::WebP, &to), Ok(Vec::new()));
    let mut decoder =
        image_webp::WebPDecoder::new(BufReader::new(File::open(&to).unwrap())).unwrap();
    assert!(decoder.icc_profile().unwrap().is_some());
}

#[test]
fn an_animation_without_its_end_mark_is_whole_and_a_cut_one_is_not() {
    use ::gif::DisposalMethod::Keep;
    let bench = Bench::new();
    let full = [0, 0, 8, 6];
    let gif = gif_bytes(8, 6, None, &[(full, 0, 10, Keep), (full, 1, 10, Keep)]);
    let path = bench.path("a.png");
    apng(
        &path,
        (8, 6),
        1,
        &[frame(RED, (1, 10)), frame(GREEN, (1, 10))],
    );
    let png = fs::read(&path).unwrap();
    for (name, bytes, end) in [("a.gif", &gif, 1), ("a.png", &png, 12)] {
        let from = bench.bytes(name, &bytes[..bytes.len() - end]);
        for (format, name) in [(Format::WebP, "out.webp"), (Format::Gif, "out.gif")] {
            let to = bench.path(name);
            assert_eq!(convert(&from, format, &to), Ok(Vec::new()), "{name}");
            let frames = match format {
                Format::Gif => read_gif(&to).1,
                _ => read_webp(&to).1,
            };
            assert_eq!(lasts(&frames).len(), 2, "{name}");
            near(&frames, 1, (7, 5), GREEN);
        }
        // Into the data of the last frame, past the sums that follow it in a PNG.
        let data = if name == "a.gif" { 2..6 } else { 10..14 };
        for more in data {
            let from = bench.bytes(name, &bytes[..bytes.len() - end - more]);
            let got = convert(&from, Format::WebP, &bench.path("cut.webp"));
            assert!(
                matches!(got, Err(Failure::Refused(Refusal::Unreadable(_)))),
                "{name} less {more}: {got:?}"
            );
        }
    }
}

fn convert_at(from: &Path, format: Format, longest: u32, to: &Path) -> Result<Vec<Loss>, Failure> {
    let cancel = AtomicBool::new(false);
    let choice = Choice {
        size: Size::Custom(longest),
        ..choice(format)
    };
    convert_animation(from, choice, to, &cancel, &|_| {})
}

/// The frames of the animation at `path` and how often it plays, a WebP's loops as a number.
fn shown(path: &Path, format: Format) -> (u16, Vec<Shown>) {
    if format == Format::Gif {
        let (repeat, frames) = read_gif(path);
        let loops = match repeat {
            ::gif::Repeat::Infinite => 0,
            ::gif::Repeat::Finite(n) => n + 1,
        };
        (loops, frames)
    } else {
        let (loops, frames) = read_webp(path);
        let loops = match loops {
            image_webp::LoopCount::Forever => 0,
            image_webp::LoopCount::Times(n) => n.get(),
        };
        (loops, frames)
    }
}

/// An APNG of 640 x 480 played twice: red, then its right half cleared.
fn two_large_frames(path: &Path) {
    let large = |colour, at, width, delay| Frame {
        at: (at, 0),
        size: (width, 480),
        ..frame(colour, delay)
    };
    apng(
        path,
        (640, 480),
        2,
        &[
            large(RED, 0, 640, (7, 100)),
            large(CLEAR, 320, 320, (9, 100)),
        ],
    );
}

#[test]
fn an_animation_made_smaller_keeps_its_frames_times_loops_and_holes() {
    let bench = Bench::new();
    let png = bench.path("a.png");
    two_large_frames(&png);
    let (gif, webp) = (bench.path("a.gif"), bench.path("a.webp"));
    convert(&png, Format::Gif, &gif).unwrap();
    convert(&png, Format::WebP, &webp).unwrap();
    for (from, format) in [
        (&gif, Format::Gif),
        (&webp, Format::WebP),
        (&png, Format::WebP),
        (&png, Format::Gif),
    ] {
        let to = bench.path("out");
        // Hard edges stay what they are: nothing that was not is told as lost.
        assert_eq!(
            convert_at(from, format, 320, &to),
            Ok(Vec::new()),
            "{from:?}"
        );
        let (loops, frames) = shown(&to, format);
        assert_eq!(loops, 2, "{from:?}");
        let times = if format == Format::Gif {
            [7, 9]
        } else {
            [70, 90]
        };
        assert_eq!(lasts(&frames), times, "{from:?}");
        for (_, canvas) in &frames {
            assert_eq!(canvas.len(), 320 * 240 * 4, "{from:?}");
        }
        let pixel = |frame: usize, x: usize| frames[frame].1[(120 * 320 + x) * 4..][..4].to_vec();
        assert!(pixel(0, 300)[0] > 240, "{:?}", pixel(0, 300));
        assert_eq!(pixel(1, 300)[3], 0, "{from:?} to {format:?}");
        // No dark edge where the red meets the hole.
        for x in 150..170 {
            let got = pixel(1, x);
            if got[3] > 128 {
                assert!(got[0] > 220 && got[1] < 40, "{x}: {got:?}");
            }
        }
    }
}

#[test]
fn an_animation_within_the_size_is_written_as_at_its_own() {
    let bench = Bench::new();
    let png = bench.path("a.png");
    two_large_frames(&png);
    for format in [Format::Gif, Format::WebP] {
        let (plain, asked) = (bench.path("plain"), bench.path("asked"));
        convert(&png, format, &plain).unwrap();
        convert_at(&png, format, 640, &asked).unwrap();
        assert_eq!(fs::read(plain).unwrap(), fs::read(asked).unwrap());
    }
}

#[test]
fn frames_with_offsets_are_disposed_of_before_they_are_made_smaller() {
    use ::gif::DisposalMethod::{Background, Keep, Previous};
    let bench = Bench::new();
    // Squares of 80 in the source, of 40 in the file made.
    let k = 80;
    let from = bench.bytes(
        "a.gif",
        &gif_bytes(
            8 * k,
            6 * k,
            None,
            &[
                ([0, 0, 8, 6], 0, 10, Keep),
                ([1, 1, 3, 3], 1, 10, Previous),
                ([6, 4, 2, 2], 2, 10, Background),
                ([0, 0, 2, 2], 1, 10, Keep),
            ]
            .map(|(area, index, delay, dispose)| (area.map(|v| v * k), index, delay, dispose)),
        ),
    );
    let png = bench.path("b.png");
    let square = |colour, at: (u32, u32), dispose| Frame {
        at: (at.0 * 80, at.1 * 80),
        size: (160, 160),
        dispose,
        ..frame(colour, (1, 10))
    };
    let whole = Frame {
        size: (640, 480),
        ..frame(RED, (1, 10))
    };
    apng(
        &png,
        (640, 480),
        0,
        &[
            whole,
            square(GREEN, (1, 1), png::DisposeOp::Previous),
            square(BLUE, (6, 4), png::DisposeOp::Background),
            square(GREEN, (0, 0), png::DisposeOp::None),
        ],
    );
    for from in [from, png] {
        for format in [Format::Gif, Format::WebP] {
            let to = bench.path("out");
            convert_at(&from, format, 320, &to).unwrap();
            let (_, frames) = shown(&to, format);
            assert_eq!(frames[0].1.len(), 320 * 240 * 4);
            near(&frames, 1, (2, 2), GREEN);
            near(&frames, 2, (2, 2), RED);
            near(&frames, 2, (7, 5), BLUE);
            near(&frames, 3, (7, 5), CLEAR);
            near(&frames, 3, (0, 0), GREEN);
        }
    }
}

#[test]
fn a_frame_of_10_ms_is_slowed_down_in_a_smaller_one_too() {
    let bench = Bench::new();
    let png = bench.path("a.png");
    let large = |colour, delay| Frame {
        size: (640, 480),
        ..frame(colour, delay)
    };
    apng(
        &png,
        (640, 480),
        0,
        &[large(RED, (1, 100)), large(BLUE, (5, 100))],
    );
    let to = bench.path("out");
    convert_at(&png, Format::WebP, 320, &to).unwrap();
    assert_eq!(lasts(&read_webp(&to).1), [100, 50]);
}

/// `webp`, an animated one without EXIF, told to be turned by `orientation`.
fn turned_webp(webp: &[u8], orientation: u8) -> Vec<u8> {
    let mut out = webp.to_vec();
    // The flags of the VP8X chunk.
    out[20] |= 0x08;
    let exif = [
        b"II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".as_slice(),
        &[orientation, 0, 0, 0, 0, 0, 0, 0],
    ]
    .concat();
    out.extend(b"EXIF");
    out.extend((exif.len() as u32).to_le_bytes());
    out.extend(&exif);
    let length = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&length.to_le_bytes());
    out
}

#[test]
fn a_turned_webp_is_made_smaller_upright() {
    let bench = Bench::new();
    let png = bench.path("a.png");
    two_large_frames(&png);
    let plain = bench.path("plain.webp");
    convert(&png, Format::WebP, &plain).unwrap();
    let from = bench.bytes("a.webp", &turned_webp(&fs::read(plain).unwrap(), 6));
    for format in [Format::Gif, Format::WebP] {
        let to = bench.path("out");
        convert_at(&from, format, 320, &to).unwrap();
        let (_, frames) = shown(&to, format);
        // 240 wide and 320 high: what was on the right is at the bottom.
        assert_eq!(frames[1].1.len(), 240 * 320 * 4);
        let pixel = |y: usize| frames[1].1[(y * 240 + 120) * 4..][..4].to_vec();
        assert!(pixel(40)[0] > 220, "{:?}", pixel(40));
        assert_eq!(pixel(280)[3], 0);
    }
}

/// The frames of a WebP as the container places them: width and height.
fn webp_areas(path: &Path) -> Vec<(u32, u32)> {
    let data = fs::read(path).unwrap();
    let mut at = 12;
    let mut areas = Vec::new();
    while at + 8 <= data.len() {
        let length = u32::from_le_bytes(data[at + 4..at + 8].try_into().unwrap()) as usize;
        if &data[at..at + 4] == b"ANMF" {
            let three = |from: usize| {
                let b = &data[at + 8 + from..][..3];
                u32::from_le_bytes([b[0], b[1], b[2], 0]) + 1
            };
            areas.push((three(6), three(9)));
        }
        at += 8 + length + length % 2;
    }
    areas
}

#[test]
fn what_does_not_change_stays_the_same_in_a_smaller_one() {
    let bench = Bench::new();
    let png = bench.path("a.png");
    let grain: Vec<u8> = (0..960 * 720u32)
        .flat_map(|i| {
            let v = (i.wrapping_mul(2_654_435_761) >> 24) as u8;
            [v, v / 2, 255 - v, 255]
        })
        .collect();
    let mut encoder = png::Encoder::new(File::create(&png).unwrap(), 960, 720);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_animated(4, 0).unwrap();
    let mut writer = encoder.write_header().unwrap();
    writer.set_frame_delay(1, 10).unwrap();
    writer.write_image_data(&grain).unwrap();
    for step in 0..3 {
        writer.set_frame_dimension(30, 30).unwrap();
        writer.set_frame_position(300 + step * 30, 300).unwrap();
        writer.set_dispose_op(png::DisposeOp::Previous).unwrap();
        writer.write_image_data(&RED.repeat(900)).unwrap();
    }
    writer.finish().unwrap();
    for format in [Format::Gif, Format::WebP] {
        let to = bench.path("out");
        convert_at(&png, format, 320, &to).unwrap();
        let areas = match format {
            Format::Gif => {
                let mut decoder = ::gif::DecodeOptions::new()
                    .read_info(File::open(&to).unwrap())
                    .unwrap();
                let mut areas = Vec::new();
                while let Some(frame) = decoder.read_next_frame().unwrap() {
                    areas.push((u32::from(frame.width), u32::from(frame.height)));
                }
                areas
            }
            _ => webp_areas(&to),
        };
        assert_eq!(areas[0], (320, 240));
        assert_eq!(areas.len(), 4, "{format:?}");
        // A square of 10, where it was and where it is, and what the filter reaches around them.
        for &(width, height) in &areas[1..] {
            assert!(width <= 32 && height <= 24, "{format:?}: {areas:?}");
        }
    }
}

#[test]
fn a_cancel_ends_an_animation_being_made_smaller() {
    let bench = Bench::new();
    let from = bench.path("a.gif");
    noise(&from, 800, 600, 8);
    let cancel = AtomicBool::new(false);
    let choice = Choice {
        size: Size::Custom(320),
        ..choice(Format::WebP)
    };
    let got = convert_animation(&from, choice, &bench.path("out"), &cancel, &|part| {
        if part > 0.4 {
            cancel.store(true, Ordering::Relaxed);
        }
    });
    assert_eq!(got, Err(Failure::Cancelled));
}

/// 200 frames of 1000 x 1000 to 320, at their own size and made smaller.
#[test]
#[ignore = "prints times; run in release"]
fn times_of_a_smaller_animation() {
    let bench = Bench::new();
    let from = bench.path("a.gif");
    let file = File::create(&from).unwrap();
    let mut encoder = ::gif::Encoder::new(file, 1000, 1000, &[]).unwrap();
    let palette: Vec<u8> = (0..=255u8).flat_map(|v| [v, v / 2, 255 - v]).collect();
    for frame in 0..200u32 {
        let buffer: Vec<u8> = (0..1_000_000u32)
            .map(|i| ((i % 1000 + i / 1000 + frame * 5) / 9) as u8)
            .collect();
        encoder
            .write_frame(&::gif::Frame {
                width: 1000,
                height: 1000,
                delay: 4,
                palette: Some(palette.clone()),
                buffer: buffer.into(),
                ..Default::default()
            })
            .unwrap();
    }
    drop(encoder);
    for format in [Format::Gif, Format::WebP] {
        for size in [Size::Original, Size::Custom(320)] {
            let choice = Choice {
                size,
                quality: Quality::Medium,
                ..choice(format)
            };
            let to = bench.path("out");
            let began = Instant::now();
            convert_animation(&from, choice, &to, &AtomicBool::new(false), &|_| {}).unwrap();
            let took = began.elapsed();
            let bytes = fs::metadata(&to).unwrap().len();
            println!("{format:?} {size:?}: {took:?}, {bytes} bytes");
        }
    }
}
