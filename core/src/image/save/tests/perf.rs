//! Times of a save of 12 megapixels, step by step, and what to try on real files. Ignored: they print.
//!
//! `cargo test -p lanterna-core --release --lib image::save::tests::perf -- --ignored --nocapture`

use std::time::{Duration, Instant};

use super::common::*;
use super::save::{copy, exposure, jpeg};
use crate::image::edit::{Adjustments, Chain, ColorSpace};
use crate::image::save::jpeg_out::{Metadata, QUALITY, encode_jpeg};
use crate::image::save::policy_facts;
use crate::image::save::source::{Env, read};

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort();
    times[times.len() / 2]
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn peak_megabytes() -> f64 {
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        size: u32,
        faults: u32,
        peak_working_set: usize,
        rest: [usize; 7],
    }
    unsafe extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, counters: *mut Counters, size: u32) -> i32;
    }
    let mut counters = Counters {
        size: std::mem::size_of::<Counters>() as u32,
        ..Counters::default()
    };
    // SAFETY: the structure has the layout of PROCESS_MEMORY_COUNTERS and its size is given.
    unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.size) };
    counters.peak_working_set as f64 / 1_048_576.0
}

#[cfg(not(windows))]
fn peak_megabytes() -> f64 {
    f64::NAN
}

#[test]
#[ignore = "prints times; run in release"]
fn a_save_of_12_megapixels_by_step() {
    let dir = folder();
    let block = exif(Fixture {
        orientation: 6,
        size: (3000, 4000),
        ..Fixture::default()
    });
    let icc = crate::image::save::profile::display_p3_icc();
    let picture = gradient(4000, 3000);
    let path = jpeg(dir.path(), "twelve.jpg", &picture, Some(&block), Some(&icc));
    drop(picture);
    println!(
        "input: 4000x3000 JPEG, {} KB, peak before {:.0} MB",
        std::fs::metadata(&path).unwrap().len() / 1024,
        peak_megabytes()
    );
    let adjustments = Adjustments {
        straighten: 2.0,
        ..exposure()
    };
    let cache = dir.path().join("cache");
    let mut steps: Vec<[Duration; 6]> = Vec::new();
    for _ in 0..5 {
        let mut t = [Duration::ZERO; 6];
        let began = Instant::now();
        let facts = policy_facts(&path);
        t[0] = began.elapsed();
        let began = Instant::now();
        let source = read(
            &path,
            &facts,
            &Env {
                cache_dir: &cache,
                mpv: None,
                cancel: &running(),
                kept: None,
                whole: false,
                grey_profiles: false,
            },
        )
        .unwrap();
        t[1] = began.elapsed();
        let began = Instant::now();
        let size = (source.pixels.width(), source.pixels.height());
        let chain = Chain::new(&adjustments, &ColorSpace::srgb(), size);
        let edited = chain.render(&source.pixels, &running()).unwrap();
        t[2] = began.elapsed();
        let began = Instant::now();
        let bytes = encode_jpeg(&edited, QUALITY, Metadata::default()).unwrap();
        t[3] = began.elapsed();
        let began = Instant::now();
        let out = dir.path().join("out.jpg");
        std::fs::write(&out, &bytes).unwrap();
        t[4] = began.elapsed();
        let began = Instant::now();
        let saved = copy(&path, &adjustments);
        t[5] = began.elapsed();
        std::fs::remove_file(saved.path).unwrap();
        steps.push(t);
    }
    let name = [
        "sniff and metadata",
        "decode and turn upright",
        "chain render",
        "JPEG encode",
        "write",
        "whole save",
    ];
    for (i, name) in name.iter().enumerate() {
        println!(
            "{name:>26}: {:>7.0} ms",
            median(steps.iter().map(|t| t[i]).collect()).as_secs_f64() * 1000.0
        );
    }
    println!(
        "peak working set after: {:.0} MB (the picture is 36 MB as RGB)",
        peak_megabytes()
    );
}

/// Saves every picture of the folder `LANTERNA_EDIT_SAMPLES` (a copy of each is made in a new
/// folder first) with an exposure edit, and prints what came out.
#[test]
#[ignore = "needs LANTERNA_EDIT_SAMPLES"]
fn the_pictures_of_a_folder() {
    use crate::engine::mpv::MpvLib;
    use crate::image::save::{Mode, SaveRequest, save};
    let Some(source) = std::env::var_os("LANTERNA_EDIT_SAMPLES").map(std::path::PathBuf::from)
    else {
        eprintln!("SKIPPED: LANTERNA_EDIT_SAMPLES");
        return;
    };
    let lib = std::env::var_os("LANTERNA_MPV_DLL")
        .and_then(|p| MpvLib::load(std::path::Path::new(&p)).ok());
    let dir = folder();
    for entry in std::fs::read_dir(&source).unwrap().flatten() {
        let from = entry.path();
        if !from.is_file() {
            continue;
        }
        let to = dir.path().join(entry.file_name());
        std::fs::copy(&from, &to).unwrap();
        let began = Instant::now();
        let result = save(
            &SaveRequest {
                source: &to,
                original: None,
                adjustments: &exposure(),
                mode: Mode::Copy,
                cache_dir: &dir.path().join("cache"),
                mpv: lib.as_ref(),
            },
            &running(),
        );
        let took = began.elapsed().as_millis();
        match result {
            Ok(saved) => println!(
                "{:<40} -> {:<32} {:>4} ms {:?} {}x{} {} KB dropped {:?}",
                entry.file_name().to_string_lossy(),
                saved.path.file_name().unwrap().to_string_lossy(),
                took,
                saved.format,
                saved.size.0,
                saved.size.1,
                saved.bytes / 1024,
                saved.dropped
            ),
            Err(error) => println!(
                "{:<40} -> {error} ({took} ms)",
                entry.file_name().to_string_lossy()
            ),
        }
    }
}
