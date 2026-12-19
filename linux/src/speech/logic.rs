//! The decisions of the generated subtitles that need no process, window or disk: which model to
//! use, what is still to download, progress, the audio stream of an mpv track and the arguments
//! of whisper-server. The translation helpers live here too, for the translation feature.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use lanterna_core::speech::catalog::{
    self, Component, ModelChoice, TranslationModel, WhisperModel,
};
use lanterna_core::{Track, TrackKind};

use super::gpu::GpuInfo;
use super::models::Placement;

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

/// The components a run needs that are not installed, the engine first. `engine` is the engine
/// component when the engine has to be downloaded (none was found on this system), else `None`.
/// Anything not pinned is reported too: the caller refuses to download it.
pub fn missing_components(
    root: &Path,
    engine: Option<&'static Component>,
    model: WhisperModel,
) -> Vec<&'static Component> {
    engine
        .into_iter()
        .chain([model.component()])
        .filter(|c| !c.installed(root))
        .collect()
}

pub fn total_bytes(components: &[&Component]) -> u64 {
    components.iter().map(|c| c.size).sum()
}

/// Megabytes (10^6 bytes) rounded to the nearest, at least 1 for anything that is not empty.
pub fn megabytes(bytes: u64) -> u64 {
    if bytes == 0 {
        0
    } else {
        ((bytes + 500_000) / 1_000_000).max(1)
    }
}

/// Percent of a download that has `done_before` bytes behind it, `current` bytes of the present
/// file, out of `total`.
pub fn download_percent(done_before: u64, current: u64, total: u64) -> u8 {
    ((done_before + current).min(total) * 100)
        .checked_div(total)
        .unwrap_or(0) as u8
}

/// Percent of the file the generated subtitles cover.
pub fn coverage_percent(covered: &[(f64, f64)], duration: f64) -> u8 {
    if !(duration.is_finite() && duration > 0.0) {
        return 0;
    }
    let done: f64 = covered
        .iter()
        .map(|(s, e)| (e.min(duration) - s.max(0.0)).max(0.0))
        .sum();
    (done / duration * 100.0).floor().clamp(0.0, 100.0) as u8
}

/// Index among the file's own audio streams (what ffmpeg's `0:a:N` counts) of the mpv audio track
/// `aid`. External audio files do not count. `None` when the track is not one of them.
pub fn audio_stream_index(tracks: &[Track], aid: Option<i64>) -> Option<u32> {
    let aid = aid?;
    let own = tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Audio && !t.external);
    own.enumerate()
        .find(|(_, t)| t.id == aid)
        .map(|(i, _)| i as u32)
}

/// The viewer left the audio stream `left` for another: whether the generated subtitles move to
/// the new audio. They do when they are the subtitles shown and say what that audio said: they were
/// made from it, or they are in its language. Any other subtitles (a translation, English text
/// under Italian audio) stay what they are, and the generation that feeds them goes on.
pub fn follows_audio(
    shown_is_generated: bool,
    generated_stream: Option<u32>,
    generated_language: Option<&str>,
    left: u32,
    left_language: Option<&str>,
) -> bool {
    let Some(stream) = generated_stream.filter(|_| shown_is_generated) else {
        return false;
    };
    let same_language = generated_language
        .zip(left_language)
        .is_some_and(|(g, l)| lanterna_core::speech::lang::is_same_language(g, l));
    stream == left || same_language
}

/// What the generated subtitles say, for [`follows_audio`]: the stream and language of the entry
/// shown, or, when a run on another stream feeds the track (it moved there on a quick earlier
/// switch and has not shown its text yet), that stream, whose language is not known yet.
pub fn generated_source(
    run_stream: Option<u32>,
    shown_stream: Option<u32>,
    shown_language: Option<&str>,
) -> (Option<u32>, Option<String>) {
    match run_stream {
        Some(run) if shown_stream != Some(run) => (Some(run), None),
        _ => (shown_stream, shown_language.map(str::to_string)),
    }
}

/// A cache entry found for `audio_index` is shown: when nothing generates, or when the run that
/// moved to that audio has not shown its own text yet (it shows the same entry once its engine
/// is ready, which may take a download).
pub fn shows_cached(run_stream: Option<u32>, shown_stream: Option<u32>, audio_index: u32) -> bool {
    run_stream.is_none_or(|run| run == audio_index && shown_stream != Some(audio_index))
}

/// The file has an audio stream of its own to recognize.
pub fn has_audio(tracks: &[Track]) -> bool {
    tracks
        .iter()
        .any(|t| t.kind == TrackKind::Audio && !t.external)
}

/// The path names a file on a disk (an absolute path without a URL scheme), not a stream: ffmpeg
/// cannot cheaply read a stream twice and it has no cache key. Decided by the spelling alone, so it
/// is cheap enough for the window thread; the player loaded the file, so it is there.
pub fn is_local_file(path: &str) -> bool {
    path.starts_with('/') && !path.contains("://")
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

/// Arguments of `whisper-server` on `127.0.0.1:<port>`.
pub fn server_args(model: &Path, port: u16, threads: u32, cpu_only: bool) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        "-m".into(),
        model.as_os_str().to_owned(),
        "--host".into(),
        "127.0.0.1".into(),
        "--port".into(),
        port.to_string().into(),
    ];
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

/// Why a translation request failed, in the terms the user needs: the on-screen message names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranslateFail {
    Network,
    Timeout,
    Server(u16),
    Other,
}

pub fn translate_failure(e: &lanterna_core::speech::SpeechError) -> TranslateFail {
    use lanterna_core::speech::SpeechError as E;
    match e {
        E::Status { code, .. } => TranslateFail::Server(*code),
        E::Timeout => TranslateFail::Timeout,
        E::Io(_) | E::Http(_) => TranslateFail::Network,
        E::Unsupported(_) | E::Parse(_) | E::BadBatch(_) => TranslateFail::Other,
    }
}

/// A failure that retrying cannot fix: an answer that cannot be understood. The translation stops at once.
pub fn is_final(fail: TranslateFail) -> bool {
    !matches!(
        fail,
        TranslateFail::Network | TranslateFail::Timeout | TranslateFail::Server(_)
    )
}

/// The language the translation goes into: the first preferred subtitle language when it is one the
/// prompt can name, else the interface language.
pub fn translation_target(preferred: &[String], interface: &str) -> String {
    preferred
        .iter()
        .map(|p| p.trim())
        .find(|p| !p.is_empty() && lanterna_core::speech::lang::english_name(p).is_some())
        .map_or_else(|| interface.to_string(), str::to_string)
}

/// Whether the selected subtitle can be translated into the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TranslateAvail {
    Ready,
    /// The text is already in the target language.
    SameLanguage,
    /// Picture subtitles (PGS, VobSub) have no text.
    Pictures,
    /// No subtitle is selected.
    NoSubtitle,
}

/// mpv names image codecs `hdmv_pgs_subtitle`, `dvd_subtitle`, `dvb_subtitle`, `xsub`.
pub fn is_image_codec(codec: Option<&str>) -> bool {
    codec.is_some_and(|c| {
        let c = c.to_ascii_lowercase();
        c.contains("pgs")
            || c.contains("dvd_sub")
            || c.contains("dvb_sub")
            || c.contains("vobsub")
            || c == "xsub"
    })
}

pub fn translate_avail(
    selected: Option<&Track>,
    spoken: Option<&str>,
    target: &str,
) -> TranslateAvail {
    let Some(track) = selected else {
        return TranslateAvail::NoSubtitle;
    };
    if is_image_codec(track.codec.as_deref()) {
        return TranslateAvail::Pictures;
    }
    match spoken.filter(|l| !l.trim().is_empty()) {
        Some(lang) if lanterna_core::speech::lang::is_same_language(lang, target) => {
            TranslateAvail::SameLanguage
        }
        _ => TranslateAvail::Ready,
    }
}

/// What to say in the log about a failed request: the status and a fixed short reason, or the plain
/// description of a transport error. Never the body of an answer, which may repeat what was sent.
pub fn describe_failure(e: &lanterna_core::speech::SpeechError) -> String {
    use lanterna_core::speech::SpeechError as E;
    match e {
        E::Status { code, .. } => {
            let reason = match code {
                401 => "key refused",
                403 => "forbidden",
                404 => "model or address not found",
                402 | 429 => "no credit or too many requests",
                300..=399 => "redirect not followed",
                500..=599 => "server error",
                _ => "request refused",
            };
            format!("status {code} ({reason})")
        }
        other => other.to_string(),
    }
}

/// The stretches of the chunk `(start, end)` that count as done when the lines in `failed` could not be
/// translated: the chunk without those lines (clamped to the chunk). Empty when nothing is left.
pub fn done_ranges(chunk: (f64, f64), failed: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut failed: Vec<(f64, f64)> = failed
        .iter()
        .map(|&(s, e)| (s.max(chunk.0), e.min(chunk.1)))
        .filter(|r| r.1 > r.0)
        .collect();
    failed.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::new();
    let mut at = chunk.0;
    for (s, e) in failed {
        if s > at {
            out.push((at, s));
        }
        at = at.max(e);
    }
    if at < chunk.1 {
        out.push((at, chunk.1));
    }
    out
}

/// Seconds not covered by `covered` inside `[0, duration]`, as ranges: what a translation cannot do
/// yet because the text it translates has not been generated.
pub fn gaps(covered: &[(f64, f64)], duration: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    let mut at = 0.0;
    for &(s, e) in covered {
        if s > at {
            out.push((at, s));
        }
        at = at.max(e);
    }
    if at < duration {
        out.push((at, duration));
    }
    out
}

/// The models cannot be deleted while work is using them: a download, a recognizer that is starting
/// or recognizing, a translation that is starting or translating. A run that only waits for the
/// playback to move, or for the text to translate, is stopped for the deletion instead.
pub fn models_busy(generating: Option<super::Phase>, translating: Option<super::TPhase>) -> bool {
    use super::{Phase, TPhase};
    matches!(
        generating,
        Some(Phase::Preparing | Phase::Downloading(_) | Phase::Generating)
    ) || matches!(
        translating,
        Some(TPhase::Preparing | TPhase::Downloading | TPhase::Starting | TPhase::Translating)
    )
}

/// Arguments of `llama-server` for the translation model on `127.0.0.1:<port>`: on the graphics
/// card, every layer offloaded; on the processor, no offloading (`-ngl 0 --device none`) and the
/// given thread count; always a context for a batch of ten lines and no web page.
pub fn llama_args(model: &Path, port: u16, placement: Placement, threads: u32) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        "-m".into(),
        model.as_os_str().to_owned(),
        "--host".into(),
        "127.0.0.1".into(),
        "--port".into(),
        port.to_string().into(),
    ];
    match placement {
        Placement::Gpu => {
            args.extend(["-ngl", "99", "-c", "4096", "--no-webui"].map(OsString::from))
        }
        Placement::Cpu => args.extend(
            [
                "-ngl",
                "0",
                "--device",
                "none",
                "-t",
                threads.to_string().as_str(),
                "-c",
                "4096",
                "--no-webui",
            ]
            .map(OsString::from),
        ),
    }
    args
}

/// Environment overrides for `whisper-server` and `llama-server`: pins `GGML_VK_VISIBLE_DEVICES` to
/// the Vulkan device the hardware reading chose on the graphics card path, and removes it on the
/// processor path so the child cannot inherit a setting of the parent.
pub fn server_env(gpu: &GpuInfo, placement: Placement) -> Vec<(OsString, Option<OsString>)> {
    let value = match placement {
        Placement::Gpu if gpu.kind != Gpu::None => Some(OsString::from(gpu.index.to_string())),
        _ => None,
    };
    vec![(OsString::from("GGML_VK_VISIBLE_DEVICES"), value)]
}

/// The components a local translation with `model` needs that are not installed, the engine first
/// (`engine` as for [`missing_components`]).
pub fn missing_translation_components(
    root: &Path,
    engine: Option<&'static Component>,
    model: TranslationModel,
) -> Vec<&'static Component> {
    engine
        .into_iter()
        .chain([model.component()])
        .filter(|c| !c.installed(root))
        .collect()
}

/// Existing legacy translation model files (the old Gemma model) under `root/translation/`.
pub fn legacy_translation_files(root: &Path) -> Vec<PathBuf> {
    let dir = root.join("translation");
    catalog::LEGACY_TRANSLATION_FILES
        .iter()
        .map(|name| dir.join(name))
        .filter(|path| path.is_file())
        .collect()
}

/// Total size in bytes of any legacy translation model files still on disk.
pub fn legacy_translation_bytes(root: &Path) -> u64 {
    legacy_translation_files(root)
        .iter()
        .map(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0))
        .sum()
}

/// Deletes the legacy translation model files, but only when a replacement model has been verified.
/// Returns the bytes removed; a missing or locked file is logged and skipped, never an error.
pub fn cleanup_legacy(root: &Path, verified: bool) -> u64 {
    if !verified {
        return 0;
    }
    let mut freed = 0u64;
    for path in legacy_translation_files(root) {
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        match std::fs::remove_file(&path) {
            Ok(()) => {
                log::info!(
                    "translate: removed legacy model {} ({size} bytes)",
                    path.display()
                );
                freed = freed.saturating_add(size);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => log::warn!(
                "translate: could not remove legacy model {}: {e}",
                path.display()
            ),
        }
    }
    freed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: i64, kind: TrackKind, external: bool) -> Track {
        Track {
            id,
            kind,
            title: None,
            lang: None,
            codec: None,
            default: false,
            forced: false,
            external,
            albumart: false,
        }
    }

    #[test]
    fn a_quick_second_switch_follows_the_stream_the_run_moved_to() {
        // Italian (0) shown, the run moved to 1 and has shown nothing yet: leaving 1 follows.
        let (stream, language) = generated_source(Some(1), Some(0), Some("it"));
        assert_eq!((stream, language.as_deref()), (Some(1), None));
        assert!(follows_audio(
            true,
            stream,
            language.as_deref(),
            1,
            Some("deu")
        ));
        // Once the run's own text shows, the entry shown is the source again.
        let (stream, language) = generated_source(Some(1), Some(1), Some("en"));
        assert_eq!((stream, language.as_deref()), (Some(1), Some("en")));
        assert_eq!(
            generated_source(None, Some(0), Some("it")),
            (Some(0), Some("it".to_string()))
        );
    }

    #[test]
    fn a_cached_entry_shows_while_nothing_else_shows_that_audio() {
        assert!(shows_cached(None, Some(0), 1), "nothing generates");
        assert!(
            shows_cached(Some(1), Some(0), 1),
            "the run moved to this audio and has shown nothing yet"
        );
        assert!(
            !shows_cached(Some(1), Some(1), 1),
            "the run shows its own text"
        );
        assert!(!shows_cached(Some(2), Some(0), 1), "a run on another audio");
    }

    #[test]
    fn generated_subtitles_of_the_audio_left_follow_the_new_audio() {
        // Italian audio with its own generated subtitles shown: they move to the new audio.
        assert!(follows_audio(true, Some(0), Some("it"), 0, Some("ita")));
        assert!(
            follows_audio(true, Some(0), None, 0, None),
            "the same stream needs no language"
        );
        // Another stream in the same language (a commentary in Italian, say).
        assert!(follows_audio(true, Some(2), Some("it"), 0, Some("ita")));
        // Italian audio with English generated subtitles: switching to German keeps them English.
        assert!(!follows_audio(true, Some(1), Some("en"), 0, Some("ita")));
        assert!(
            !follows_audio(true, Some(1), None, 0, Some("ita")),
            "an unknown language does not follow"
        );
        // Other subtitles shown (a translation, a track of the file, none): the generation goes on.
        assert!(!follows_audio(false, Some(0), Some("it"), 0, Some("ita")));
        assert!(!follows_audio(true, None, None, 0, None));
    }

    #[test]
    fn a_chunk_is_done_except_for_the_lines_that_could_not_be_translated() {
        assert_eq!(done_ranges((0.0, 30.0), &[]), [(0.0, 30.0)]);
        assert_eq!(
            done_ranges((0.0, 30.0), &[(10.0, 12.0)]),
            [(0.0, 10.0), (12.0, 30.0)]
        );
        assert_eq!(
            done_ranges((0.0, 30.0), &[(20.0, 22.0), (3.0, 4.0), (21.0, 24.0)]),
            [(0.0, 3.0), (4.0, 20.0), (24.0, 30.0)]
        );
        // A line that sticks out of the chunk, or fills it, leaves nothing or only the rest.
        assert_eq!(
            done_ranges((10.0, 20.0), &[(8.0, 12.0), (19.0, 25.0)]),
            [(12.0, 19.0)]
        );
        assert!(done_ranges((10.0, 12.0), &[(10.0, 12.0)]).is_empty());
    }

    #[test]
    fn the_log_gets_the_status_and_a_fixed_reason_never_the_answer() {
        use lanterna_core::speech::SpeechError as E;
        let text = describe_failure(&E::Status {
            code: 401,
            body: "invalid key sk-secret-123".into(),
        });
        assert_eq!(text, "status 401 (key refused)");
        assert!(
            !describe_failure(&E::Status {
                code: 400,
                body: "the prompt was: hello".into()
            })
            .contains("prompt")
        );
        assert_eq!(
            describe_failure(&E::Status {
                code: 307,
                body: String::new()
            }),
            "status 307 (redirect not followed)"
        );
        assert_eq!(describe_failure(&E::Timeout), "timed out");
        // The error itself no longer carries the body either.
        assert!(
            !E::Status {
                code: 500,
                body: "secret".into()
            }
            .to_string()
            .contains("secret")
        );
    }

    #[test]
    fn auto_picks_the_turbo_for_a_discrete_card_until_a_speed_is_known() {
        assert_eq!(
            pick_model(ModelChoice::Auto, Gpu::Discrete, None),
            WhisperModel::Turbo
        );
        assert_eq!(
            pick_model(ModelChoice::Auto, Gpu::Integrated, None),
            WhisperModel::Small
        );
        assert_eq!(
            pick_model(ModelChoice::Auto, Gpu::None, None),
            WhisperModel::Small
        );
        // A measurement overrides the guess in both directions.
        assert_eq!(
            pick_model(ModelChoice::Auto, Gpu::Discrete, Some(1.2)),
            WhisperModel::Small
        );
        assert_eq!(
            pick_model(ModelChoice::Auto, Gpu::Integrated, Some(5.0)),
            WhisperModel::Turbo
        );
        // The explicit choices ignore the hardware.
        assert_eq!(
            pick_model(ModelChoice::Accurate, Gpu::None, None),
            WhisperModel::Turbo
        );
        assert_eq!(
            pick_model(ModelChoice::Fast, Gpu::Discrete, Some(20.0)),
            WhisperModel::Small
        );
    }

    #[test]
    fn everything_is_missing_in_an_empty_folder_and_the_engine_comes_first() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Some(&catalog::WHISPER_RUNTIME);
        let missing = missing_components(dir.path(), engine, WhisperModel::Small);
        assert_eq!(
            missing.iter().map(|c| c.id).collect::<Vec<_>>(),
            ["whisper-runtime", "whisper-small-q5_1"]
        );
        assert_eq!(total_bytes(&missing), 19_503_782 + 190_085_487);
        assert_eq!(
            missing_components(dir.path(), None, WhisperModel::Small).len(),
            1,
            "an engine found on the system is not asked for"
        );
        // The engine is installed once its marker file is there; a model once it has the pinned size.
        let runtime = &catalog::WHISPER_RUNTIME;
        std::fs::create_dir_all(runtime.install_dir(dir.path())).unwrap();
        std::fs::write(runtime.main_file(dir.path()), b"x").unwrap();
        assert_eq!(
            missing_components(dir.path(), engine, WhisperModel::Small).len(),
            1
        );
        let model = WhisperModel::Small.component();
        std::fs::create_dir_all(model.install_dir(dir.path())).unwrap();
        std::fs::write(model.main_file(dir.path()), b"too short").unwrap();
        assert_eq!(
            missing_components(dir.path(), engine, WhisperModel::Small).len(),
            1,
            "a partial model is still missing"
        );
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
        assert_eq!(
            coverage_percent(&[(590.0, 700.0)], 600.0),
            1,
            "the part beyond the end does not count"
        );
        assert_eq!(coverage_percent(&[(0.0, 10.0)], 0.0), 0);
        assert_eq!(coverage_percent(&[(0.0, 10.0)], f64::NAN), 0);
        assert_eq!(
            coverage_percent(&[(0.0, 299.9)], 600.0),
            49,
            "rounded down: 100 means done"
        );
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
        assert_eq!(
            audio_stream_index(&tracks, Some(3)),
            None,
            "an external audio file is not in the media file"
        );
        assert_eq!(audio_stream_index(&tracks, Some(9)), None);
        assert_eq!(audio_stream_index(&tracks, None), None);
        // mpv ids need not start at 1 or be contiguous.
        let odd = vec![
            track(5, TrackKind::Audio, false),
            track(9, TrackKind::Audio, false),
        ];
        assert_eq!(audio_stream_index(&odd, Some(9)), Some(1));
        assert!(
            has_audio(&tracks)
                && !has_audio(&[
                    track(3, TrackKind::Audio, true),
                    track(1, TrackKind::Video, false)
                ])
        );
    }

    #[test]
    fn an_absolute_path_is_local_and_a_stream_is_not() {
        assert!(!is_local_file("https://example.com/a.mkv"));
        assert!(!is_local_file("rtsp://host/stream"));
        assert!(!is_local_file("file:///home/a.mkv"));
        assert!(!is_local_file("a.mkv") && !is_local_file("") && !is_local_file("dvd://1"));
        assert!(is_local_file("/home/me/Films/a.mkv") && is_local_file("/mnt/nas/a b.mkv"));
    }

    #[test]
    fn the_cache_tag_tells_a_forced_language_from_detection() {
        assert_eq!(spoken_tag(None), "auto");
        assert_eq!(spoken_tag(Some("")), "auto");
        assert_eq!(spoken_tag(Some("IT")), "src-it");
    }

    #[test]
    fn server_arguments_bind_to_loopback_and_force_the_processor_on_request() {
        let args = server_args(Path::new("/m/ggml.bin"), 8123, 6, false);
        let line: Vec<_> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            line.join(" "),
            "-m /m/ggml.bin --host 127.0.0.1 --port 8123 -t 6"
        );
        let cpu = server_args(Path::new("m"), 1, 2, true);
        assert_eq!(cpu.last().unwrap(), "-ng");
        assert_eq!(
            (thread_count(1), thread_count(12), thread_count(64)),
            (2, 6, 8)
        );
    }

    #[test]
    fn the_realtime_factor_ignores_short_chunks() {
        assert_eq!(realtime_factor(30.0, 3.0), Some(10.0));
        assert_eq!(realtime_factor(5.0, 1.0), None);
        assert_eq!(realtime_factor(30.0, 0.0), None);
    }

    #[test]
    fn failures_are_named_by_what_the_user_can_do() {
        use lanterna_core::speech::SpeechError as E;
        let status = |code| E::Status {
            code,
            body: String::new(),
        };
        assert_eq!(translate_failure(&status(502)), TranslateFail::Server(502));
        assert_eq!(translate_failure(&E::Timeout), TranslateFail::Timeout);
        assert_eq!(
            translate_failure(&E::Http("x".into())),
            TranslateFail::Network
        );
        assert_eq!(
            translate_failure(&E::Unsupported("x".into())),
            TranslateFail::Other
        );
        assert!(is_final(TranslateFail::Other) && !is_final(TranslateFail::Network));
    }

    #[test]
    fn the_target_is_the_preferred_subtitle_language_or_the_interface_language() {
        let langs = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(translation_target(&langs(&["it", "en"]), "en"), "it");
        assert_eq!(translation_target(&langs(&[]), "de"), "de");
        assert_eq!(
            translation_target(&langs(&["", "xx"]), "fr"),
            "fr",
            "an unknown language falls back"
        );
    }

    fn sub(codec: &str, lang: Option<&str>) -> Track {
        Track {
            id: 1,
            kind: TrackKind::Subtitle,
            title: None,
            lang: lang.map(Into::into),
            codec: Some(codec.into()),
            default: false,
            forced: false,
            external: false,
            albumart: false,
        }
    }

    #[test]
    fn translating_is_offered_for_text_in_another_language() {
        assert_eq!(
            translate_avail(None, None, "it"),
            TranslateAvail::NoSubtitle
        );
        assert_eq!(
            translate_avail(
                Some(&sub("hdmv_pgs_subtitle", Some("eng"))),
                Some("eng"),
                "it"
            ),
            TranslateAvail::Pictures
        );
        assert_eq!(
            translate_avail(Some(&sub("subrip", Some("ita"))), Some("ita"), "it"),
            TranslateAvail::SameLanguage
        );
        assert_eq!(
            translate_avail(Some(&sub("subrip", Some("eng"))), Some("eng"), "it"),
            TranslateAvail::Ready
        );
        assert_eq!(
            translate_avail(Some(&sub("ass", None)), None, "it"),
            TranslateAvail::Ready,
            "an unknown language is tried"
        );
        assert!(
            is_image_codec(Some("dvd_subtitle"))
                && !is_image_codec(Some("ass"))
                && !is_image_codec(None)
        );
    }

    #[test]
    fn gaps_are_what_is_not_covered() {
        assert_eq!(gaps(&[], 100.0), [(0.0, 100.0)]);
        assert_eq!(
            gaps(&[(0.0, 30.0), (60.0, 90.0)], 100.0),
            [(30.0, 60.0), (90.0, 100.0)]
        );
        assert!(gaps(&[(0.0, 100.0)], 100.0).is_empty());
    }

    #[test]
    fn deleting_waits_for_work_but_not_for_a_run_that_only_waits() {
        use super::super::{Part, Phase, TPhase};
        assert!(!models_busy(None, None));
        assert!(
            models_busy(Some(Phase::Generating), None) && models_busy(Some(Phase::Preparing), None)
        );
        assert!(models_busy(Some(Phase::Downloading(Part::Model)), None));
        assert!(
            !models_busy(Some(Phase::Waiting), None),
            "a recognizer that waits for the playback is stopped for the deletion"
        );
        assert!(
            models_busy(None, Some(TPhase::Translating))
                && models_busy(None, Some(TPhase::Downloading))
        );
        assert!(!models_busy(None, Some(TPhase::Waiting)));
    }

    fn args(placement: Placement, threads: u32) -> String {
        llama_args(Path::new("/m/hy-mt3.gguf"), 8200, placement, threads)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn llama_args_for_the_graphics_card_offload_every_layer() {
        assert_eq!(
            args(Placement::Gpu, 6),
            "-m /m/hy-mt3.gguf --host 127.0.0.1 --port 8200 -ngl 99 -c 4096 --no-webui"
        );
    }

    #[test]
    fn llama_args_for_the_processor_offload_nothing_and_set_the_threads() {
        assert_eq!(
            args(Placement::Cpu, thread_count(12)),
            "-m /m/hy-mt3.gguf --host 127.0.0.1 --port 8200 -ngl 0 --device none -t 6 -c 4096 --no-webui"
        );
    }

    fn card(kind: Gpu, index: u32) -> GpuInfo {
        GpuInfo {
            kind,
            name: "card".into(),
            vram: 8 * super::super::gpu::GIB,
            index,
        }
    }

    #[test]
    fn the_servers_are_pinned_to_the_chosen_card_and_the_processor_path_hides_every_card() {
        let pin = |index: &str| {
            vec![(
                OsString::from("GGML_VK_VISIBLE_DEVICES"),
                Some(OsString::from(index)),
            )]
        };
        let unset = vec![(OsString::from("GGML_VK_VISIBLE_DEVICES"), None)];
        // A hybrid laptop: the integrated card is index 0, the chosen discrete one index 1.
        assert_eq!(
            server_env(&card(Gpu::Discrete, 1), Placement::Gpu),
            pin("1")
        );
        assert_eq!(
            server_env(&card(Gpu::Integrated, 0), Placement::Gpu),
            pin("0")
        );
        assert_eq!(server_env(&card(Gpu::Discrete, 1), Placement::Cpu), unset);
        assert_eq!(server_env(&card(Gpu::None, 0), Placement::Gpu), unset);
        assert_eq!(server_env(&card(Gpu::None, 0), Placement::Cpu), unset);
    }

    #[test]
    fn the_translation_components_follow_the_model() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Some(&catalog::LLAMA_SERVER);
        let ids = |model| {
            missing_translation_components(dir.path(), engine, model)
                .iter()
                .map(|c| c.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(TranslationModel::Light),
            ["llama-server", "hy-mt3-1.8b-q4_k_m"]
        );
        assert_eq!(ids(TranslationModel::Accurate).len(), 2);
        assert_ne!(
            ids(TranslationModel::Accurate)[1],
            ids(TranslationModel::Light)[1]
        );
    }

    #[test]
    fn legacy_files_are_listed_measured_and_removed_only_when_verified() {
        let dir = tempfile::tempdir().unwrap();
        assert!(legacy_translation_files(dir.path()).is_empty());
        let old = dir.path().join("translation");
        std::fs::create_dir_all(&old).unwrap();
        let file = old.join(catalog::LEGACY_TRANSLATION_FILES[0]);
        std::fs::write(&file, vec![0u8; 1234]).unwrap();
        assert_eq!(legacy_translation_files(dir.path()), vec![file.clone()]);
        assert_eq!(legacy_translation_bytes(dir.path()), 1234);
        assert_eq!(cleanup_legacy(dir.path(), false), 0);
        assert!(
            file.is_file(),
            "an unverified replacement keeps the old model"
        );
        assert_eq!(cleanup_legacy(dir.path(), true), 1234);
        assert!(!file.exists());
        assert_eq!(cleanup_legacy(dir.path(), true), 0);
    }
}
