//! The decisions of the generated subtitles that need no process, window or disk: which model to
//! use, what is still to download, progress, the audio stream of an mpv track and the arguments
//! of whisper-server.

use std::ffi::OsString;
use std::path::Path;

use lanterna_core::speech::catalog::{self, Component, ModelChoice, WhisperModel};
use lanterna_core::{Track, TrackKind};

/// What the PC offers for the recognition, from the Vulkan devices it lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gpu {
    /// No usable Vulkan device: the processor does the work (`-ng`).
    None,
    Integrated,
    Discrete,
}

/// Silence after which whisper-server is stopped, seconds.
pub const IDLE_STOP_SECS: u64 = 60;

/// The model to use. `Auto` follows the measured speed of the turbo; before there is one, a
/// discrete graphics card gets the turbo and everything else the small model.
pub fn pick_model(choice: ModelChoice, gpu: Gpu, turbo_rtf: Option<f64>) -> WhisperModel {
    match (choice, turbo_rtf) {
        (ModelChoice::Auto, None) if gpu == Gpu::Discrete => WhisperModel::Turbo,
        _ => choice.resolve(turbo_rtf),
    }
}

/// The components a run needs that are not installed, the engine first. Anything not pinned is
/// reported too: the caller refuses to download it.
pub fn missing_components(root: &Path, model: WhisperModel) -> Vec<&'static Component> {
    [&catalog::WHISPER_RUNTIME, model.component()].into_iter().filter(|c| !c.installed(root)).collect()
}

pub fn total_bytes(components: &[&Component]) -> u64 {
    components.iter().map(|c| c.size).sum()
}

/// Megabytes (10^6 bytes) rounded to the nearest, at least 1 for anything that is not empty.
pub fn megabytes(bytes: u64) -> u64 {
    if bytes == 0 { 0 } else { ((bytes + 500_000) / 1_000_000).max(1) }
}

/// Percent of a download that has `done_before` bytes behind it, `current` bytes of the present
/// file, out of `total`.
pub fn download_percent(done_before: u64, current: u64, total: u64) -> u8 {
    ((done_before + current).min(total) * 100).checked_div(total).unwrap_or(0) as u8
}

/// Percent of the file the generated subtitles cover.
pub fn coverage_percent(covered: &[(f64, f64)], duration: f64) -> u8 {
    if !(duration.is_finite() && duration > 0.0) {
        return 0;
    }
    let done: f64 = covered.iter().map(|(s, e)| (e.min(duration) - s.max(0.0)).max(0.0)).sum();
    (done / duration * 100.0).floor().clamp(0.0, 100.0) as u8
}

/// Index among the file's own audio streams (what ffmpeg's `0:a:N` counts) of the mpv audio track
/// `aid`. External audio files do not count. `None` when the track is not one of them.
pub fn audio_stream_index(tracks: &[Track], aid: Option<i64>) -> Option<u32> {
    let aid = aid?;
    let own = tracks.iter().filter(|t| t.kind == TrackKind::Audio && !t.external);
    own.enumerate().find(|(_, t)| t.id == aid).map(|(i, _)| i as u32)
}

/// The file has an audio stream of its own to recognize.
pub fn has_audio(tracks: &[Track]) -> bool {
    tracks.iter().any(|t| t.kind == TrackKind::Audio && !t.external)
}

/// The file is a local file (a stream cannot be read twice by ffmpeg cheaply, and has no cache key).
pub fn is_local_file(path: &str) -> bool {
    !path.contains("://") && Path::new(path).is_file()
}

/// The language tag of the cache key: `auto` for detection, `src-<code>` when the user fixed the
/// spoken language (a detection and a forced run give different text).
pub fn spoken_tag(language: Option<&str>) -> String {
    match language.map(str::trim).filter(|l| !l.is_empty()) {
        Some(l) => format!("src-{}", l.to_ascii_lowercase()),
        None => "auto".into(),
    }
}

/// Threads for the processor part: half of the logical processors, between 2 and 8.
pub fn thread_count(logical: usize) -> u32 {
    (logical / 2).clamp(2, 8) as u32
}

/// Arguments of `whisper-server.exe` on `127.0.0.1:<port>`.
pub fn server_args(model: &Path, port: u16, threads: u32, cpu_only: bool) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec!["-m".into(), model.as_os_str().to_owned(), "--host".into(), "127.0.0.1".into(), "--port".into(), port.to_string().into()];
    args.extend(["-t".into(), threads.to_string().into()]);
    if cpu_only {
        args.push("-ng".into());
    }
    args
}

/// Speed of one chunk in times real time; `None` when the chunk is too short to tell.
pub fn realtime_factor(chunk_secs: f64, took_secs: f64) -> Option<f64> {
    (chunk_secs >= 10.0 && took_secs > 0.0).then(|| chunk_secs / took_secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: i64, kind: TrackKind, external: bool) -> Track {
        Track { id, kind, title: None, lang: None, codec: None, default: false, forced: false, external, albumart: false }
    }

    #[test]
    fn auto_picks_the_turbo_for_a_discrete_card_until_a_speed_is_known() {
        assert_eq!(pick_model(ModelChoice::Auto, Gpu::Discrete, None), WhisperModel::Turbo);
        assert_eq!(pick_model(ModelChoice::Auto, Gpu::Integrated, None), WhisperModel::Small);
        assert_eq!(pick_model(ModelChoice::Auto, Gpu::None, None), WhisperModel::Small);
        // A measurement overrides the guess in both directions.
        assert_eq!(pick_model(ModelChoice::Auto, Gpu::Discrete, Some(1.2)), WhisperModel::Small);
        assert_eq!(pick_model(ModelChoice::Auto, Gpu::Integrated, Some(5.0)), WhisperModel::Turbo);
        // The explicit choices ignore the hardware.
        assert_eq!(pick_model(ModelChoice::Accurate, Gpu::None, None), WhisperModel::Turbo);
        assert_eq!(pick_model(ModelChoice::Fast, Gpu::Discrete, Some(20.0)), WhisperModel::Small);
    }

    #[test]
    fn everything_is_missing_in_an_empty_folder_and_the_engine_comes_first() {
        let dir = tempfile::tempdir().unwrap();
        let missing = missing_components(dir.path(), WhisperModel::Small);
        assert_eq!(missing.iter().map(|c| c.id).collect::<Vec<_>>(), ["whisper-runtime", "whisper-small-q5_1"]);
        assert_eq!(total_bytes(&missing), 19_503_782 + 190_085_487);
        // The engine is installed once its marker file is there; a model once it has the pinned size.
        let runtime = &catalog::WHISPER_RUNTIME;
        std::fs::create_dir_all(runtime.install_dir(dir.path())).unwrap();
        std::fs::write(runtime.main_file(dir.path()), b"x").unwrap();
        assert_eq!(missing_components(dir.path(), WhisperModel::Small).len(), 1);
        let model = WhisperModel::Small.component();
        std::fs::create_dir_all(model.install_dir(dir.path())).unwrap();
        std::fs::write(model.main_file(dir.path()), b"too short").unwrap();
        assert_eq!(missing_components(dir.path(), WhisperModel::Small).len(), 1, "a partial model is still missing");
    }

    #[test]
    fn megabytes_round_and_never_show_zero_for_a_real_file() {
        assert_eq!(megabytes(0), 0);
        assert_eq!(megabytes(1), 1);
        assert_eq!(megabytes(19_503_782), 20);
        assert_eq!(megabytes(574_041_195), 574);
        assert_eq!(megabytes(2_499_999), 2);
    }

    #[test]
    fn download_percent_covers_all_files_and_never_passes_100() {
        assert_eq!(download_percent(0, 0, 200), 0);
        assert_eq!(download_percent(0, 50, 200), 25);
        assert_eq!(download_percent(100, 50, 200), 75);
        assert_eq!(download_percent(100, 500, 200), 100);
        assert_eq!(download_percent(0, 10, 0), 0);
    }

    #[test]
    fn coverage_percent_counts_the_covered_seconds() {
        assert_eq!(coverage_percent(&[], 600.0), 0);
        assert_eq!(coverage_percent(&[(0.0, 30.0), (100.0, 160.0)], 600.0), 15);
        assert_eq!(coverage_percent(&[(0.0, 600.0)], 600.0), 100);
        assert_eq!(coverage_percent(&[(590.0, 700.0)], 600.0), 1, "the part beyond the end does not count");
        assert_eq!(coverage_percent(&[(0.0, 10.0)], 0.0), 0);
        assert_eq!(coverage_percent(&[(0.0, 10.0)], f64::NAN), 0);
        assert_eq!(coverage_percent(&[(0.0, 299.9)], 600.0), 49, "rounded down: 100 means done");
    }

    #[test]
    fn the_audio_index_counts_the_files_own_audio_streams() {
        let tracks = vec![
            track(1, TrackKind::Video, false),
            track(1, TrackKind::Audio, false),
            track(2, TrackKind::Audio, false),
            track(3, TrackKind::Audio, true),
            track(1, TrackKind::Subtitle, false),
        ];
        assert_eq!(audio_stream_index(&tracks, Some(1)), Some(0));
        assert_eq!(audio_stream_index(&tracks, Some(2)), Some(1));
        assert_eq!(audio_stream_index(&tracks, Some(3)), None, "an external audio file is not in the media file");
        assert_eq!(audio_stream_index(&tracks, Some(9)), None);
        assert_eq!(audio_stream_index(&tracks, None), None);
        // mpv ids need not start at 1 or be contiguous.
        let odd = vec![track(5, TrackKind::Audio, false), track(9, TrackKind::Audio, false)];
        assert_eq!(audio_stream_index(&odd, Some(9)), Some(1));
        assert!(has_audio(&tracks) && !has_audio(&[track(3, TrackKind::Audio, true), track(1, TrackKind::Video, false)]));
    }

    #[test]
    fn streams_and_missing_files_are_not_local() {
        assert!(!is_local_file("https://example.com/a.mkv"));
        assert!(!is_local_file("rtsp://host/stream"));
        assert!(!is_local_file("C:/no/such/file.mkv"));
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.mkv");
        std::fs::write(&file, b"x").unwrap();
        assert!(is_local_file(&file.to_string_lossy()));
    }

    #[test]
    fn the_cache_tag_tells_a_forced_language_from_detection() {
        assert_eq!(spoken_tag(None), "auto");
        assert_eq!(spoken_tag(Some("")), "auto");
        assert_eq!(spoken_tag(Some("IT")), "src-it");
    }

    #[test]
    fn server_arguments_bind_to_loopback_and_force_the_processor_on_request() {
        let args = server_args(Path::new("C:/m/ggml.bin"), 8123, 6, false);
        let line: Vec<_> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(line.join(" "), "-m C:/m/ggml.bin --host 127.0.0.1 --port 8123 -t 6");
        let cpu = server_args(Path::new("m"), 1, 2, true);
        assert_eq!(cpu.last().unwrap(), "-ng");
        assert_eq!((thread_count(1), thread_count(12), thread_count(64)), (2, 6, 8));
    }

    #[test]
    fn the_realtime_factor_ignores_short_chunks() {
        assert_eq!(realtime_factor(30.0, 3.0), Some(10.0));
        assert_eq!(realtime_factor(5.0, 1.0), None);
        assert_eq!(realtime_factor(30.0, 0.0), None);
    }
}
