//! The limits of a batch of pictures hold. Ignored: they take minutes and gigabytes. Run them in a
//! release build, one at a time:
//!
//! `cargo test --release -p lanterna-core --test convert_limits -- --ignored --test-threads=1
//! --nocapture`
//!
//! `LANTERNA_SCRATCH` names the folder for the files (else the temporary one), `LANTERNA_PICTURES`
//! the pictures of each batch of the memory test (else 200, and a few where they are converted one
//! at a time), `LANTERNA_CASE` the names of the only cases of it to run.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use image::{DynamicImage, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use lanterna_core::convert::{
    Batch, Choice, Choices, Destination, Event, Format, Kind, Limits, Quality, Summary, Tools,
};
use lanterna_core::engine::mpv::MpvLib;
use lanterna_core::speech::events::EventQueue;

mod common;

const GIB: u64 = 1 << 30;
#[cfg(windows)]
const MIB: u64 = 1 << 20;
/// What may be taken above the budget, or above what one picture larger than it takes by itself.
#[cfg(windows)]
const MARGIN: u64 = 3 * GIB / 10;
/// The longest a whole test may take.
const LONGEST: u64 = 3 * 3600;

fn with_tools(body: impl FnOnce(PathBuf, Arc<MpvLib>) + Send + 'static) {
    let Some(ffmpeg) = common::paths::ffmpeg() else {
        return;
    };
    common::mpv::run_mpv(LONGEST, |dll| body(ffmpeg, MpvLib::load(&dll).unwrap()));
}

fn scratch() -> tempfile::TempDir {
    let root = std::env::var_os("LANTERNA_SCRATCH").map_or_else(std::env::temp_dir, PathBuf::from);
    tempfile::tempdir_in(root).unwrap()
}

/// A picture like a photo: slow changes of colour under a little grain, another for each `seed`.
fn photo(width: u32, height: u32, seed: u32) -> RgbImage {
    let mut state = seed.wrapping_mul(2_654_435_761) | 1;
    RgbImage::from_fn(width, height, |x, y| {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        let grain = (state >> 27) as u8;
        let across = (x * 160 / width) as u8;
        let down = (y * 160 / height) as u8;
        let waves = (((x + seed * 97) / 61 + y / 47) % 2) as u8 * 24;
        Rgb([across + grain, down + waves + grain, 60 + waves + grain])
    })
}

/// The same with a quarter seen through entirely, and the rest less and less from left to right.
fn drawing(width: u32, height: u32, seed: u32) -> RgbaImage {
    let photo = photo(width, height, seed);
    RgbaImage::from_fn(width, height, |x, y| {
        let [r, g, b] = photo.get_pixel(x, y).0;
        let alpha = if x < width / 4 {
            0
        } else {
            255 - (x * 250 / width) as u8
        };
        Rgba([r, g, b, alpha])
    })
}

fn save(picture: DynamicImage, format: ImageFormat, to: &Path) {
    let mut bytes = Cursor::new(Vec::new());
    picture.write_to(&mut bytes, format).unwrap();
    fs::write(to, bytes.into_inner()).unwrap();
}

/// `count` names in `folder` for the files `made`, each of which is there a few times.
fn under_many_names(folder: &Path, made: &[PathBuf], count: usize) -> Vec<PathBuf> {
    fs::create_dir_all(folder).unwrap();
    (0..count)
        .map(|i| {
            let original = &made[i % made.len()];
            let extension = original.extension().unwrap().to_str().unwrap();
            let name = folder.join(format!("p{i:03}.{extension}"));
            fs::hard_link(original, &name).unwrap();
            name
        })
        .collect()
}

/// The files of `folder` still being written.
fn unfinished(folder: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.starts_with('.'))
        .collect()
}

/// A batch under way and what it says when it ends.
struct Running {
    batch: Batch,
    events: Arc<EventQueue<Event>>,
}

impl Running {
    fn start(
        (ffmpeg, mpv): (&Path, &Arc<MpvLib>),
        limits: Limits,
        files: &[PathBuf],
        format: Format,
        out: &Path,
    ) -> Running {
        fs::create_dir_all(out).unwrap();
        let events: Arc<EventQueue<Event>> = Arc::default();
        let choices = Choices {
            picture: Choice {
                format,
                quality: Quality::Medium,
                size: Default::default(),
            },
            ..Choices::default()
        };
        let tools = Arc::new(Tools {
            ffmpeg: Some(ffmpeg.to_path_buf()),
            mpv: Some(Arc::clone(mpv)),
            cache_dir: out.with_extension("cache"),
        });
        let files = files.iter().map(|f| (f.clone(), Kind::Picture)).collect();
        let dest = Destination::Folder(out.to_path_buf());
        let batch = Batch::start_within(limits, files, choices, dest, tools, Arc::clone(&events));
        Running { batch, events }
    }

    fn ended(&self) -> Option<Summary> {
        self.events
            .take()
            .into_iter()
            .find_map(|event| match event {
                Event::Finished(summary) => Some(summary),
                Event::Changed => None,
            })
    }

    /// The summary, calling `look` every few milliseconds until then.
    fn wait(&self, mut look: impl FnMut()) -> Summary {
        loop {
            if let Some(summary) = self.ended() {
                return summary;
            }
            look();
            thread::sleep(Duration::from_millis(5));
        }
    }
}

#[cfg(windows)]
mod processes {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    /// The bytes `process` has asked of the system for itself.
    fn committed(process: HANDLE) -> u64 {
        let mut counters = PROCESS_MEMORY_COUNTERS::default();
        let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        // SAFETY: the handle is open and the structure has the size given.
        match unsafe { K32GetProcessMemoryInfo(process, &mut counters, size) }.as_bool() {
            true => counters.PagefileUsage as u64,
            false => 0,
        }
    }

    /// The processes this one has started and not yet seen the end of.
    pub fn children() -> Vec<u32> {
        let me = std::process::id();
        let mut found = Vec::new();
        // SAFETY: the snapshot is closed below, and the entry has its size set.
        unsafe {
            let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return found;
            };
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..PROCESSENTRY32W::default()
            };
            let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
            while more {
                if entry.th32ParentProcessID == me {
                    found.push(entry.th32ProcessID);
                }
                more = Process32NextW(snapshot, &mut entry).is_ok();
            }
            let _ = CloseHandle(snapshot);
        }
        found
    }

    /// The bytes of this process and of the ones it has started, now.
    pub fn memory() -> u64 {
        // SAFETY: the pseudo handle of this process needs no closing.
        let own = committed(unsafe { GetCurrentProcess() });
        let children: u64 = children()
            .into_iter()
            .map(|id| {
                // SAFETY: the handle is closed once read.
                unsafe {
                    let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id)
                    else {
                        return 0;
                    };
                    let bytes = committed(handle);
                    let _ = CloseHandle(handle);
                    bytes
                }
            })
            .sum();
        own + children
    }
}

/// What a batch took: the peak above the start, and the most files written at the same time.
#[cfg(windows)]
struct Took {
    peak: u64,
    together: usize,
}

#[cfg(windows)]
fn measure(
    tools: (&Path, &Arc<MpvLib>),
    limits: Limits,
    files: &[PathBuf],
    format: Format,
) -> Took {
    use std::sync::atomic::{AtomicBool, Ordering};

    let out = files[0].parent().unwrap().join("out");
    let start = processes::memory();
    let began = Instant::now();
    let done = Arc::new(AtomicBool::new(false));
    let sampler = {
        let done = Arc::clone(&done);
        thread::spawn(move || {
            let mut peak = 0;
            while !done.load(Ordering::Relaxed) {
                peak = peak.max(processes::memory());
                thread::sleep(Duration::from_millis(5));
            }
            peak
        })
    };
    let mut together = 0;
    let summary = Running::start(tools, limits, files, format, &out)
        .wait(|| together = together.max(unfinished(&out).len()));
    done.store(true, Ordering::Relaxed);
    let peak = sampler.join().unwrap().saturating_sub(start);
    assert_eq!(
        (summary.made.len(), summary.failed.len()),
        (files.len(), 0),
        "{:?}",
        summary.failed.first()
    );
    println!(
        "  {} files, budget {} MiB: peak {} MiB above a start of {} MiB, {together} at once, {:.0} s",
        files.len(),
        limits.memory / MIB,
        peak / MIB,
        start / MIB,
        began.elapsed().as_secs_f64()
    );
    fs::remove_dir_all(&out).unwrap();
    Took { peak, together }
}

/// Peak commit of this process and of its `ffmpeg`, against the budget.
// Windows only: the peak is read with the calls of Windows.
#[cfg(windows)]
#[test]
#[ignore = "minutes and gigabytes; run in release"]
fn memory_stays_within_the_limit() {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    with_tools(|ffmpeg, mpv| {
        let tools = (ffmpeg.as_path(), &mpv);
        let count: Option<usize> = std::env::var("LANTERNA_PICTURES")
            .ok()
            .and_then(|n| n.parse().ok());
        let only = std::env::var("LANTERNA_CASE").ok();
        let mut status = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..MEMORYSTATUSEX::default()
        };
        // SAFETY: `status` is a valid structure with its length set.
        unsafe { GlobalMemoryStatusEx(&mut status) }.unwrap();
        let free = status.ullAvailPhys;
        let mut budgets = vec![GIB];
        if free >= 4 * GIB + MARGIN + GIB {
            budgets.push(4 * GIB);
        } else {
            println!("4 GiB not tried: {} MiB free", free / MIB);
        }
        type Make = fn(u32) -> DynamicImage;
        let jpeg: Make = |seed| photo(8000, 6000, seed).into();
        let png: Make = |seed| drawing(8000, 6000, seed).into();
        // BMP is read by libmpv: a reader is kept for each worker.
        let bmp: Make = |seed| photo(4000, 3000, seed).into();
        // The pictures of a batch: fewer where they are converted one at a time, at seconds each.
        // A budget under the others, for those that take so little that all the workers together
        // stay within 1 GiB: with it a limit that is not kept is seen.
        const SMALL: u64 = 2 * GIB / 5;
        // Name, source, its format and extension, target, pictures and the smaller budget.
        type Case = (
            &'static str,
            Make,
            ImageFormat,
            &'static str,
            Format,
            usize,
            Option<u64>,
        );
        let cases: [Case; 4] = [
            (
                "jpeg-jpg",
                jpeg,
                ImageFormat::Jpeg,
                "jpg",
                Format::Jpg,
                200,
                Some(SMALL),
            ),
            (
                "jpeg-avif",
                jpeg,
                ImageFormat::Jpeg,
                "jpg",
                Format::Avif,
                12,
                None,
            ),
            (
                "png-webp",
                png,
                ImageFormat::Png,
                "png",
                Format::WebP,
                6,
                None,
            ),
            (
                "bmp-jpg",
                bmp,
                ImageFormat::Bmp,
                "bmp",
                Format::Jpg,
                200,
                Some(SMALL),
            ),
        ];
        for (name, make, source, extension, format, pictures, small) in cases {
            if only.as_ref().is_some_and(|only| !only.contains(name)) {
                continue;
            }
            let dir = scratch();
            let made: Vec<PathBuf> = (0..3)
                .map(|seed| {
                    let path = dir.path().join(format!("source{seed}.{extension}"));
                    save(make(seed), source, &path);
                    path
                })
                .collect();
            let files = under_many_names(&dir.path().join("in"), &made, count.unwrap_or(pictures));
            println!(
                "{name}: {} to {format:?} at Medium",
                extension.to_uppercase()
            );
            let one = under_many_names(&dir.path().join("one"), &made, 1);
            let limits = Limits::of_this_computer();
            let alone = measure(tools, limits, &one, format).peak;
            for memory in small.into_iter().chain(budgets.iter().copied()) {
                let limits = Limits { memory, ..limits };
                let took = measure(tools, limits, &files, format);
                if alone > memory {
                    println!(
                        "  one picture alone takes {} MiB, {} MiB above the budget",
                        alone / MIB,
                        (alone - memory) / MIB
                    );
                    assert_eq!(took.together, 1, "{name}");
                }
                assert!(
                    took.peak <= memory.max(alone) + MARGIN,
                    "{name}: {} MiB with {} MiB of budget",
                    took.peak / MIB,
                    memory / MIB
                );
            }
        }
    });
}

/// A GIF of `frames` frames of 2000x1500: a whole one, then a square of 200 that moves.
#[cfg(windows)]
fn animation(path: &Path, frames: u32) {
    let palette: Vec<u8> = (0..=255u8).flat_map(|v| [v, v / 2, 255 - v]).collect();
    let file = fs::File::create(path).unwrap();
    let mut encoder = gif::Encoder::new(file, 2000, 1500, &palette).unwrap();
    for i in 0..frames {
        let (width, height) = if i == 0 { (2000, 1500) } else { (200, 200) };
        let buffer: Vec<u8> = (0..u32::from(width) * u32::from(height))
            .map(|at| ((at % u32::from(width) / 8 + i) % 256) as u8)
            .collect();
        encoder
            .write_frame(&gif::Frame {
                left: (i % 9) as u16 * 200,
                top: (i / 9 % 7) as u16 * 200,
                width,
                height,
                delay: 4,
                buffer: buffer.into(),
                ..gif::Frame::default()
            })
            .unwrap();
    }
}

/// Two thousand frames take what a few do: they are converted one at a time.
#[cfg(windows)]
#[test]
#[ignore = "minutes and gigabytes; run in release"]
fn two_thousand_frames_stay_within_the_memory_limit() {
    with_tools(|ffmpeg, mpv| {
        let tools = (ffmpeg.as_path(), &mpv);
        let dir = scratch();
        let limits = Limits {
            memory: GIB,
            ..Limits::of_this_computer()
        };
        // Each target from what the one before made.
        let mut peaks = Vec::new();
        for frames in [20, 2000] {
            let folder = dir.path().join(frames.to_string());
            fs::create_dir(&folder).unwrap();
            let gif = folder.join("a.gif");
            animation(&gif, frames);
            println!("{frames} frames: GIF to WebP");
            let first = measure(tools, limits, std::slice::from_ref(&gif), Format::WebP).peak;
            let out = folder.join("webp");
            let files = [gif];
            let summary = Running::start(tools, limits, &files, Format::WebP, &out).wait(|| {});
            assert_eq!(summary.made.len(), 1);
            println!("{frames} frames: WebP to GIF");
            let back = measure(tools, limits, &summary.made, Format::Gif).peak;
            peaks.push([first, back]);
        }
        for (few, many) in peaks[0].into_iter().zip(peaks[1]) {
            assert!(
                many <= few + GIB / 10,
                "{} MiB with 2000 frames, {} MiB with 20",
                many / MIB,
                few / MIB
            );
            assert!(many <= limits.memory, "{} MiB", many / MIB);
        }
    });
}

#[test]
#[ignore = "minutes and gigabytes; run in release"]
fn a_huge_picture_runs_alone() {
    with_tools(|ffmpeg, mpv| {
        let tools = (ffmpeg.as_path(), &mpv);
        let dir = scratch();
        let huge = dir.path().join("huge.jpg");
        save(photo(20_000, 15_000, 7).into(), ImageFormat::Jpeg, &huge);
        let small = dir.path().join("small.jpg");
        save(photo(2000, 1500, 1).into(), ImageFormat::Jpeg, &small);
        let mut files = under_many_names(&dir.path().join("in"), &[small], 50);
        files.insert(10, huge);
        let out = dir.path().join("out");
        // Smaller than what the huge one needs.
        let limits = Limits {
            memory: GIB,
            ..Limits::of_this_computer()
        };
        let (mut seen_huge, mut beside, mut together) = (0, 0, 0);
        let running = Running::start(tools, limits, &files, Format::Png, &out);
        let summary = running.wait(|| {
            let writing = unfinished(&out);
            together = together.max(writing.len());
            if writing.iter().any(|name| name.starts_with(".huge.")) {
                seen_huge += 1;
                beside = beside.max(writing.len() - 1);
            }
        });
        println!(
            "{} made, {together} at once, the huge one seen {seen_huge} times, {beside} beside it",
            summary.made.len()
        );
        assert_eq!((summary.made.len(), summary.failed.len()), (51, 0));
        assert!(seen_huge > 0, "the huge one was never seen");
        assert_eq!(beside, 0);
        // With 2 logical processors or fewer there is one worker for pictures.
        assert!(
            together > 1 || limits.light == 1,
            "the small ones never ran together"
        );
    });
}

#[test]
#[ignore = "minutes and gigabytes; run in release"]
fn cancel_answers_within_a_second() {
    with_tools(|ffmpeg, mpv| {
        let tools = (ffmpeg.as_path(), &mpv);
        // Every worker has to be busy, and the memory is not what is tried here: a budget that
        // holds any of them back would leave them waiting.
        let limits = Limits {
            memory: 64 * GIB,
            ..Limits::of_this_computer()
        };
        type Make = fn(u32) -> DynamicImage;
        let jpeg: Make = |seed| photo(4000, 3000, seed).into();
        let png: Make = |seed| drawing(4000, 3000, seed).into();
        let bmp: Make = |seed| photo(4000, 3000, seed).into();
        let cases: [(Make, ImageFormat, &str, Format); 5] = [
            (jpeg, ImageFormat::Jpeg, "jpg", Format::Avif),
            (jpeg, ImageFormat::Jpeg, "jpg", Format::WebP),
            (jpeg, ImageFormat::Jpeg, "jpg", Format::Png),
            (png, ImageFormat::Png, "png", Format::Avif),
            (bmp, ImageFormat::Bmp, "bmp", Format::Jpg),
        ];
        for (make, source, extension, format) in cases {
            let dir = scratch();
            let made = dir.path().join(format!("source.{extension}"));
            save(make(3), source, &made);
            let files = under_many_names(&dir.path().join("in"), &[made], 40);
            // The wait before the cancel is moved on, to meet the workers at other stages.
            for wait in [0, 100, 300] {
                let out = dir.path().join(format!("out{wait}"));
                let running = Running::start(tools, limits, &files, format, &out);
                let began = Instant::now();
                while unfinished(&out).len() < limits.light {
                    if let Some(summary) = running.ended() {
                        panic!("{extension} to {format:?} ended: {summary:?}");
                    }
                    assert!(
                        began.elapsed() < Duration::from_secs(60),
                        "{extension} to {format:?}: {} of {} workers busy",
                        unfinished(&out).len(),
                        limits.light
                    );
                    thread::sleep(Duration::from_millis(2));
                }
                thread::sleep(Duration::from_millis(wait));
                let busy = unfinished(&out).len();
                let cancelled = Instant::now();
                running.batch.cancel();
                let summary = running.wait(|| {});
                let took = cancelled.elapsed();
                println!(
                    "{extension} to {format:?}, {busy} busy, {wait} ms in: {} ms, {} made",
                    took.as_millis(),
                    summary.made.len()
                );
                assert!(summary.cancelled);
                assert!(took < Duration::from_secs(1), "{took:?}");
                assert_eq!(unfinished(&out), Vec::<String>::new());
                // Only the files that had ended are there.
                assert_eq!(fs::read_dir(&out).unwrap().count(), summary.made.len());
                #[cfg(windows)]
                assert_eq!(processes::children(), Vec::<u32>::new());
            }
        }
    });
}
