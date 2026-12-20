//! Integration tests of the intro fingerprint with the real `ffmpeg.exe`: three generated episodes that share an
//! opening (skipped when the samples or ffmpeg are missing), and, as an ignored test, two real seasons on a
//! read-only share (`cargo test -p lanterna-core --test intro -- --ignored --nocapture`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use lanterna_core::media::intro::{Found, IntroMark, MarkInfo, mark_file, search_file};

mod common;
use common::paths::repo_root;

fn ffmpeg() -> Option<PathBuf> {
    #[cfg(windows)]
    let path = Some(repo_root().join("vendor").join("libmpv").join("ffmpeg.exe"));
    #[cfg(not(windows))]
    let path = std::env::var_os("PATH").and_then(|p| {
        std::env::split_paths(&p)
            .map(|d| d.join("ffmpeg"))
            .find(|c| c.is_file())
    });
    path.filter(|p| p.is_file())
}

fn stop() -> Arc<AtomicBool> {
    Arc::new(AtomicBool::new(false))
}

fn info() -> MarkInfo {
    MarkInfo {
        audio_index: 0,
        language: Some("eng".into()),
        episode_seconds: 0.0,
    }
}

fn near(found: Option<Found>, start: f64, end: f64, tolerance: f64, what: &str) {
    let found = found.unwrap_or_else(|| panic!("{what}: no intro found"));
    assert!(
        (found.start - start).abs() <= tolerance && (found.end - end).abs() <= tolerance,
        "{what}: found {:.1}-{:.1}, expected {start:.1}-{end:.1}",
        found.start,
        found.end
    );
}

#[test]
fn generated_episodes_share_an_intro_at_different_offsets() {
    let Some(ffmpeg) = ffmpeg() else {
        eprintln!("SKIPPED: ffmpeg missing");
        return;
    };
    let dir = repo_root().join("samples").join("series-intro");
    let episode = |n: u32| dir.join(format!("Intro Show - S01E0{n}.mkv"));
    if !episode(1).is_file() {
        eprintln!("SKIPPED: samples/series-intro missing (run tools/make-samples.sh)");
        return;
    }
    let stop = stop();
    let mark = mark_file(&ffmpeg, &episode(1), 4.0, 24.0, &info(), &stop).unwrap();
    assert!(mark.hash_count() > 100);
    near(
        search_file(&ffmpeg, &episode(1), &mark, &stop).unwrap(),
        4.0,
        24.0,
        2.5,
        "episode 1",
    );
    near(
        search_file(&ffmpeg, &episode(2), &mark, &stop).unwrap(),
        12.0,
        32.0,
        2.5,
        "episode 2",
    );
    near(
        search_file(&ffmpeg, &episode(3), &mark, &stop).unwrap(),
        22.0,
        42.0,
        2.5,
        "episode 3",
    );
    // Another show's sound is not this intro.
    let other = repo_root()
        .join("samples")
        .join("series")
        .join("Some Show - S01E02 - Second.mkv");
    if other.is_file() {
        assert_eq!(search_file(&ffmpeg, &other, &mark, &stop).unwrap(), None);
    }
}

/// Where the real seasons are (`LANTERNA_INTRO_NAS` names the folder that holds `Shows`).
fn nas() -> PathBuf {
    std::env::var_os("LANTERNA_INTRO_NAS")
        .map_or_else(|| PathBuf::from(r"Z:\Jellyfin"), PathBuf::from)
}

fn season(
    ffmpeg: &Path,
    folder: &Path,
    files: &[PathBuf],
    marked: usize,
    range: (f64, f64),
    expected: &[(usize, Option<(f64, f64)>)],
) {
    let stop = stop();
    let started = Instant::now();
    let mark: IntroMark =
        mark_file(ffmpeg, &files[marked], range.0, range.1, &info(), &stop).unwrap();
    eprintln!(
        "{}: marked {} in {:.1} s ({} hashes)",
        folder.display(),
        files[marked].display(),
        started.elapsed().as_secs_f64(),
        mark.hash_count()
    );
    for &(index, want) in expected {
        let started = Instant::now();
        let found = search_file(ffmpeg, &files[index], &mark, &stop).unwrap();
        eprintln!(
            "  {}: {found:?} in {:.1} s",
            files[index].file_name().unwrap().to_string_lossy(),
            started.elapsed().as_secs_f64()
        );
        match want {
            Some((start, end)) => near(found, start, end, 3.0, &files[index].display().to_string()),
            None => assert_eq!(found, None, "{}", files[index].display()),
        }
    }
}

fn files_of(folder: &Path, extension: &str) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == extension))
        .collect();
    files.sort();
    files
}

/// Marks the intro of one episode of two real seasons and finds it in the others. The expected
/// positions are those a waveform correlation found in the same files (±3 s).
#[test]
#[ignore = "needs the read-only share with the two seasons"]
fn real_seasons_mark_one_episode_and_find_the_intro_in_the_others() {
    let ffmpeg = ffmpeg().expect("ffmpeg");
    let shows = nas().join("Shows");
    // Severance S01: the pilot has another intro; E02 is marked.
    let severance = shows.join("Severance (2022)").join("Season 01");
    let files = files_of(&severance, "mkv");
    assert_eq!(files.len(), 9);
    season(
        &ffmpeg,
        &severance,
        &files,
        1,
        (328.3, 408.55),
        &[
            (0, None),
            (1, Some((328.3, 408.55))),
            (2, Some((133.2, 213.0))),
            (3, Some((235.3, 315.5))),
            (4, Some((166.9, 247.4))),
            (5, Some((121.8, 202.3))),
            (6, Some((349.4, 428.6))),
            (7, Some((199.6, 279.8))),
            (8, Some((148.1, 227.9))),
        ],
    );
    // The Punisher S01: E01 is marked.
    let punisher = shows.join("Marvel's The Punisher (2017)").join("Season 01");
    let files = files_of(&punisher, "avi");
    assert_eq!(files.len(), 13);
    season(
        &ffmpeg,
        &punisher,
        &files,
        0,
        (262.0, 332.2),
        &[
            (1, Some((403.6, 473.9))),
            (2, Some((152.9, 222.7))),
            (3, Some((74.2, 144.0))),
            (4, Some((153.2, 223.7))),
            (5, Some((205.6, 275.9))),
            (6, Some((321.8, 392.1))),
            (7, Some((343.5, 413.8))),
            (8, Some((248.4, 318.4))),
            (9, Some((171.7, 241.7))),
            (10, Some((150.3, 220.8))),
            (11, Some((381.4, 451.6))),
            (12, Some((293.7, 363.7))),
        ],
    );
}

/// A 16 kHz mono WAVE file of `seconds` of stepped tones, written without ffmpeg.
fn write_tones(path: &Path, seconds: usize) {
    let samples = 16_000 * seconds;
    let mut data = Vec::with_capacity(samples * 2);
    let (mut phase, mut freq, mut seed) = (0.0f32, 440.0f32, 12345u32);
    for i in 0..samples {
        if i % 4000 == 0 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            freq = 200.0 + (seed >> 16) as f32 / 65536.0 * 3000.0;
        }
        phase += 2.0 * std::f32::consts::PI * freq / 16_000.0;
        let tone = phase.sin() + (phase * 1.5).sin() + (phase * 0.37).sin();
        data.extend_from_slice(&((tone * 4000.0) as i16).to_le_bytes());
    }
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    for field in [16u32, 0x0001_0001, 16_000, 32_000, 0x0010_0002] {
        wav.extend_from_slice(&field.to_le_bytes());
    }
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
    wav.extend_from_slice(&data);
    std::fs::write(path, wav).unwrap();
}

/// How long marking and searching one local file takes: the file named by `LANTERNA_INTRO_FILE`, else a
/// generated 15-minute one. Prints the times; fails only when a search takes more than a minute.
#[test]
#[ignore = "takes a while; prints the times"]
fn searching_a_fifteen_minute_local_file_is_quick() {
    let ffmpeg = ffmpeg().expect("ffmpeg");
    let dir = tempfile::tempdir().unwrap();
    let file = std::env::var_os("LANTERNA_INTRO_FILE").map_or_else(
        || {
            let path = dir.path().join("long.wav");
            write_tones(&path, 900);
            path
        },
        PathBuf::from,
    );
    let stop = stop();
    let at: f64 = std::env::var("LANTERNA_INTRO_AT").map_or(100.0, |v| v.parse().unwrap());
    let started = Instant::now();
    let first_track = MarkInfo {
        language: None,
        ..info()
    };
    let mark = mark_file(&ffmpeg, &file, at, at + 30.0, &first_track, &stop).unwrap();
    eprintln!(
        "marked 30 s in {:.2} s ({} hashes)",
        started.elapsed().as_secs_f64(),
        mark.hash_count()
    );
    let started = Instant::now();
    let found = search_file(&ffmpeg, &file, &mark, &stop).unwrap();
    let took = started.elapsed();
    eprintln!("searched 900 s in {:.2} s: {found:?}", took.as_secs_f64());
    assert!(took.as_secs() < 60);
}
