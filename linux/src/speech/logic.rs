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
mod tests;
