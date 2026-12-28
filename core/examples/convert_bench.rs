//! Speed of a batch against the same work done without it: for sound, the same `ffmpeg` commands
//! run by hand, with as many at once as the lane of each file allows; for pictures, which core
//! writes itself, one picture at a time, divided by the workers a batch has.
//!
//! `cargo run --release -p lanterna-core --example convert_bench -- <folder> <format> [quality] [repeats] [--workers=N] [--json]`
//!
//! `format` and `quality` are the ids saved in the settings (`wav`, `high`). The files of the
//! folder, one level, that can become that format are converted into a temporary folder; the two
//! ways alternate and the medians are compared. Each way runs `repeats` times, 6 by default; an odd
//! number is rounded up, so that each goes first as often as the other. A folder with videos, or
//! that mixes pictures with other files, is only timed through the batch. `--workers` sets how many
//! pictures and songs run at once, in place of what this computer would get. `--json` adds the
//! figures as one line of JSON, the last one.
//!
//! libmpv and `ffmpeg` are those of `vendor/libmpv`, or `LANTERNA_MPV_DLL` and `LANTERNA_FFMPEG`;
//! on Linux `ffmpeg` is the one on `PATH`.

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::thread;
use std::time::{Duration, Instant};

use lanterna_core::common::lower_child;
use lanterna_core::convert::{
    Batch, Capabilities, Choice, Choices, Destination, Event, Format, Kind, Lane, Limits, Quality,
    Reader, Step, Tools, ffmpeg_step, kind_of,
};
use lanterna_core::engine::mpv::MpvLib;
use lanterna_core::speech::events::EventQueue;

#[allow(dead_code)]
#[path = "../tests/common/mpv.rs"]
mod mpv;
#[allow(dead_code)]
#[path = "../tests/common/paths.rs"]
mod paths;

const USAGE: &str =
    "usage: convert_bench <folder> <format> [quality] [repeats] [--workers=N] [--json]";
/// How long the processor is watched before the first run.
const SAMPLE: Duration = Duration::from_secs(2);

/// What the batch is compared with.
enum Reference {
    /// The commands of a loop by hand.
    Commands(Vec<Hand>),
    /// Pictures: a batch of one worker, its time divided by the workers of the other.
    OneAtATime,
    None,
}

/// One `ffmpeg` command of the loop by hand.
struct Hand {
    source: PathBuf,
    step: Step,
}

fn main() {
    if let Err(why) = run() {
        eprintln!("{why}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let json = args.iter().any(|a| a == "--json");
    args.retain(|a| a != "--json");
    let mut workers = None;
    if let Some(at) = args.iter().position(|a| a.starts_with("--workers=")) {
        let count = args.remove(at)["--workers=".len()..].parse().ok();
        workers = Some(count.filter(|&n: &usize| n > 0).ok_or(USAGE.to_string())?);
    }
    let (folder, format, rest) = match args.as_slice() {
        [folder, format, rest @ ..] if rest.len() <= 2 => (Path::new(folder), format, rest),
        _ => return Err(USAGE.into()),
    };
    let format = Format::from_id(format).ok_or_else(|| format!("unknown format {format}"))?;
    let quality = match rest.first() {
        Some(id) => Quality::from_id(id).ok_or_else(|| format!("unknown quality {id}"))?,
        None => Quality::High,
    };
    let repeats = match rest.get(1) {
        Some(n) => n
            .parse()
            .ok()
            .filter(|&n: &usize| n > 0)
            .ok_or(USAGE.to_string())?,
        None => 6usize,
    };
    // Each way goes first as often as the other.
    let repeats = repeats.next_multiple_of(2);
    let busy = busy_before_start();
    println!("{busy}");

    let ffmpeg = ffmpeg().ok_or("ffmpeg not found; set LANTERNA_FFMPEG")?;
    let mut version = Command::new(&ffmpeg);
    version.arg("-version").stdout(Stdio::null());
    if !version.status().is_ok_and(|status| status.success()) {
        return Err(format!("ffmpeg cannot be run: {}", ffmpeg.display()));
    }
    let lib = mpv::dll().ok_or("libmpv not found")?;
    let lib = MpvLib::load(&lib).map_err(|e| e.to_string())?;
    let choice = Choice {
        format,
        quality,
        size: Default::default(),
    };
    let (files, reference) = survey(folder, choice, &ffmpeg, &lib)?;
    let choices = Choices {
        audio: choice,
        picture: choice,
        video: choice,
    };
    let tools = Arc::new(Tools {
        ffmpeg: Some(ffmpeg.clone()),
        mpv: Some(lib),
        cache_dir: std::env::temp_dir().join("lanterna-convert-bench"),
    });
    let mut limits = Limits::of_this_computer();
    if let Some(workers) = workers {
        limits.light = workers;
    }
    let one = Limits { light: 1, ..limits };
    // Read once, so that the first run does not pay for the disk alone.
    for (file, _) in &files {
        let mut bytes = std::fs::File::open(file).map_err(|e| e.to_string())?;
        std::io::copy(&mut bytes, &mut std::io::sink()).map_err(|e| e.to_string())?;
    }

    let (mut hand_times, mut batch_times) = (Vec::new(), Vec::new());
    for round in 0..repeats {
        // Who goes first changes each round: what a run leaves behind weighs on the next.
        for by_batch in [round % 2 == 1, round % 2 == 0] {
            let out = tempfile::tempdir().map_err(|e| e.to_string())?;
            if by_batch {
                let time = batch(&files, choices, limits, out.path(), &tools)?;
                println!("run {}: batch {time:.2} s", round + 1);
                batch_times.push(time);
            } else {
                match &reference {
                    Reference::Commands(hand) => {
                        let time = by_hand(&ffmpeg, hand, format, out.path(), &limits)?;
                        println!("run {}: by hand {time:.2} s", round + 1);
                        hand_times.push(time);
                    }
                    Reference::OneAtATime => {
                        let single = batch(&files, choices, one, out.path(), &tools)?;
                        let time = single / limits.light as f64;
                        println!(
                            "run {}: one at a time {single:.2} s, by {} workers {time:.2} s",
                            round + 1,
                            limits.light
                        );
                        hand_times.push(time);
                    }
                    Reference::None => {}
                }
            }
        }
    }

    let batch_median = median(&batch_times);
    let hand_median = (!hand_times.is_empty()).then(|| median(&hand_times));
    let per_second = files.len() as f64 / batch_median;
    let ratio = hand_median.map(|hand| batch_median / hand);
    let against = match reference {
        Reference::OneAtATime => "one at a time over the workers",
        _ => "by hand",
    };
    match (hand_median, ratio) {
        (Some(hand), Some(ratio)) => println!(
            "{} files, medians: {against} {hand:.2} s, batch {batch_median:.2} s, ratio {ratio:.3}",
            files.len()
        ),
        _ => println!(
            "{} files, median: batch {batch_median:.2} s, {per_second:.2} files each second",
            files.len()
        ),
    }
    if json {
        println!(
            "{}",
            serde_json::json!({
                "format": format.id(),
                "quality": quality.id(),
                "files": files.len(),
                "repeats": repeats,
                "light_at_once": limits.light,
                "processor": busy,
                "batch_seconds": batch_times,
                "hand_seconds": hand_times,
                "batch_median": batch_median,
                "hand_median": hand_median,
                "ratio": ratio,
                "files_per_second": per_second,
            })
        );
    }
    Ok(())
}

/// The files of `folder` that become `choice`, and what their batch is compared with.
#[allow(clippy::type_complexity)]
fn survey(
    folder: &Path,
    choice: Choice,
    ffmpeg: &Path,
    lib: &Arc<MpvLib>,
) -> Result<(Vec<(PathBuf, Kind)>, Reference), String> {
    let caps = Capabilities::probe(ffmpeg);
    let entries = std::fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let mut found: Vec<PathBuf> = entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.is_file())
        .collect();
    found.sort();
    let mut reader = Reader::new(lib).map_err(|e| format!("libmpv: {e:?}"))?;
    let (mut files, mut hand, mut left) = (Vec::new(), Vec::new(), 0);
    for path in found {
        let Some(kind) = kind_of(&path) else { continue };
        if !caps.formats(kind).contains(&choice.format) {
            left += 1;
            continue;
        }
        if kind == Kind::Picture {
            files.push((path, kind));
            continue;
        }
        let facts = reader
            .media(&path, &AtomicBool::new(false))
            .map_err(|e| format!("{}: {e:?}", path.display()))?;
        let step = ffmpeg_step(&facts, choice, &caps, ffmpeg, &path)
            .map_err(|e| format!("{}: its cover cannot be taken out: {e:?}", path.display()))?;
        let Some(step) = step else {
            left += 1;
            continue;
        };
        // A video has no one command.
        if step.args.is_some() {
            hand.push(Hand {
                source: path.clone(),
                step,
            });
        }
        files.push((path, kind));
    }
    if left > 0 {
        println!("{left} files are not converted to this format and are left out");
    }
    if files.is_empty() {
        return Err("no file to convert".into());
    }
    let pictures = files.iter().filter(|(_, k)| *k == Kind::Picture).count();
    let reference = if hand.len() == files.len() {
        Reference::Commands(hand)
    } else if pictures == files.len() {
        Reference::OneAtATime
    } else {
        Reference::None
    };
    Ok((files, reference))
}

/// Seconds `ffmpeg` takes when started for each file, lane after lane as in a batch.
fn by_hand(
    ffmpeg: &Path,
    hand: &[Hand],
    format: Format,
    out: &Path,
    limits: &Limits,
) -> Result<f64, String> {
    let lanes = [
        (Lane::Light, limits.light),
        (Lane::Copy, 1),
        (Lane::Hardware, limits.hardware),
        (Lane::Processor, limits.processor),
    ];
    let failed = AtomicUsize::new(0);
    let start = Instant::now();
    for (lane, at_once) in lanes {
        let of_lane: Vec<(usize, &Hand)> = hand
            .iter()
            .enumerate()
            .filter(|(_, h)| h.step.lane == lane)
            .collect();
        let next = AtomicUsize::new(0);
        thread::scope(|scope| {
            for _ in 0..at_once.min(of_lane.len()) {
                scope.spawn(|| {
                    while let Some((n, file)) = of_lane.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let mut input = OsString::from("file:");
                        input
                            .push(std::path::absolute(&file.source).unwrap_or(file.source.clone()));
                        let mut output = OsString::from("file:");
                        output.push(out.join(format!("{n}.{}", format.extension())));
                        let mut command = Command::new(ffmpeg);
                        command
                            .args(["-nostdin", "-hide_banner", "-v", "error", "-y", "-i"])
                            .arg(input)
                            .args(file.step.args.iter().flatten())
                            .arg(output)
                            .stdin(match file.step.input.is_empty() {
                                true => Stdio::null(),
                                false => Stdio::piped(),
                            })
                            .stdout(Stdio::null())
                            .stderr(Stdio::piped());
                        // At the priority of the batch, or a busy computer favours one side.
                        lower_child(&mut command);
                        // Without a console on Windows, so what it says has to be passed on.
                        match fed(&mut command, &file.step.input) {
                            Ok(run) if run.status.success() => {}
                            Ok(run) => {
                                eprintln!("{}", String::from_utf8_lossy(&run.stderr));
                                failed.fetch_add(1, Ordering::Relaxed);
                            }
                            Err(e) => {
                                eprintln!("cannot run ffmpeg: {e}");
                                failed.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    }
                });
            }
        });
    }
    let time = start.elapsed().as_secs_f64();
    match failed.load(Ordering::Relaxed) {
        0 => Ok(time),
        n => Err(format!("{n} commands by hand failed")),
    }
}

/// Runs `command`, giving it `input` when it asks for one.
fn fed(command: &mut Command, input: &[u8]) -> std::io::Result<Output> {
    let mut child = command.spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        // It fails only when ffmpeg has ended, which says why itself.
        let _ = stdin.write_all(input);
    }
    child.wait_with_output()
}

/// Seconds a batch takes to convert `files` into `out`.
fn batch(
    files: &[(PathBuf, Kind)],
    choices: Choices,
    limits: Limits,
    out: &Path,
    tools: &Arc<Tools>,
) -> Result<f64, String> {
    let events = EventQueue::new();
    let (wake, woken) = channel();
    events.set_waker(move || {
        let _ = wake.send(());
    });
    let dest = Destination::Folder(out.to_path_buf());
    let start = Instant::now();
    let _batch = Batch::start_within(
        limits,
        files.to_vec(),
        choices,
        dest,
        Arc::clone(tools),
        Arc::clone(&events),
    );
    loop {
        for event in events.take() {
            if let Event::Finished(summary) = event {
                let time = start.elapsed().as_secs_f64();
                return if summary.made.len() == files.len() {
                    Ok(time)
                } else {
                    Err(format!("the batch made {summary:?}"))
                };
            }
        }
        woken.recv().map_err(|e| e.to_string())?;
    }
}

fn median(times: &[f64]) -> f64 {
    let mut times = times.to_vec();
    times.sort_by(f64::total_cmp);
    let middle = times.len() / 2;
    if times.len() % 2 == 1 {
        times[middle]
    } else {
        (times[middle - 1] + times[middle]) / 2.0
    }
}

fn ffmpeg() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("LANTERNA_FFMPEG") {
        return Some(path.into());
    }
    let name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    let found = if cfg!(target_os = "linux") {
        std::env::split_paths(&std::env::var_os("PATH")?)
            .map(|dir| dir.join(name))
            .find(|path| path.is_file())?
    } else {
        paths::repo_root().join("vendor/libmpv").join(name)
    };
    found.is_file().then_some(found)
}

/// How busy the processor was, over a short while.
#[cfg(windows)]
#[allow(unsafe_code)]
fn busy_before_start() -> String {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::GetSystemTimes;

    let times = || {
        let mut times = [FILETIME::default(); 3];
        let [idle, kernel, user] = &mut times;
        // SAFETY: three places to write to, alive for the call.
        unsafe { GetSystemTimes(Some(idle), Some(kernel), Some(user)) }.ok()?;
        let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
        // The kernel's time holds the idle time.
        Some((ticks(times[0]), ticks(times[1]) + ticks(times[2])))
    };
    percent_busy(times)
}

#[cfg(target_os = "linux")]
fn busy_before_start() -> String {
    percent_busy(|| {
        let stat = std::fs::read_to_string("/proc/stat").ok()?;
        let ticks: Vec<u64> = stat
            .lines()
            .next()?
            .split_whitespace()
            .skip(1)
            // The guest times that follow are counted in the user time already.
            .take(8)
            .filter_map(|word| word.parse().ok())
            .collect();
        // Idle and waiting for a disk.
        Some((ticks.get(3)? + ticks.get(4)?, ticks.iter().sum()))
    })
}

/// The share of the time between two readings of `(idle, total)` that was not idle.
#[cfg(any(windows, target_os = "linux"))]
fn percent_busy(times: impl Fn() -> Option<(u64, u64)>) -> String {
    let before = times();
    thread::sleep(SAMPLE);
    match (before, times()) {
        (Some(before), Some(after)) if after.1 > before.1 => {
            let idle = (after.0 - before.0) as f64 / (after.1 - before.1) as f64;
            format!(
                "processor {:.0}% busy before the start",
                100.0 * (1.0 - idle)
            )
        }
        _ => "processor use unknown".into(),
    }
}

/// The load of the last minute, the nearest figure the system gives without more tools.
#[cfg(all(unix, not(target_os = "linux")))]
#[allow(unsafe_code)]
fn busy_before_start() -> String {
    let _ = SAMPLE;
    let mut load = [0.0f64; 1];
    // SAFETY: room for the one value asked.
    if unsafe { libc::getloadavg(load.as_mut_ptr(), 1) } != 1 {
        return "processor use unknown".into();
    }
    let processors = thread::available_parallelism().map_or(1, |n| n.get());
    format!(
        "load {:.2} on {processors} processors before the start",
        load[0]
    )
}
