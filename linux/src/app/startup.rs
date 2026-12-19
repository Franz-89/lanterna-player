//! Player start-up on a background thread. The core's callbacks reach the main loop through the
//! controller's bridge; the events here are only about the player's creation and opening files.
//!
//! The thread is spawned at the very beginning of `main` but waits for the window's first paint
//! before loading libmpv and creating the player, so the window is not slowed down. Its results are
//! turned into an [`Event`] and delivered on the main thread, where the UI lives.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;

use gtk::glib;
use lanterna_core::{Player, PlayerConfig, PlayerListener, Settings, default_dirs};

/// libmpv as the system installs it; `LANTERNA_MPV_DLL` points elsewhere (development builds).
const LIBMPV_DEFAULT: &str = "libmpv.so.2";

/// Something the player did, delivered on the main thread.
pub enum Event {
    /// The player exists; its first file, if any, opens once the renderer is attached.
    Ready(Arc<Player>),
    /// The player could not be created.
    StartupFailed(String),
}

/// What the main thread tells the start-up thread.
enum Message {
    /// Whether this process is the primary instance (not a forwarder).
    Primary(bool),
    /// The window has been painted for the first time: the player may be created.
    WindowPainted,
    /// The application is shutting down: stop without creating or opening anything.
    Quit,
}

/// Main-thread bookkeeping of what the user asked to open before the player could.
#[derive(Default)]
struct Requests {
    /// The latest files requested while the renderer was not attached yet; the last request wins.
    pending: Option<Vec<PathBuf>>,
    attached: bool,
}

/// Handle on the start-up thread.
pub struct Startup {
    to_thread: mpsc::Sender<Message>,
    requests: RefCell<Requests>,
    quitting: Arc<AtomicBool>,
    thread: RefCell<Option<JoinHandle<()>>>,
}

impl Startup {
    /// Starts creating the player. `files` (the command line; one file or a playlist) are handed
    /// back by [`Startup::renderer_attached`] once the renderer is attached: mpv refuses to start
    /// video without a render context.
    pub fn begin(
        files: Vec<PathBuf>,
        settings: Settings,
        listener: Arc<dyn PlayerListener>,
    ) -> Startup {
        let (to_thread, messages) = mpsc::channel();
        let quitting = Arc::new(AtomicBool::new(false));
        let thread_quitting = quitting.clone();
        let spawned = std::thread::Builder::new()
            .name("lanterna-startup".into())
            .spawn(move || run(&messages, &thread_quitting, settings, listener));
        let thread = match spawned {
            Ok(handle) => Some(handle),
            Err(e) => {
                post(Event::StartupFailed(format!(
                    "cannot start the player thread: {e}"
                )));
                None
            }
        };
        Startup {
            to_thread,
            requests: RefCell::new(Requests {
                pending: Some(files).filter(|f| !f.is_empty()),
                attached: false,
            }),
            quitting,
            thread: RefCell::new(thread),
        }
    }

    /// Tells the thread whether this process is the primary instance.
    pub fn decide(&self, primary: bool) {
        let _ = self.to_thread.send(Message::Primary(primary));
    }

    /// The window has been painted: the player is created now.
    pub fn window_painted(&self) {
        let _ = self.to_thread.send(Message::WindowPainted);
    }

    /// The video renderer is attached: files may be opened from now on. Returns the files requested
    /// meanwhile, which the caller opens (through the controller's command queue, so it stays
    /// ordered with every later command).
    pub fn renderer_attached(&self) -> Option<Vec<PathBuf>> {
        let mut requests = self.requests.borrow_mut();
        requests.attached = true;
        requests.pending.take()
    }

    /// Asks to open `paths` (the command-line files, or those forwarded by a second launch). Before
    /// the renderer is attached they are only remembered, replacing any earlier request, and `None`
    /// comes back; after, the paths come back for the caller to open.
    pub fn request_open(&self, paths: Vec<PathBuf>) -> Option<Vec<PathBuf>> {
        let mut requests = self.requests.borrow_mut();
        if requests.attached {
            Some(paths)
        } else {
            requests.pending = Some(paths);
            None
        }
    }

    /// The application is shutting down: the thread creates and opens nothing from now on, and a
    /// player it is creating at this moment is shut down by the thread itself. Waits for the thread.
    pub fn quit(&self) {
        self.quitting.store(true, Ordering::SeqCst);
        let _ = self.to_thread.send(Message::Quit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The start-up thread: waits for the window, creates the player.
fn run(
    messages: &mpsc::Receiver<Message>,
    quitting: &AtomicBool,
    settings: Settings,
    listener: Arc<dyn PlayerListener>,
) {
    // A second launch only hands its file over to the first one and exits: it must not start anything.
    if !matches!(messages.recv(), Ok(Message::Primary(true))) {
        return;
    }
    // The window comes first: loading libmpv and creating the player while GTK builds the window
    // delayed its first paint by about 150 ms in the VM, and the first video frame cannot come
    // earlier anyway (the renderer is attached once the window has painted).
    if !matches!(messages.recv(), Ok(Message::WindowPainted)) || quitting.load(Ordering::SeqCst) {
        return;
    }
    let player = match create_player(settings, listener) {
        Ok(player) => player,
        Err(message) => return post(Event::StartupFailed(message)),
    };
    if quitting.load(Ordering::SeqCst) {
        player.shutdown();
        return;
    }
    post(Event::Ready(player));
}

/// The libmpv to load: the system one, or the one named by `LANTERNA_MPV_DLL`.
pub fn libmpv_path() -> PathBuf {
    std::env::var_os("LANTERNA_MPV_DLL")
        .map_or_else(|| PathBuf::from(LIBMPV_DEFAULT), PathBuf::from)
}

fn create_player(
    settings: Settings,
    listener: Arc<dyn PlayerListener>,
) -> Result<Arc<Player>, String> {
    let mut config = PlayerConfig::new(libmpv_path(), default_dirs().data_dir);
    config.settings = settings;
    config.render_api = true;
    // An output device that was unplugged must not stop playback: mpv keeps an audio chain that
    // can be switched back to the default device.
    config
        .mpv_options
        .push(("audio-fallback-to-null".into(), "yes".into()));
    Player::new(config, listener).map_err(|e| format!("cannot start the player: {e}"))
}

/// Main-thread side of the bridge: the receiver, and events that arrived before it was set.
#[derive(Default)]
struct Sink {
    handler: Option<Rc<dyn Fn(Event)>>,
    early: VecDeque<Event>,
}

thread_local! {
    static SINK: RefCell<Sink> = RefCell::new(Sink::default());
}

/// Sets the receiver of player events (main thread only) and hands it what arrived already.
pub fn connect(handler: impl Fn(Event) + 'static) {
    let handler: Rc<dyn Fn(Event)> = Rc::new(handler);
    let early = SINK.with(|sink| {
        let mut sink = sink.borrow_mut();
        sink.handler = Some(handler.clone());
        std::mem::take(&mut sink.early)
    });
    for event in early {
        handler(event);
    }
}

/// Queues `event` for the main loop, from any thread.
fn post(event: Event) {
    glib::MainContext::default().invoke(move || {
        let handler = SINK.with(|sink| {
            let mut sink = sink.borrow_mut();
            match sink.handler.clone() {
                Some(handler) => Some((handler, event)),
                None => {
                    sink.early.push_back(event);
                    None
                }
            }
        });
        if let Some((handler, event)) = handler {
            handler(event);
        }
    });
}
