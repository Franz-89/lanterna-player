//! A casting session: commands run on a worker thread and the state is polled on another, so the
//! caller (the UI) never waits for the renderer.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::DlnaError;
use super::renderer::{Renderer, TransportState};

const POLL_LOADED: Duration = Duration::from_millis(500);
const POLL_IDLE: Duration = Duration::from_secs(2);
/// Consecutive failed polls behind each error event: one after 3, another after 6, and so on.
const POLL_FAILURES: u32 = 3;
/// How long `shutdown` waits for a thread that is inside a slow call before leaving it to finish alone.
const JOIN_GRACE: Duration = Duration::from_secs(1);

/// What was being done when an error happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandKind {
    Load,
    Play,
    Pause,
    Seek,
    Stop,
    SetVolume,
    /// Reading the state of the renderer failed repeatedly (the TV is gone or unreachable).
    Poll,
}

/// A command for the worker.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Stop, `SetAVTransportURI`, `Play`, then seek to `start_at`. Supersedes everything still queued.
    Load {
        url: String,
        didl: String,
        start_at: Option<f64>,
    },
    Play,
    Pause,
    /// Consecutive seeks are coalesced: only the last one runs.
    Seek(f64),
    Stop,
    SetVolume(u8),
    /// Ends the session (queued commands are dropped).
    Shutdown,
}

/// Receives the events of a session, from the worker and poller threads. Must not block for long.
pub trait SessionListener: Send + Sync {
    /// The transport state changed (also the first time it is read after a load).
    fn state(&self, _state: TransportState) {}
    /// Position and duration of the item, on every poll while something is loaded or playing.
    fn position(&self, _track_time: Option<f64>, _duration: Option<f64>) {}
    /// A command failed.
    fn error(&self, _command: CommandKind, _error: DlnaError) {}
    /// A load finished: the renderer is playing the new item.
    fn loaded(&self) {}
}

struct St {
    queue: VecDeque<Command>,
    loaded: bool,
    poke: bool,
    force_state: bool,
    shutdown: bool,
    /// The worker is running a `Load` or a `Play`: the TV may start playing when it answers.
    starting: bool,
    /// The shutdown threw away a `Stop` that had not gone out yet.
    stop_dropped: bool,
    /// The shutdown came while the TV was being started.
    start_cut: bool,
    /// Counts the loads queued: a load that fails while a newer one exists is not an error.
    load_seq: u64,
}

struct Shared {
    renderer: Arc<Renderer>,
    pub(super) listener: Arc<dyn SessionListener>,
    st: Mutex<St>,
    worker_cv: Condvar,
    poll_cv: Condvar,
    down: AtomicBool,
}

use crate::common::util::lock;

impl Shared {
    fn quiet(&self) -> bool {
        self.down.load(Ordering::SeqCst)
    }

    fn error(&self, kind: CommandKind, e: DlnaError) {
        log::warn!("dlna {kind:?} failed: {e}");
        if !self.quiet() {
            self.listener.error(kind, e);
        }
    }

    fn set_loaded(&self, loaded: bool, force_state: bool) {
        let mut g = lock(&self.st);
        g.loaded = loaded;
        g.poke = true;
        g.force_state |= force_state;
        self.poll_cv.notify_all();
    }

    fn poke(&self) {
        lock(&self.st).poke = true;
        self.poll_cv.notify_all();
    }
}

/// A renderer with a command queue and a poller. Dropping it shuts it down (without stopping the
/// playback: send [`Command::Stop`] first for that).
pub struct CastSession {
    shared: Arc<Shared>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl CastSession {
    pub fn new(renderer: Renderer, listener: Arc<dyn SessionListener>) -> CastSession {
        let shared = Arc::new(Shared {
            renderer: Arc::new(renderer),
            listener,
            st: Mutex::new(St {
                queue: VecDeque::new(),
                loaded: false,
                poke: false,
                force_state: false,
                shutdown: false,
                starting: false,
                stop_dropped: false,
                start_cut: false,
                load_seq: 0,
            }),
            worker_cv: Condvar::new(),
            poll_cv: Condvar::new(),
            down: AtomicBool::new(false),
        });
        let spawn = |name: &str, f: fn(Arc<Shared>)| {
            let s = shared.clone();
            thread::Builder::new()
                .name(name.into())
                .spawn(move || f(s))
                .expect("spawn dlna thread")
        };
        let threads = vec![spawn("dlna-worker", worker), spawn("dlna-poller", poller)];
        CastSession {
            shared,
            threads: Mutex::new(threads),
        }
    }

    /// The renderer, for direct (blocking) calls the session does not wrap.
    pub fn renderer(&self) -> &Renderer {
        &self.shared.renderer
    }

    /// Queues a command and returns at once.
    pub fn send(&self, cmd: Command) {
        let mut g = lock(&self.shared.st);
        if g.shutdown {
            return;
        }
        match cmd {
            Command::Shutdown => {
                g.shutdown = true;
                g.stop_dropped = g.queue.iter().any(|c| matches!(c, Command::Stop));
                g.start_cut = g.starting;
                g.queue.clear();
                self.shared.down.store(true, Ordering::SeqCst);
            }
            Command::Load { .. } => {
                g.load_seq += 1;
                g.queue.clear();
                g.queue.push_back(cmd);
            }
            Command::Seek(_) | Command::SetVolume(_) => {
                let same = |a: &Command, b: &Command| {
                    std::mem::discriminant(a) == std::mem::discriminant(b)
                };
                match g.queue.back_mut() {
                    Some(last) if same(last, &cmd) => *last = cmd,
                    _ => g.queue.push_back(cmd),
                }
            }
            _ => g.queue.push_back(cmd),
        }
        self.shared.worker_cv.notify_all();
        if g.shutdown {
            self.shared.poll_cv.notify_all();
        }
    }

    pub fn load(&self, url: &str, didl: &str, start_at: Option<f64>) {
        self.send(Command::Load {
            url: url.into(),
            didl: didl.into(),
            start_at,
        });
    }

    pub fn play(&self) {
        self.send(Command::Play);
    }

    pub fn pause(&self) {
        self.send(Command::Pause);
    }

    pub fn seek(&self, secs: f64) {
        self.send(Command::Seek(secs));
    }

    pub fn stop(&self) {
        self.send(Command::Stop);
    }

    pub fn set_volume(&self, volume: u8) {
        self.send(Command::SetVolume(volume));
    }

    /// Ends the session and waits for the threads; a thread stuck in a slow call is left to finish
    /// alone after a short grace period (it sends no more events).
    ///
    /// Queued commands are dropped. True when the caller has to stop the TV: one of them was a `Stop`, or
    /// the TV was being started and may play after a stop sent past the queue.
    pub fn shutdown(&self) -> bool {
        self.send(Command::Shutdown);
        let handles = std::mem::take(&mut *lock(&self.threads));
        let deadline = Instant::now() + JOIN_GRACE;
        for h in handles {
            while !h.is_finished() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(2));
            }
            if h.is_finished() {
                let _ = h.join();
            }
        }
        let mut g = lock(&self.shared.st);
        std::mem::take(&mut g.stop_dropped) | std::mem::take(&mut g.start_cut)
    }
}

impl CastSession {
    /// After a [`Command::Shutdown`]: true, once, when it threw away a `Stop`, so the TV still has to be told.
    pub fn take_dropped_stop(&self) -> bool {
        std::mem::take(&mut lock(&self.shared.st).stop_dropped)
    }

    /// After the shutdown: waits until nothing this session sent can make the TV play any more. A load ends
    /// at the request it is at, and one that had got to `Play` sends a last `Stop`: two requests at most.
    pub fn wait_for_start(&self) {
        let deadline =
            Instant::now() + self.shared.renderer.request_timeout * 2 + Duration::from_secs(1);
        while lock(&self.shared.st).starting && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for CastSession {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn worker(sh: Arc<Shared>) {
    loop {
        let (cmd, seq) = {
            let mut g = lock(&sh.st);
            loop {
                if g.shutdown {
                    return;
                }
                if let Some(c) = g.queue.pop_front() {
                    g.starting = matches!(c, Command::Load { .. } | Command::Play);
                    break (c, g.load_seq);
                }
                g = sh.worker_cv.wait(g).unwrap_or_else(|e| e.into_inner());
            }
        };
        run(&sh, cmd, seq);
        lock(&sh.st).starting = false;
        sh.poke();
    }
}

/// `seq` is the number of the newest load queued when `cmd` was taken from the queue.
fn run(sh: &Shared, cmd: Command, seq: u64) {
    let r = &sh.renderer;
    let fail = |kind: CommandKind, res: Result<(), DlnaError>| {
        if let Err(e) = res {
            sh.error(kind, e);
        }
    };
    match cmd {
        Command::Load {
            url,
            didl,
            start_at,
        } => {
            // A renderer that is already stopped answers 701: nothing to report.
            let _ = r.stop();
            // The TV refusing an item that a newer load already replaced is not an error: the newer load decides.
            let superseded = || lock(&sh.st).load_seq != seq;
            // Closing: whoever shut the session down stops the TV, which must not start after that.
            if sh.quiet() {
                return;
            }
            if let Err(e) = r.set_uri(&url, &didl) {
                if superseded() {
                    log::info!("dlna: a load that was replaced meanwhile failed ({e}): ignored");
                    return;
                }
                sh.set_loaded(false, false);
                return sh.error(CommandKind::Load, e);
            }
            if sh.quiet() {
                return;
            }
            sh.set_loaded(true, true);
            if let Err(e) = r.play() {
                if superseded() {
                    log::info!("dlna: a load that was replaced meanwhile failed ({e}): ignored");
                    return;
                }
                sh.set_loaded(false, false);
                return sh.error(CommandKind::Load, e);
            }
            if sh.quiet() {
                // The session was shut down while the TV was starting.
                let _ = r.stop();
                return;
            }
            if superseded() {
                return;
            }
            if !sh.quiet() {
                sh.listener.loaded();
            }
            if let Some(t) = start_at.filter(|t| *t > 0.0) {
                fail(CommandKind::Seek, r.seek(t));
            }
        }
        Command::Play => {
            fail(CommandKind::Play, r.play());
            if sh.quiet() {
                let _ = r.stop();
            }
        }
        Command::Pause => fail(CommandKind::Pause, r.pause()),
        Command::Seek(t) => fail(CommandKind::Seek, r.seek(t)),
        Command::Stop => {
            let res = r.stop();
            sh.set_loaded(false, false);
            fail(CommandKind::Stop, res);
        }
        Command::SetVolume(v) => fail(CommandKind::SetVolume, r.set_volume(v)),
        Command::Shutdown => {}
    }
}

fn poller(sh: Arc<Shared>) {
    let mut last: Option<TransportState> = None;
    let mut failures = 0u32;
    loop {
        let loaded = {
            let mut g = lock(&sh.st);
            if g.shutdown {
                return;
            }
            if !g.poke {
                let interval = if g.loaded { POLL_LOADED } else { POLL_IDLE };
                g = sh
                    .poll_cv
                    .wait_timeout(g, interval)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
                if g.shutdown {
                    return;
                }
            }
            g.poke = false;
            if std::mem::take(&mut g.force_state) {
                last = None;
            }
            g.loaded
        };
        match sh.renderer.transport() {
            Ok(state) => {
                failures = 0;
                let active = matches!(
                    state,
                    TransportState::Playing
                        | TransportState::Paused
                        | TransportState::Transitioning
                );
                if last.as_ref() != Some(&state) {
                    last = Some(state.clone());
                    if !sh.quiet() {
                        sh.listener.state(state);
                    }
                }
                if loaded || active {
                    match sh.renderer.position() {
                        Ok(p) if !sh.quiet() => sh.listener.position(p.track_time, p.duration),
                        Ok(_) => {}
                        Err(e) => log::debug!("dlna position poll failed: {e}"),
                    }
                }
            }
            Err(e) => {
                failures += 1;
                log::debug!("dlna state poll failed ({failures}): {e}");
                if failures.is_multiple_of(POLL_FAILURES) {
                    sh.error(CommandKind::Poll, e);
                }
            }
        }
    }
}
