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
use std::net::{IpAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::device::DeviceProfile;
use super::dlna::http_client::parse_url;
use super::dlna::{
    CastSession, CommandKind, DidlItem, DlnaError, Renderer, SessionListener, TransportState, didl,
};
use super::http::{
    CastLease, CastServer, FEATURES_FILE, FEATURES_LIVE, FEATURES_LIVE_AUDIO, LanHttp,
    ServerConfig, SidecarSub, local_ip_towards,
};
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
    /// Path of `ffmpeg` (subtitle conversion and extraction, later the live streams).
    pub ffmpeg: PathBuf,
    /// There is an `ffmpeg`. Without one only a file the TV plays as it is can be cast: any other fails with
    /// [`CastError::NoFfmpeg`] before the TV is told anything. Default true.
    pub has_ffmpeg: bool,
    /// Encoders available on this PC, from [`shared_caps`](crate::media::encoders::shared_caps), which keeps them.
    pub encoders: EncoderCaps,
    /// Called every time `ffmpeg` is started for a live stream, with the command line (for logs and tools).
    pub on_ffmpeg: Option<FfmpegObserver>,
    /// How long the TV may take to ask the server for the media after a load before
    /// [`CastListener::no_connection`] fires. Default 8 s.
    pub connect_timeout: Duration,
    /// How long `ffmpeg` may run to convert or extract a subtitle. Default 60 s.
    pub subtitle_timeout: Duration,
    /// Set by the host when this cast is no longer wanted: a connect that is waiting for the shared
    /// listener to be free gives up instead of waiting out its time.
    pub cancel: Option<Arc<AtomicBool>>,
}

impl ControllerConfig {
    pub fn new(ffmpeg: impl Into<PathBuf>) -> ControllerConfig {
        ControllerConfig {
            ffmpeg: ffmpeg.into(),
            has_ffmpeg: true,
            encoders: EncoderCaps::default(),
            on_ffmpeg: None,
            connect_timeout: Duration::from_secs(8),
            subtitle_timeout: Duration::from_secs(60),
            cancel: None,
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

use crate::common::process::run_capture;
use crate::common::srt_file::{decode_srt, extract_srt_args, read_srt_file};
use crate::common::util::lock;

mod mime;
mod relay;
mod subtitles;
mod watch;

pub(crate) use mime::*;
use relay::*;
pub(crate) use subtitles::*;
pub(crate) use watch::*;

/// What the server exposes for the item being cast.
struct Served {
    url: String,
    mime: String,
    features: &'static str,
    size: Option<u64>,
}

/// How a TV was left by [`CastController::disconnect`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Closed {
    /// The last known position.
    pub position: Option<f64>,
    /// False when the TV refused the stop or did not answer: it may still play.
    pub silent: bool,
}

impl Default for Closed {
    /// Nothing was playing.
    fn default() -> Closed {
        Closed {
            position: None,
            silent: true,
        }
    }
}

/// Drives one TV: connects, casts files, forwards the controls.
pub struct CastController {
    server: Arc<CastServer>,
    lan_lease: Mutex<Option<CastLease>>,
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
    /// Held by the last step of a cast (epoch check, `casting`, load) and by the first step of a stop,
    /// so a stop never falls between the check and the load and leaves the TV playing.
    gate: Mutex<()>,
    /// SRT text extracted from embedded tracks, kept while the controller lives (re-casts, seeks and
    /// track changes do not read the file again).
    sub_cache: Mutex<std::collections::HashMap<SubCacheKey, Vec<u8>>>,
}

impl CastController {
    /// Reads what the TV can play, starts the server on the network card that faces the TV (only the
    /// TV may connect to it) and opens the session. Blocks for the `GetProtocolInfo` call.
    pub fn connect(
        renderer: Renderer,
        config: ControllerConfig,
        listener: Arc<dyn CastListener>,
    ) -> Result<CastController> {
        Self::connect_on(renderer, config, listener, None)
    }

    /// Shares the phone remote listener for IPv4 TVs.
    pub fn connect_on(
        renderer: Renderer,
        config: ControllerConfig,
        listener: Arc<dyn CastListener>,
        lan: Option<&Arc<LanHttp>>,
    ) -> Result<CastController> {
        let sink = match renderer.protocol_info() {
            Ok(s) => s,
            // No ConnectionManager: fall back to the cautious profile.
            Err(DlnaError::Unsupported(_)) => String::new(),
            Err(e) => return Err(e.into()),
        };
        let profile = renderer.info().profile(&sink);
        let tv_ip = tv_address(&renderer.info().location)?;
        let bind_ip = local_ip_towards(tv_ip).map_err(|e| CastError::Server(e.to_string()))?;
        let (server, lan_lease) = match (lan, bind_ip, tv_ip) {
            (Some(lan), IpAddr::V4(local), IpAddr::V4(tv)) => {
                let lease = lan
                    .attach_cast(local, tv, config.cancel.as_deref())
                    .map_err(|e| CastError::Server(e.to_string()))?;
                (lease.server.clone(), Some(lease))
            }
            (Some(_), _, _) => {
                return Err(CastError::Server(
                    "shared LAN listener requires an IPv4 TV".into(),
                ));
            }
            (None, _, _) => {
                let server = CastServer::start(ServerConfig {
                    bind_ip,
                    allowed_peers: vec![tv_ip],
                })
                .map_err(|e| CastError::Server(e.to_string()))?;
                (Arc::new(server), None)
            }
        };
        let relay = Arc::new(Relay {
            listener: listener.clone(),
            pos: Mutex::new(PosState::default()),
        });
        let session = CastSession::new(renderer, relay.clone());
        Ok(CastController {
            server,
            lan_lease: Mutex::new(lan_lease),
            session,
            profile,
            config,
            listener,
            relay,
            generation: Arc::new(AtomicU64::new(0)),
            epoch: AtomicU64::new(0),
            casting: AtomicBool::new(false),
            down: AtomicBool::new(false),
            gate: Mutex::new(()),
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
    pub fn cast(
        &self,
        media: &CastMedia,
        source: CastSource,
        prefs: &CastPrefs,
    ) -> Result<CastPlan> {
        if self.down.load(Ordering::SeqCst) {
            return Err(CastError::Disconnected);
        }
        let epoch = self.epoch.load(Ordering::SeqCst);
        let plan = decide(media, &self.profile, prefs, &self.config.encoders);
        let plan = match plan {
            Err(CastError::NoEncoder) if !self.config.has_ffmpeg => Err(CastError::NoFfmpeg),
            Ok(plan) if plan.mode != CastMode::Direct && !self.config.has_ffmpeg => {
                Err(CastError::NoFfmpeg)
            }
            plan => plan,
        }?;
        let mut source = source;
        let file_size = std::fs::metadata(&source.path)
            .map_err(|e| CastError::Io(format!("{}: {e}", source.path.display())))?
            .len();
        let sub = self.prepare_subtitle(&plan, media, &source);
        let _gate = lock(&self.gate);
        if self.epoch.load(Ordering::SeqCst) != epoch || self.down.load(Ordering::SeqCst) {
            // A stopped controller may no longer own the shared media routes.
            return Err(CastError::Disconnected);
        }
        let served = match plan.mode {
            CastMode::Direct => {
                let mime = mime_for(media, &source.path);
                let url = self.server.set_file(&source.path, mime, sub);
                Served {
                    url,
                    mime: mime.to_string(),
                    features: FEATURES_FILE,
                    size: Some(file_size),
                }
            }
            CastMode::Remux | CastMode::Convert => {
                let mut live = FfmpegSource::new(
                    self.config.ffmpeg.clone(),
                    &source.path,
                    plan.clone(),
                    media.clone(),
                    self.config.encoders,
                );
                if let Some(observer) = self.config.on_ffmpeg.clone() {
                    live = live.on_open(move |info| (observer.0)(info));
                }
                let mime = live_mime(media);
                let features = if is_audio_only(media) {
                    FEATURES_LIVE_AUDIO
                } else {
                    FEATURES_LIVE
                };
                let est_len = estimate_len(&plan, media, file_size);
                let url = self.server.set_live_with(
                    Box::new(live),
                    mime,
                    features,
                    est_len,
                    media.duration.unwrap_or(0.0),
                    sub,
                );
                // The length is only an estimate: it is left out of the metadata.
                Served {
                    url,
                    mime: mime.to_string(),
                    features,
                    size: None,
                }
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
        item.album_art_url = source
            .cover
            .take()
            .map(|(bytes, mime)| self.server.set_cover(bytes, &mime));

        let start_at = (source.start_at > MIN_START_AT).then_some(source.start_at);
        self.relay.begin(source.start_at);
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let baseline = self.server.requests_served();
        self.casting.store(true, Ordering::SeqCst);
        self.session
            .load(&served.url, &didl::build(&item), start_at);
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
        let _gate = lock(&self.gate);
        if self.down.load(Ordering::SeqCst) {
            return;
        }
        self.server.seek_hint(secs);
        self.relay.set(secs);
        self.session.seek(secs);
    }

    /// Stops the TV and clears the server. Returns the last known position, so the player can
    /// resume locally from there.
    pub fn stop(&self) -> Option<f64> {
        let position = self.relay.finish();
        let _gate = lock(&self.gate);
        if !self.down.load(Ordering::SeqCst) {
            self.epoch.fetch_add(1, Ordering::SeqCst);
            self.generation.fetch_add(1, Ordering::SeqCst);
            if self.casting.swap(false, Ordering::SeqCst) {
                self.session.stop();
            }
            self.server.clear();
        }
        position
    }

    /// Master volume of the TV, 0 to 100.
    pub fn set_volume(&self, volume: u8) {
        self.session.set_volume(volume);
    }

    /// Sends the stop to the TV past the command queue and waits for the answer, at most 3 s. False when the
    /// TV may still play.
    fn stop_tv_now(&self) -> bool {
        let mut renderer = self.session.renderer().clone();
        renderer.request_timeout = Duration::from_secs(3);
        match renderer.stop() {
            // 701: nothing to stop.
            Ok(()) | Err(DlnaError::Upnp { code: 701, .. }) => true,
            Err(e) => {
                log::warn!("cast: the TV did not confirm the stop: {e}");
                false
            }
        }
    }

    /// Stops the TV and lets the listener go. Returns as soon as the TV has answered the stop, or has not
    /// within 3 s. A TV that was being started may still answer that later: [`CastController::settle`] sees it
    /// through.
    pub fn close(&self) -> Closed {
        if self.down.swap(true, Ordering::SeqCst) {
            return Closed::default();
        }
        let position = self.relay.finish();
        let was_casting = {
            let _gate = lock(&self.gate);
            self.epoch.fetch_add(1, Ordering::SeqCst);
            self.generation.fetch_add(1, Ordering::SeqCst);
            self.casting.swap(false, Ordering::SeqCst)
        };
        // Nothing else goes out from here on: a load under way does not go on to play.
        self.session.send(super::dlna::Command::Shutdown);
        // The stop goes out past the queue, which may be held up by a command the TV is slow to answer.
        let dropped = self.session.take_dropped_stop();
        let silent = !(was_casting || dropped) || self.stop_tv_now();
        if lock(&self.lan_lease).take().is_none() {
            self.server.stop();
        }
        Closed { position, silent }
    }

    /// After [`CastController::close`]: waits for the threads and, when the TV was being started, until it has
    /// answered that and has been stopped again. Until then a new cast to the same TV would be stopped with it.
    /// As long as two requests can take (16 s).
    pub fn settle(&self) {
        if self.session.shutdown() {
            self.stop_tv_now();
            self.session.wait_for_start();
        }
    }

    /// [`CastController::close`] and [`CastController::settle`]. Also done on drop.
    pub fn disconnect(&self) -> Closed {
        let closed = self.close();
        self.settle();
        closed
    }

    fn prepare_subtitle(
        &self,
        plan: &CastPlan,
        media: &CastMedia,
        source: &CastSource,
    ) -> Option<SidecarSub> {
        // Burnt-in subtitles are made by ffmpeg with the video: nothing to serve.
        if matches!(plan.subtitles, SubAction::BurnIn { .. }) {
            return None;
        }
        let result = subtitle_source(media, &plan.subtitles).and_then(|src| {
            src.map(|s| self.load_subtitle(&s, &source.path))
                .transpose()
        });
        match result {
            Ok(srt) => srt.map(|srt| SidecarSub { srt }),
            Err(reason) => {
                log::warn!("cast: subtitle unavailable: {reason}");
                self.listener.subtitle_unavailable(reason);
                None
            }
        }
    }

    fn load_subtitle(
        &self,
        src: &SubSource,
        media_path: &Path,
    ) -> std::result::Result<Vec<u8>, String> {
        let timeout = self.config.subtitle_timeout;
        let ffmpeg_srt = |args: Vec<OsString>| run_capture(&self.config.ffmpeg, &args, timeout);
        let base = |input: &Path| -> Vec<OsString> {
            ["-nostdin", "-v", "error", "-i"]
                .iter()
                .map(OsString::from)
                .chain([input.as_os_str().to_owned()])
                .collect()
        };
        let srt = match src {
            SubSource::ExternalSrt(path) => decode_srt(&read_srt_file(path)?),
            SubSource::ExternalConvert(path) => {
                let mut args = base(path);
                args.extend(["-f", "srt", "pipe:1"].map(OsString::from));
                ffmpeg_srt(args)?
            }
            SubSource::Embedded { ff_index } => {
                let key = SubCacheKey::new(media_path, *ff_index);
                let cached = key
                    .as_ref()
                    .and_then(|k| self.sub_cache.lock().ok()?.get(k).cloned());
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
        let (server, current, listener) = (
            self.server.clone(),
            self.generation.clone(),
            self.listener.clone(),
        );
        let timeout = self.config.connect_timeout;
        let spawned = thread::Builder::new()
            .name("cast-watchdog".into())
            .spawn(move || {
                let silent = watch_for_request(
                    || server.requests_served(),
                    baseline,
                    timeout,
                    WATCHDOG_POLL,
                    || current.load(Ordering::SeqCst) != generation,
                );
                if silent {
                    log::warn!(
                        "cast: the TV made no request within {} s",
                        timeout.as_secs_f32()
                    );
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
    (url.host.as_str(), url.port)
        .to_socket_addrs()
        .ok()
        .and_then(|mut a| a.next())
        .map(|a| a.ip())
        .ok_or_else(bad)
}

#[cfg(test)]
mod tests;
