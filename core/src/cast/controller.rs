//! The casting controller: ties the compatibility table, the HTTP server and the DLNA session
//! together. One controller drives one TV.
//!
//! [`CastMode::Direct`] serves the file as it is. Remux and Convert serve a live MPEG-TS stream made by
//! `ffmpeg` ([`FfmpegSource`]) with an estimated length and byte seeking; an audio file that must be remuxed
//! goes out as AAC in ADTS.
//!
//! `cast` can block for a while (extracting the subtitles of a long film reads the whole file), so
//! call it from a worker thread. Everything else returns at once.

use std::ffi::OsString;
use std::io::Read;
use std::net::{IpAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use super::device::DeviceProfile;
use super::dlna::http_client::parse_url;
use super::dlna::{CastSession, CommandKind, DidlItem, DlnaError, Renderer, SessionListener, TransportState, didl};
use super::http::{CastServer, FEATURES_FILE, FEATURES_LIVE, FEATURES_LIVE_AUDIO, ServerConfig, SidecarSub, local_ip_towards};
use super::media::{AudioCodec, CastMedia, Container, SubCodec};
use super::plan::{CastError, CastMode, CastPlan, CastPrefs, EncoderCaps, SubAction, decide};
use super::transcode::{FfmpegSource, OpenInfo, estimate_len, is_audio_only, live_mime};

/// Result alias of this module.
pub type Result<T> = std::result::Result<T, CastError>;

/// Longest a polling thread sleeps, so cancelling a watchdog is prompt.
const WATCHDOG_POLL: Duration = Duration::from_millis(50);
/// Seeks to a position at or before this are not sent after loading (start from the beginning).
const MIN_START_AT: f64 = 1.0;

/// A callback told about every `ffmpeg` start.
#[derive(Clone)]
pub struct FfmpegObserver(pub Arc<dyn Fn(&OpenInfo) + Send + Sync>);

impl std::fmt::Debug for FfmpegObserver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FfmpegObserver")
    }
}

/// Settings of a controller.
#[derive(Debug, Clone)]
pub struct ControllerConfig {
    /// Path of `ffmpeg.exe` (subtitle conversion and extraction, later the live streams).
    pub ffmpeg: PathBuf,
    /// Encoders available on this PC, from [`EncoderCaps::probe`] (probe once; the UI caches it).
    pub encoders: EncoderCaps,
    /// Called every time `ffmpeg` is started for a live stream, with the command line (for logs and tools).
    pub on_ffmpeg: Option<FfmpegObserver>,
    /// How long the TV may take to ask the server for the media after a load before
    /// [`CastListener::no_connection`] fires. Default 8 s.
    pub connect_timeout: Duration,
    /// How long `ffmpeg` may run to convert or extract a subtitle. Default 60 s.
    pub subtitle_timeout: Duration,
}

impl ControllerConfig {
    pub fn new(ffmpeg: impl Into<PathBuf>) -> ControllerConfig {
        ControllerConfig {
            ffmpeg: ffmpeg.into(),
            encoders: EncoderCaps::default(),
            on_ffmpeg: None,
            connect_timeout: Duration::from_secs(8),
            subtitle_timeout: Duration::from_secs(60),
        }
    }
}

/// What is cast and from where.
#[derive(Debug, Clone)]
pub struct CastSource {
    pub path: PathBuf,
    /// Title shown on the TV.
    pub title: String,
    /// Cover image bytes and MIME type (`image/jpeg`, `image/png`).
    pub cover: Option<(Vec<u8>, String)>,
    /// Where to start, in seconds; 1 s or less starts from the beginning.
    pub start_at: f64,
}

/// Events of a controller, from worker threads. Must not block for long. Every method has an empty
/// default.
pub trait CastListener: Send + Sync {
    /// The transport state of the TV changed.
    fn state(&self, _state: TransportState) {}
    /// Position and duration of the item, about twice a second while something plays.
    fn position(&self, _track_time: Option<f64>, _duration: Option<f64>) {}
    /// The TV is playing the new item.
    fn loaded(&self) {}
    /// A command to the TV failed.
    fn error(&self, _kind: CommandKind, _error: DlnaError) {}
    /// The chosen subtitle could not be prepared; the file plays without it.
    fn subtitle_unavailable(&self, _reason: String) {}
    /// The TV made no request to the server within the connect timeout after a load: usually the
    /// firewall or the network.
    fn no_connection(&self) {}
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------------------------------------
// Position memory and event relay
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct PosState {
    /// Positions are remembered only between a cast and a stop.
    active: bool,
    last: Option<f64>,
}

/// Forwards the session events to the listener and remembers the last position.
struct Relay {
    listener: Arc<dyn CastListener>,
    pos: Mutex<PosState>,
}

impl Relay {
    fn begin(&self, start_at: f64) {
        let mut p = lock(&self.pos);
        p.active = true;
        p.last = (start_at > MIN_START_AT).then_some(start_at);
    }

    fn set(&self, t: f64) {
        let mut p = lock(&self.pos);
        if p.active {
            p.last = Some(t);
        }
    }

    /// Stops remembering and returns the last position.
    fn finish(&self) -> Option<f64> {
        let mut p = lock(&self.pos);
        p.active = false;
        p.last.take()
    }
}

impl SessionListener for Relay {
    fn state(&self, state: TransportState) {
        self.listener.state(state);
    }
    fn position(&self, track_time: Option<f64>, duration: Option<f64>) {
        if let Some(t) = track_time {
            self.set(t);
        }
        self.listener.position(track_time, duration);
    }
    fn error(&self, command: CommandKind, error: DlnaError) {
        self.listener.error(command, error);
    }
    fn loaded(&self) {
        self.listener.loaded();
    }
}

// ---------------------------------------------------------------------------------------------
// Pure helpers (unit tested)
// ---------------------------------------------------------------------------------------------

/// MIME type sent to the TV for a file that goes out as it is.
pub(crate) fn mime_for(media: &CastMedia, path: &Path) -> &'static str {
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    if media.video.is_some() {
        return match &media.container {
            Container::Mp4 => "video/mp4",
            Container::Matroska => "video/x-matroska",
            Container::WebM => "video/webm",
            Container::Avi => "video/x-msvideo",
            Container::MpegTs => "video/mp2t",
            Container::Asf => "video/x-ms-wmv",
            Container::Mpeg => "video/mpeg",
            Container::Ogg => "video/ogg",
            Container::Flv => "video/x-flv",
            Container::Mp3 | Container::Flac | Container::Wav | Container::Aac => "video/mp4",
            Container::Other(_) => match ext.as_str() {
                "mkv" => "video/x-matroska",
                "webm" => "video/webm",
                "avi" => "video/x-msvideo",
                "ts" | "m2ts" | "mts" => "video/mp2t",
                "wmv" | "asf" => "video/x-ms-wmv",
                "mpg" | "mpeg" | "vob" => "video/mpeg",
                _ => "video/mp4",
            },
        };
    }
    match &media.container {
        Container::Mp3 => "audio/mpeg",
        Container::Flac => "audio/x-flac",
        Container::Wav => "audio/wav",
        Container::Aac => "audio/vnd.dlna.adts",
        Container::Mp4 => "audio/mp4",
        Container::Ogg => "audio/x-ogg",
        Container::Asf => "audio/x-ms-wma",
        _ => match media.audio.first().map(|a| &a.codec) {
            Some(AudioCodec::Mp3) => "audio/mpeg",
            Some(AudioCodec::Flac) => "audio/x-flac",
            Some(AudioCodec::Aac) => "audio/mp4",
            Some(AudioCodec::Pcm) => "audio/wav",
            Some(AudioCodec::Vorbis | AudioCodec::Opus) => "audio/x-ogg",
            Some(AudioCodec::Wma) => "audio/x-ms-wma",
            _ => match ext.as_str() {
                "mp3" => "audio/mpeg",
                "flac" => "audio/x-flac",
                "m4a" | "m4b" | "mp4" => "audio/mp4",
                "aac" => "audio/vnd.dlna.adts",
                "wav" => "audio/wav",
                "ogg" | "oga" | "opus" => "audio/x-ogg",
                "wma" => "audio/x-ms-wma",
                _ => "audio/mpeg",
            },
        },
    }
}

/// Where the subtitle text comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SubSource {
    /// An external SRT file, read as it is.
    ExternalSrt(PathBuf),
    /// An external ASS/SSA/VTT file, converted by ffmpeg.
    ExternalConvert(PathBuf),
    /// A text track of the media, extracted by ffmpeg (`-map 0:<ff_index>`).
    Embedded { ff_index: i64 },
}

/// Works out the subtitle source for a plan. `Ok(None)`: nothing to send. `Err`: the reason it
/// cannot be done (the file then plays without subtitles).
pub(crate) fn subtitle_source(media: &CastMedia, action: &SubAction) -> std::result::Result<Option<SubSource>, String> {
    let SubAction::Sidecar { track_id, .. } = action else {
        return match action {
            SubAction::BurnIn { .. } => Err("subtitles printed into the video need a conversion".into()),
            _ => Ok(None),
        };
    };
    let track = media.subtitles.iter().find(|s| s.id == *track_id).ok_or_else(|| format!("subtitle track {track_id} not found"))?;
    if track.external {
        let path = track.external_path.clone().ok_or("the external subtitle has no file name")?;
        Ok(Some(if track.codec == SubCodec::Srt { SubSource::ExternalSrt(path) } else { SubSource::ExternalConvert(path) }))
    } else {
        let ff_index = track.ff_index.ok_or("the subtitle track has no stream index")?;
        Ok(Some(SubSource::Embedded { ff_index }))
    }
}

/// SRT bytes as UTF-8. A UTF-8 byte order mark is dropped and valid UTF-8 is kept as it is. Text with a
/// UTF-16 byte order mark is decoded as UTF-16. Anything else is an old code page: Windows-1251 when it
/// is mostly Cyrillic letters (see [`looks_cyrillic_ansi`]), else Windows-1252 (Latin-1 with the
/// punctuation of 0x80-0x9F).
pub(crate) fn decode_srt(bytes: &[u8]) -> Vec<u8> {
    if let Some(units) = bytes.strip_prefix(&[0xFF, 0xFE]).map(|b| (b, false)).or_else(|| bytes.strip_prefix(&[0xFE, 0xFF]).map(|b| (b, true))) {
        let (body, big_endian) = units;
        let words = body.as_chunks::<2>().0.iter().map(|p| if big_endian { u16::from_be_bytes([p[0], p[1]]) } else { u16::from_le_bytes([p[0], p[1]]) });
        return char::decode_utf16(words).map(|c| c.unwrap_or('\u{FFFD}')).collect::<String>().into_bytes();
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(_) => bytes.to_vec(),
        Err(_) => {
            let cyrillic = looks_cyrillic_ansi(bytes);
            bytes.iter().map(|&b| ansi_char(b, cyrillic)).collect::<String>().into_bytes()
        }
    }
}

/// Text in Windows-1251 has most of its letters above 0x7F, whereas text in a Latin language has a few
/// accented letters among many ASCII ones. Short or mixed text is taken as Latin.
fn looks_cyrillic_ansi(bytes: &[u8]) -> bool {
    let high = bytes.iter().filter(|b| (0xC0..=0xFF).contains(*b)).count();
    let ascii_letters = bytes.iter().filter(|b| b.is_ascii_alphabetic()).count();
    high >= 8 && high * 10 >= (high + ascii_letters) * 4
}

/// The character of one byte of Windows-1252, or of Windows-1251 when `cyrillic`.
fn ansi_char(b: u8, cyrillic: bool) -> char {
    const CP1252_HIGH: [char; 32] = [
        '\u{20AC}', '\u{81}', '\u{201A}', '\u{192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{2C6}', '\u{2030}', '\u{160}',
        '\u{2039}', '\u{152}', '\u{8D}', '\u{17D}', '\u{8F}', '\u{90}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}',
        '\u{2013}', '\u{2014}', '\u{2DC}', '\u{2122}', '\u{161}', '\u{203A}', '\u{153}', '\u{9D}', '\u{17E}', '\u{178}',
    ];
    match b {
        0x80..=0x9F => CP1252_HIGH[usize::from(b - 0x80)],
        0xC0..=0xFF if cyrillic => char::from_u32(0x0410 + u32::from(b - 0xC0)).unwrap_or('?'),
        0xA8 if cyrillic => '\u{401}',
        0xB8 if cyrillic => '\u{451}',
        0xAA if cyrillic => '\u{404}',
        0xBA if cyrillic => '\u{454}',
        0xAF if cyrillic => '\u{407}',
        0xBF if cyrillic => '\u{457}',
        0xB2 if cyrillic => '\u{406}',
        0xB3 if cyrillic => '\u{456}',
        0xA5 if cyrillic => '\u{490}',
        0xB4 if cyrillic => '\u{491}',
        _ => b as char,
    }
}

/// Waits until the server has served a request after `baseline` or `timeout` passes. Returns true
/// when the timeout passed with no request (and nobody cancelled): the TV is not connecting.
pub(crate) fn watch_for_request(
    requests: impl Fn() -> u64,
    baseline: u64,
    timeout: Duration,
    poll: Duration,
    cancelled: impl Fn() -> bool,
) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if cancelled() || requests() > baseline {
            return false;
        }
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        thread::sleep(poll.min(deadline - now));
    }
}

/// Runs a program to the end, collecting stdout, within `timeout`; the process is killed when it
/// runs out. The error is a short text for the user's log.
pub(crate) fn run_capture(program: &Path, args: &[OsString], timeout: Duration) -> std::result::Result<Vec<u8>, String> {
    run_capture_cancellable(program, args, timeout, &AtomicBool::new(false))
}

/// What [`run_capture_cancellable`] says when `cancel` ended the run.
pub(crate) const CANCELLED: &str = "cancelled";

/// Like [`run_capture`], and the process is killed as soon as `cancel` is set: the error is then [`CANCELLED`].
pub(crate) fn run_capture_cancellable(program: &Path, args: &[OsString], timeout: Duration, cancel: &AtomicBool) -> std::result::Result<Vec<u8>, String> {
    let mut cmd = Command::new(program);
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().map_err(|e| format!("cannot run {}: {e}", program.display()))?;
    let mut out = child.stdout.take().ok_or("no stdout")?;
    let mut err = child.stderr.take().ok_or("no stderr")?;
    let out_thread = thread::spawn(move || {
        let mut v = Vec::new();
        let _ = out.read_to_end(&mut v);
        v
    });
    let err_thread = thread::spawn(move || {
        let mut v = Vec::new();
        let _ = err.by_ref().take(64 * 1024).read_to_end(&mut v);
        // Keep draining so the process never blocks on a full pipe.
        let _ = std::io::copy(&mut err, &mut std::io::sink());
        String::from_utf8_lossy(&v).trim().to_string()
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if cancel.load(Ordering::SeqCst) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(CANCELLED.to_string());
            }
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(format!("timed out after {} s", timeout.as_secs_f32()));
            }
            Ok(None) => thread::sleep(Duration::from_millis(20)),
            Err(e) => break Err(e.to_string()),
        }
    };
    let stdout = out_thread.join().unwrap_or_default();
    let stderr = err_thread.join().unwrap_or_default();
    match status {
        Ok(s) if s.success() => Ok(stdout),
        Ok(s) => Err(format!("ffmpeg failed ({s}): {}", stderr.lines().next().unwrap_or(""))),
        Err(e) => Err(e),
    }
}

// ---------------------------------------------------------------------------------------------
// Controller
// ---------------------------------------------------------------------------------------------

/// What the server exposes for the item being cast.
struct Served {
    url: String,
    mime: String,
    features: &'static str,
    size: Option<u64>,
}

/// Drives one TV: connects, casts files, forwards the controls.
pub struct CastController {
    server: Arc<CastServer>,
    session: CastSession,
    profile: DeviceProfile,
    config: ControllerConfig,
    listener: Arc<dyn CastListener>,
    relay: Arc<Relay>,
    /// Bumped by every load and stop; a watchdog of an older generation gives up.
    generation: Arc<AtomicU64>,
    /// Bumped by every stop and disconnect: a cast that began before one does not publish or load.
    epoch: AtomicU64,
    /// Something was sent to the TV and not stopped since.
    casting: AtomicBool,
    down: AtomicBool,
    /// SRT text extracted from embedded tracks, kept while the controller lives (re-casts, seeks and
    /// track changes do not read the file again).
    sub_cache: Mutex<std::collections::HashMap<SubCacheKey, Vec<u8>>>,
}

/// Identifies an extracted subtitle: file path, size, modification time (ns since epoch) and stream index.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct SubCacheKey {
    path: PathBuf,
    size: u64,
    mtime_ns: u128,
    ff_index: i64,
}

impl SubCacheKey {
    pub(crate) fn new(path: &Path, ff_index: i64) -> Option<SubCacheKey> {
        let meta = std::fs::metadata(path).ok()?;
        let mtime_ns = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
        Some(SubCacheKey { path: path.to_path_buf(), size: meta.len(), mtime_ns, ff_index })
    }
}

/// ffmpeg arguments extracting stream `ff_index` of `input` as SRT text on stdout.
pub(crate) fn extract_srt_args(input: &Path, ff_index: i64) -> Vec<OsString> {
    let mut args: Vec<OsString> = ["-nostdin", "-v", "error", "-i"].iter().map(OsString::from).collect();
    args.push(input.as_os_str().to_owned());
    args.extend(["-map".into(), format!("0:{ff_index}").into()]);
    args.extend(["-c:s", "srt", "-f", "srt", "pipe:1"].map(OsString::from));
    args
}

impl CastController {
    /// Reads what the TV can play, starts the server on the network card that faces the TV (only the
    /// TV may connect to it) and opens the session. Blocks for the `GetProtocolInfo` call.
    pub fn connect(renderer: Renderer, config: ControllerConfig, listener: Arc<dyn CastListener>) -> Result<CastController> {
        let sink = match renderer.protocol_info() {
            Ok(s) => s,
            // No ConnectionManager: fall back to the cautious profile.
            Err(DlnaError::Unsupported(_)) => String::new(),
            Err(e) => return Err(e.into()),
        };
        let profile = renderer.info().profile(&sink);
        let tv_ip = tv_address(&renderer.info().location)?;
        let bind_ip = local_ip_towards(tv_ip).map_err(|e| CastError::Server(e.to_string()))?;
        let server = CastServer::start(ServerConfig { bind_ip, allowed_peers: vec![tv_ip] }).map_err(|e| CastError::Server(e.to_string()))?;
        let relay = Arc::new(Relay { listener: listener.clone(), pos: Mutex::new(PosState::default()) });
        let session = CastSession::new(renderer, relay.clone());
        Ok(CastController {
            server: Arc::new(server),
            session,
            profile,
            config,
            listener,
            relay,
            generation: Arc::new(AtomicU64::new(0)),
            epoch: AtomicU64::new(0),
            casting: AtomicBool::new(false),
            down: AtomicBool::new(false),
            sub_cache: Mutex::new(std::collections::HashMap::new()),
        })
    }

    /// What the TV can play.
    pub fn profile(&self) -> &DeviceProfile {
        &self.profile
    }

    /// The underlying session, for calls the controller does not wrap.
    pub fn session(&self) -> &CastSession {
        &self.session
    }

    /// Decides how to send `media`, serves it and tells the TV to play it. The TV starts a few
    /// seconds later; [`CastListener::loaded`] says when. Returns the plan that was used.
    ///
    /// A subtitle that cannot be prepared does not fail the call: the file is cast without it and
    /// [`CastListener::subtitle_unavailable`] is called.
    pub fn cast(&self, media: &CastMedia, source: CastSource, prefs: &CastPrefs) -> Result<CastPlan> {
        if self.down.load(Ordering::SeqCst) {
            return Err(CastError::Disconnected);
        }
        let epoch = self.epoch.load(Ordering::SeqCst);
        let plan = decide(media, &self.profile, prefs, &self.config.encoders)?;
        let mut source = source;
        let served = match plan.mode {
            CastMode::Direct => {
                let size = std::fs::metadata(&source.path).map_err(|e| CastError::Io(format!("{}: {e}", source.path.display())))?.len();
                let sub = self.prepare_subtitle(&plan, media, &source);
                let mime = mime_for(media, &source.path);
                let url = self.server.set_file(&source.path, mime, sub);
                Served { url, mime: mime.to_string(), features: FEATURES_FILE, size: Some(size) }
            }
            CastMode::Remux | CastMode::Convert => {
                let file_size = std::fs::metadata(&source.path).map_err(|e| CastError::Io(format!("{}: {e}", source.path.display())))?.len();
                let sub = self.prepare_subtitle(&plan, media, &source);
                let mut live = FfmpegSource::new(self.config.ffmpeg.clone(), &source.path, plan.clone(), media.clone(), self.config.encoders);
                if let Some(observer) = self.config.on_ffmpeg.clone() {
                    live = live.on_open(move |info| (observer.0)(info));
                }
                let mime = live_mime(media);
                let features = if is_audio_only(media) { FEATURES_LIVE_AUDIO } else { FEATURES_LIVE };
                let est_len = estimate_len(&plan, media, file_size);
                let url = self.server.set_live_with(Box::new(live), mime, features, est_len, media.duration.unwrap_or(0.0), sub);
                // The length is only an estimate: it is left out of the metadata.
                Served { url, mime: mime.to_string(), features, size: None }
            }
        };

        let mut item = if media.video.is_some() {
            DidlItem::video(&source.title, &served.url, &served.mime, served.features)
        } else {
            DidlItem::audio(&source.title, &served.url, &served.mime, served.features)
        };
        item.duration_secs = media.duration;
        item.size = served.size;
        item.subtitle_url = self.server.subtitle_url();
        item.album_art_url = source.cover.take().map(|(bytes, mime)| self.server.set_cover(bytes, &mime));

        let start_at = (source.start_at > MIN_START_AT).then_some(source.start_at);
        if self.epoch.load(Ordering::SeqCst) != epoch || self.down.load(Ordering::SeqCst) {
            // Stopped while this was being prepared: do not load it.
            self.server.clear();
            return Err(CastError::Disconnected);
        }
        self.relay.begin(source.start_at);
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let baseline = self.server.requests_served();
        self.casting.store(true, Ordering::SeqCst);
        self.session.load(&served.url, &didl::build(&item), start_at);
        self.spawn_watchdog(generation, baseline);
        Ok(plan)
    }

    pub fn play(&self) {
        self.session.play();
    }

    pub fn pause(&self) {
        self.session.pause();
    }

    /// Jumps to `secs`. The server is told first so a live stream restarts at exactly that time.
    pub fn seek(&self, secs: f64) {
        self.server.seek_hint(secs);
        self.relay.set(secs);
        self.session.seek(secs);
    }

    /// Stops the TV and clears the server. Returns the last known position, so the player can
    /// resume locally from there.
    pub fn stop(&self) -> Option<f64> {
        let position = self.relay.finish();
        self.epoch.fetch_add(1, Ordering::SeqCst);
        self.generation.fetch_add(1, Ordering::SeqCst);
        if self.casting.swap(false, Ordering::SeqCst) {
            self.session.stop();
        }
        self.server.clear();
        position
    }

    /// Master volume of the TV, 0 to 100.
    pub fn set_volume(&self, volume: u8) {
        self.session.set_volume(volume);
    }

    /// Stops the TV, then closes the session and the server. Also done on drop.
    pub fn disconnect(&self) {
        if self.down.swap(true, Ordering::SeqCst) {
            return;
        }
        self.relay.finish();
        self.epoch.fetch_add(1, Ordering::SeqCst);
        self.generation.fetch_add(1, Ordering::SeqCst);
        if self.casting.swap(false, Ordering::SeqCst) {
            // Shutting the session down drops queued commands, so the stop goes out directly.
            let mut renderer = self.session.renderer().clone();
            renderer.request_timeout = Duration::from_secs(3);
            let _ = renderer.stop();
        }
        self.session.shutdown();
        self.server.stop();
    }

    fn prepare_subtitle(&self, plan: &CastPlan, media: &CastMedia, source: &CastSource) -> Option<SidecarSub> {
        // Burnt-in subtitles are made by ffmpeg with the video: nothing to serve.
        if matches!(plan.subtitles, SubAction::BurnIn { .. }) {
            return None;
        }
        let result = subtitle_source(media, &plan.subtitles).and_then(|src| src.map(|s| self.load_subtitle(&s, &source.path)).transpose());
        match result {
            Ok(srt) => srt.map(|srt| SidecarSub { srt }),
            Err(reason) => {
                log::warn!("cast: subtitle unavailable: {reason}");
                self.listener.subtitle_unavailable(reason);
                None
            }
        }
    }

    fn load_subtitle(&self, src: &SubSource, media_path: &Path) -> std::result::Result<Vec<u8>, String> {
        let timeout = self.config.subtitle_timeout;
        let ffmpeg_srt = |args: Vec<OsString>| run_capture(&self.config.ffmpeg, &args, timeout);
        let base = |input: &Path| -> Vec<OsString> { ["-nostdin", "-v", "error", "-i"].iter().map(OsString::from).chain([input.as_os_str().to_owned()]).collect() };
        let srt = match src {
            SubSource::ExternalSrt(path) => decode_srt(&std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?),
            SubSource::ExternalConvert(path) => {
                let mut args = base(path);
                args.extend(["-f", "srt", "pipe:1"].map(OsString::from));
                ffmpeg_srt(args)?
            }
            SubSource::Embedded { ff_index } => {
                let key = SubCacheKey::new(media_path, *ff_index);
                let cached = key.as_ref().and_then(|k| self.sub_cache.lock().ok()?.get(k).cloned());
                match cached {
                    Some(srt) => srt,
                    None => {
                        let srt = ffmpeg_srt(extract_srt_args(media_path, *ff_index))?;
                        if let Some(k) = key.filter(|_| !srt.iter().all(u8::is_ascii_whitespace))
                            && let Ok(mut c) = self.sub_cache.lock()
                        {
                            c.insert(k, srt.clone());
                        }
                        srt
                    }
                }
            }
        };
        if srt.iter().all(u8::is_ascii_whitespace) {
            return Err("the subtitle has no text".into());
        }
        Ok(srt)
    }

    fn spawn_watchdog(&self, generation: u64, baseline: u64) {
        let (server, current, listener) = (self.server.clone(), self.generation.clone(), self.listener.clone());
        let timeout = self.config.connect_timeout;
        let spawned = thread::Builder::new().name("cast-watchdog".into()).spawn(move || {
            let silent = watch_for_request(
                || server.requests_served(),
                baseline,
                timeout,
                WATCHDOG_POLL,
                || current.load(Ordering::SeqCst) != generation,
            );
            if silent {
                log::warn!("cast: the TV made no request within {} s", timeout.as_secs_f32());
                listener.no_connection();
            }
        });
        if let Err(e) = spawned {
            log::warn!("cast: cannot start the watchdog: {e}");
        }
    }
}

impl Drop for CastController {
    fn drop(&mut self) {
        self.disconnect();
    }
}

/// The IP address of the TV, from the URL of its description.
fn tv_address(location: &str) -> Result<IpAddr> {
    let bad = || CastError::BadRenderer(location.to_string());
    let url = parse_url(location).map_err(|_| bad())?;
    if let Ok(ip) = url.host.parse::<IpAddr>() {
        return Ok(ip);
    }
    (url.host.as_str(), url.port).to_socket_addrs().ok().and_then(|mut a| a.next()).map(|a| a.ip()).ok_or_else(bad)
}

#[cfg(test)]
mod tests;
