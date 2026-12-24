//! Integration tests of keyframe indexing and HLS playlist generation on repository samples,
//! compared against `ffprobe -skip_frame nokey` when available.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use lanterna_core::cast::hls::{IndexError, KeyframeIndex, MediaPlaylist, read_keyframes};

mod common;
use common::paths::{repo_root, sample};

fn ffprobe_bin() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "ffprobe.exe"
    } else {
        "ffprobe"
    };
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
}

fn ffprobe_keyframes(ffprobe: &Path, path: &Path) -> Option<(Vec<f64>, Option<f64>)> {
    let out = Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-skip_frame",
            "nokey",
            "-show_entries",
            "frame=pts_time",
            "-of",
            "default=nw=1:nk=1",
        ])
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let mut times: Vec<f64> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.trim().parse::<f64>().ok())
        .collect();
    times.sort_by(|a, b| a.total_cmp(b));
    times.dedup_by(|a, b| (*a - *b).abs() < 1e-6);

    let dur_out = Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=start_time,duration",
            "-of",
            "default=nw=1:nk=1",
        ])
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let dur_lines: Vec<f64> = String::from_utf8_lossy(&dur_out.stdout)
        .lines()
        .map(|l| l.trim().parse::<f64>().unwrap_or(0.0))
        .collect();
    let dur = match dur_lines.as_slice() {
        [start, d] if *d > 0.0 => Some(start.max(0.0) + *d),
        [d] if *d > 0.0 => Some(*d),
        _ => None,
    };
    Some((times, dur))
}

fn assert_matches_ffprobe(path: &Path, idx: &KeyframeIndex, ffprobe: &Path) {
    let Some((probe_kfs, probe_dur)) = ffprobe_keyframes(ffprobe, path) else {
        panic!("ffprobe failed on {}", path.display());
    };
    assert_eq!(
        idx.keyframes.len(),
        probe_kfs.len(),
        "keyframe count mismatch on {}: index={} vs ffprobe={}\nindex={:?}\nffprobe={:?}",
        path.display(),
        idx.keyframes.len(),
        probe_kfs.len(),
        idx.keyframes
            .iter()
            .take(10)
            .map(|d| d.as_secs_f64())
            .collect::<Vec<_>>(),
        &probe_kfs[..probe_kfs.len().min(10)]
    );
    for (i, (ours, theirs)) in idx.keyframes.iter().zip(probe_kfs.iter()).enumerate() {
        let diff = (ours.as_secs_f64() - *theirs).abs();
        assert!(
            diff <= 0.002,
            "{} keyframe #{i}: ours={:.6} vs ffprobe={:.6} (diff={diff:.6})",
            path.display(),
            ours.as_secs_f64(),
            theirs
        );
    }
    if let (Some(ours), Some(theirs)) = (idx.duration, probe_dur) {
        let diff = (ours.as_secs_f64() - theirs).abs();
        assert!(
            diff <= 0.05,
            "{} duration: ours={:.6} vs ffprobe={:.6}",
            path.display(),
            ours.as_secs_f64(),
            theirs
        );
    }
}

fn check_playlist_invariants(idx: &KeyframeIndex, path: &Path) {
    let dur = idx.duration.expect("sample declares duration");
    let copied = MediaPlaylist::copied(&idx.keyframes, dur).expect("copied playlist");
    assert_eq!(
        copied
            .segments()
            .iter()
            .map(|s| s.duration)
            .sum::<Duration>(),
        dur,
        "copied sum mismatch on {}",
        path.display()
    );
    let m3u8 = copied.render(Some("init.mp4"), |i| format!("seg-{i}.m4s"));
    assert!(m3u8.contains("#EXT-X-PLAYLIST-TYPE:VOD"));
    assert!(m3u8.contains("#EXT-X-ENDLIST"));
    assert!(m3u8.contains("#EXT-X-MAP:URI=\"init.mp4\""));
    for seg in copied.segments() {
        let rounded = seg.duration.as_secs() + u64::from(seg.duration.subsec_nanos() > 0);
        assert!(rounded <= copied.target_duration());
        assert_eq!(
            copied.segment_at(seg.start).map(|s| s.index),
            Some(seg.index)
        );
    }

    let trans = MediaPlaylist::transcoded(dur).expect("transcoded playlist");
    assert_eq!(
        trans
            .segments()
            .iter()
            .map(|s| s.duration)
            .sum::<Duration>(),
        dur
    );
}

#[test]
fn repo_samples_match_ffprobe_and_build_valid_playlists() {
    let samples = [
        "h264-1080p.mp4",
        "hevc10-hdr10-2160p.mp4",
        "rotated-90.mp4",
        "subtitle-sync.mov",
        "360-equirect-mono.mkv",
        "360-equirect-mono.mp4",
        "360-equirect-mono-audio.mp4",
        "360-equirect-nometa.mp4",
        "360-equirect-stereo-tb.mp4",
        "360-equirect-v1.mp4",
        "multi-audio-subs.mkv",
        "series/Some Show - S01E01 - Pilot.mkv",
        "gopro-max/GS010001.360",
        "insta360/VID_20990101_000000_00_001.insv",
        "insta360/CAM_20990101000000_0001_D.OSV",
    ];

    let ffprobe = ffprobe_bin();
    let mut checked = 0usize;
    for rel in samples {
        let path = sample(rel, false);
        if !path.is_file() {
            eprintln!("SKIPPED: {} missing", path.display());
            continue;
        }
        let idx = read_keyframes(&path).unwrap_or_else(|e| {
            panic!("failed to index {}: {e}", path.display());
        });
        assert!(!idx.keyframes.is_empty());
        check_playlist_invariants(&idx, &path);
        if let Some(ref fp) = ffprobe {
            assert_matches_ffprobe(&path, &idx, fp);
        }
        checked += 1;
    }
    if ffprobe.is_none() && checked > 0 {
        eprintln!("SKIPPED ffprobe comparison: ffprobe not on PATH");
    }

    let truncated = sample("truncated.mp4", false);
    if truncated.is_file() {
        assert_eq!(read_keyframes(&truncated), Err(IndexError::NoIndex));
    }
    let ts = sample("mpeg2-interlaced.ts", false);
    if ts.is_file() {
        assert_eq!(read_keyframes(&ts), Err(IndexError::UnsupportedContainer));
    }
    let _ = repo_root();
}

#[test]
fn ffmpeg_bframes_and_mid_frame_edits_match_ffprobe() {
    let Some(fp) = ffprobe_bin() else {
        eprintln!("SKIPPED: ffprobe not on PATH");
        return;
    };
    let ffmpeg = fp.with_file_name(if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    });
    if !ffmpeg.is_file() {
        eprintln!("SKIPPED: ffmpeg not beside ffprobe");
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src_b.mp4");
    let ok = Command::new(&ffmpeg)
        .args([
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x90:rate=25:duration=4",
            "-c:v",
            "libx264",
            "-bf",
            "2",
            "-g",
            "25",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&src)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        eprintln!("SKIPPED: ffmpeg libx264 unavailable");
        return;
    }

    let cut_mid = dir.path().join("cut_mid.mp4");
    assert!(
        Command::new(&ffmpeg)
            .args(["-y", "-ss", "0.06", "-i"])
            .arg(&src)
            .args(["-c", "copy"])
            .arg(&cut_mid)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    );

    let shift_pos = dir.path().join("shift_pos.mp4");
    assert!(
        Command::new(&ffmpeg)
            .args(["-y", "-itsoffset", "0.06", "-i"])
            .arg(&src)
            .args(["-c", "copy"])
            .arg(&shift_pos)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    );

    let cut_v1_mid = dir.path().join("cut_v1_mid.mp4");
    assert!(
        Command::new(&ffmpeg)
            .args(["-y", "-ss", "0.06", "-i"])
            .arg(&src)
            .args(["-c", "copy", "-movflags", "+negative_cts_offsets"])
            .arg(&cut_v1_mid)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap()
            .success()
    );

    for p in [&src, &cut_mid, &shift_pos, &cut_v1_mid] {
        let idx = read_keyframes(p).unwrap();
        assert_matches_ffprobe(p, &idx, &fp);
    }
    // `cut_mid.mp4` starts mid-GOP (first keyframe at 0.92 s), so copied HLS refuses it.
    let cut_idx = read_keyframes(&cut_mid).unwrap();
    assert!(MediaPlaylist::copied(&cut_idx.keyframes, cut_idx.duration.unwrap()).is_none());
}

#[test]
fn large_real_camera_file_indexes_fast_when_present() {
    let big = Path::new(r"C:\WebDev\campioni-360\zenodo\GS010513.360");
    if !big.is_file() {
        eprintln!("SKIPPED: {} not found", big.display());
        return;
    }
    let t = Instant::now();
    let idx = read_keyframes(big).expect("4 GB 360 file indexes cleanly");
    let elapsed = t.elapsed();
    assert!(!idx.keyframes.is_empty());
    assert!(
        elapsed < Duration::from_secs(1),
        "indexing 4 GB file took {elapsed:?}"
    );
}
