//! The cast mode of the core behind one lock, and what Swift is told of it.

use super::*;
use lc::cast::session::{Cast, CastEvent, Here, Input, Local, Outcome, Request, STOP_WAIT};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64};

type Adapters = Arc<dyn Fn() -> Vec<Ipv4Addr> + Send + Sync>;

/// What the observer has to be told.
enum Told {
    KnownTvs(Vec<KnownTv>),
    Notice(CastNotice),
    Left(CastLeft),
    PlayNewFile,
    Snapshot(CastSnapshot),
}

pub(crate) struct Shared {
    cast: Mutex<Cast>,
    observer: Arc<dyn CastObserver>,
    /// The last number given to a snapshot or a leave (always taken with the lock held).
    seq: AtomicU64,
    outbox: Outbox<Told>,
    /// The app is opening another file.
    opening: AtomicBool,
    ffmpeg: Option<PathBuf>,
    /// The addresses to search from (the interfaces of this Mac; replaced in tests).
    adapters: Adapters,
}

impl Shared {
    pub(super) fn new(
        observer: Arc<dyn CastObserver>,
        ffmpeg: Option<PathBuf>,
        adapters: Adapters,
    ) -> Arc<Shared> {
        Arc::new_cyclic(|me: &Weak<Shared>| {
            let me = me.clone();
            let sink = move |event| {
                if let Some(shared) = me.upgrade() {
                    shared.on_event(event);
                }
            };
            Shared {
                cast: Mutex::new(Cast::new(Arc::new(sink))),
                observer,
                seq: AtomicU64::new(0),
                outbox: Outbox::default(),
                opening: AtomicBool::new(false),
                ffmpeg,
                adapters,
            }
        })
    }

    fn lock(&self) -> MutexGuard<'_, Cast> {
        lock_unpoisoned(&self.cast)
    }

    fn next_seq(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn snapshot_of(&self, cast: &Cast) -> CastSnapshot {
        let session = cast
            .view()
            .zip(cast.device())
            .map(|(view, device)| CastSessionInfo {
                device_name: device.name.clone(),
                phase: view.phase.into(),
                position: view.position,
                duration: view.duration.unwrap_or(0.0),
                volume: view.volume,
                muted: view.muted,
                leaving: view.leaving,
                takes_commands: cast.takes_commands(),
            });
        CastSnapshot {
            devices: cast
                .tvs
                .list()
                .into_iter()
                .map(|tv| CastDeviceItem {
                    id: tv.id,
                    name: tv.name,
                    model: tv.model,
                })
                .collect(),
            searching: cast.tvs.is_searching(),
            session,
            seq: self.next_seq(),
        }
    }

    pub(super) fn snapshot(&self) -> CastSnapshot {
        self.snapshot_of(&self.lock())
    }

    /// Runs `f` on the cast mode, then tells the observer what came of it.
    fn with(&self, f: impl FnOnce(&mut Cast) -> Outcome) {
        let mut cast = self.lock();
        let outcome = f(&mut cast);
        for action in outcome.here {
            self.outbox.push(match action {
                // Swift pauses when `start` says true.
                Here::Pause => continue,
                Here::Show(message) => Told::Notice(message.into()),
                Here::Left(left) => Told::Left(CastLeft::new(left, self.next_seq())),
                Here::PlayNewFile => Told::PlayNewFile,
            });
        }
        if outcome.changed {
            self.outbox.push(Told::Snapshot(self.snapshot_of(&cast)));
        }
        drop(cast);
        self.deliver();
    }

    /// Calls the observer, never with the lock of the cast mode held.
    fn deliver(&self) {
        self.outbox.deliver(|told| match told {
            Told::KnownTvs(tvs) => self.observer.on_known_tvs(tvs),
            Told::Notice(notice) => self.observer.on_notice(notice),
            Told::Left(left) => self.observer.on_left(left),
            Told::PlayNewFile => self.observer.on_play_new_file(),
            Told::Snapshot(snapshot) => self.observer.on_snapshot(snapshot),
        });
    }

    /// From the worker threads.
    fn on_event(&self, event: CastEvent) {
        match event {
            CastEvent::Devices(found, known) => self.with(|cast| {
                let known = known.into_iter().map(KnownTv::from).collect();
                self.outbox.push(Told::KnownTvs(known));
                cast.tvs.found(found);
                Outcome {
                    changed: true,
                    ..Outcome::default()
                }
            }),
            CastEvent::Session { id, report } => {
                let opening = self.opening.load(Ordering::SeqCst);
                self.with(|cast| cast.report(id, report, opening));
            }
        }
    }

    /// Another file is being opened, or that is over.
    pub(super) fn set_opening(&self, opening: bool) {
        self.opening.store(opening, Ordering::SeqCst);
    }

    pub(super) fn file_loaded(&self, path: &str) {
        self.with(|cast| cast.file_loaded(Path::new(path)));
    }

    pub(super) fn next_file_follows(&self) -> bool {
        self.lock().next_file_follows()
    }

    pub(super) fn tv_for_next(&self) -> Option<u64> {
        self.lock().tv_for_next()
    }

    pub(super) fn next_file_done(&self) {
        self.lock().next_file_done();
    }

    pub(super) fn search(&self, known: Vec<CoreKnownTv>) -> bool {
        let mut started = false;
        self.with(|cast| {
            let adapters = Arc::clone(&self.adapters);
            started = cast.search(known, true, move || adapters());
            Outcome {
                changed: started,
                ..Outcome::default()
            }
        });
        started
    }

    pub(super) fn cannot_burn_subtitles(&self) -> bool {
        self.lock().cannot_burn_subtitles()
    }

    /// False when a cast is running already or the TV is not in the list.
    pub(super) fn start(self: &Arc<Self>, player: Arc<lc::Player>, request: CastRequest) -> bool {
        let mut session = None;
        self.with(|cast| {
            let Some(device) = cast.tvs.device(request.device_id).cloned() else {
                return Outcome::default();
            };
            let outcome = cast.start(Request {
                device,
                path: request.path.into(),
                title: request.title,
                player: Some(player),
                ffmpeg: self.ffmpeg.clone(),
                prefs: CastPrefs {
                    quality: request.quality.into(),
                    audio_track: request.audio_track,
                    sub_track: request.sub_track,
                    keep_sub_style: request.keep_sub_style,
                },
                local: Local {
                    position: request.position,
                    duration: request.duration,
                    volume: request.volume,
                    paused: request.paused,
                },
                lan: Arc::clone(crate::phone_remote::lan()),
                preflight: None,
            });
            if outcome.is_some() {
                session = cast.session_id();
            }
            outcome.unwrap_or_default()
        });
        let Some(id) = session else {
            return false;
        };
        let me = Arc::clone(self);
        let ticker = std::thread::Builder::new()
            .name("lanterna-cast-tick".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_secs(1));
                    if me.lock().session_id() != Some(id) {
                        break;
                    }
                    let opening = me.opening.load(Ordering::SeqCst);
                    me.with(|cast| cast.tick(opening));
                }
            });
        if let Err(e) = ticker {
            log::warn!("cast: cannot start the ticker: {e}");
        }
        true
    }

    pub(super) fn recast(
        &self,
        audio_track: Option<i64>,
        sub_track: Option<i64>,
        keep_sub_style: bool,
    ) {
        self.with(|cast| {
            let Some(quality) = cast.prefs().map(|p| p.quality) else {
                return Outcome::default();
            };
            cast.tracks_changed(CastPrefs {
                quality,
                audio_track,
                sub_track,
                keep_sub_style,
            })
        });
    }

    pub(super) fn input(&self, input: Input) {
        self.with(|cast| cast.input(input));
    }

    /// Closing the application: the TV is stopped before the process goes, within a few seconds. Waits
    /// without the lock, which the workers need to finish.
    pub(super) fn shutdown(&self) {
        let stops = {
            let mut cast = self.lock();
            cast.quit();
            cast.stops()
        };
        stops.wait(STOP_WAIT);
    }
}
