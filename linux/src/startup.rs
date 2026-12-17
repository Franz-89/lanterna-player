//! Player start-up on a background thread, and the bridge that carries the core's callbacks to the
//! GLib main loop.
//!
//! The thread is spawned at the very beginning of `main` but waits for the window's first paint
//! before loading libmpv and creating the player, so the window is not slowed down. The core calls its listener from its own threads; every call is
//! turned into an [`Event`] and delivered on the main thread, where the UI lives.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc;

use gtk::glib;
use lanterna_core::{EndReason, MediaInfo, PlaybackState, Player, PlayerConfig, PlayerListener, Settings, default_dirs};

use crate::timing;

/// libmpv as the system installs it; `LANTERNA_MPV_DLL` points elsewhere (development builds).
const LIBMPV_DEFAULT: &str = "libmpv.so.2";

/// Something the player did, delivered on the main thread.
pub enum Event {
    /// The player exists; its first file, if any, opens once the renderer is attached.
    Ready(Arc<Player>),
    /// The player could not be created.
    StartupFailed(String),
    FileLoaded(MediaInfo),
    /// Playback failed or was reported as an error by mpv.
    Error(String),
}

/// What the main thread tells the start-up thread.
enum Message {
    /// Whether this process is the primary instance (not a forwarder).
    Primary(bool),
    /// The video renderer is attached: the file can be opened now.
    RendererAttached,
    /// The window has been painted for the first time: the player may be created.
    WindowPainted,
}

/// Handle on the start-up thread.
pub struct Startup {
    to_thread: mpsc::Sender<Message>,
}

impl Startup {
    /// Starts creating the player. `file` is opened once the renderer has been attached
    /// ([`Startup::renderer_attached`]): mpv refuses to start video without a render context.
    pub fn begin(file: Option<PathBuf>) -> Startup {
        let (to_thread, messages) = mpsc::channel();
        let spawned = std::thread::Builder::new().name("lanterna-startup".into()).spawn(move || {
            // A second launch only hands its file over to the first one and exits: it must not
            // start anything.
            if !matches!(messages.recv(), Ok(Message::Primary(true))) {
                return;
            }
            // The window comes first: loading libmpv and creating the player while GTK builds the
            // window delayed its first paint by about 150 ms in the VM, and the first video frame
            // cannot come earlier anyway (the renderer is attached once the window has painted).
            if !matches!(messages.recv(), Ok(Message::WindowPainted)) {
                return;
            }
            let player = match create_player() {
                Ok(player) => player,
                Err(message) => return post(Event::StartupFailed(message)),
            };
            post(Event::Ready(player.clone()));
            let Some(file) = file else { return };
            if matches!(messages.recv(), Ok(Message::RendererAttached))
                && let Err(e) = player.open(&file)
            {
                post(Event::Error(format!("cannot open {}: {e}", file.display())));
            }
        });
        if let Err(e) = spawned {
            post(Event::StartupFailed(format!("cannot start the player thread: {e}")));
        }
        Startup { to_thread }
    }

    /// Tells the thread whether this process is the primary instance.
    pub fn decide(&self, primary: bool) {
        let _ = self.to_thread.send(Message::Primary(primary));
    }

    /// The window has been painted: the player is created now.
    pub fn window_painted(&self) {
        let _ = self.to_thread.send(Message::WindowPainted);
    }

    /// The video renderer is attached: the first file may be opened (on the start-up thread).
    pub fn renderer_attached(&self) {
        let _ = self.to_thread.send(Message::RendererAttached);
    }
}

fn create_player() -> Result<Arc<Player>, String> {
    let libmpv = std::env::var_os("LANTERNA_MPV_DLL").map_or_else(|| PathBuf::from(LIBMPV_DEFAULT), PathBuf::from);
    let dirs = default_dirs();
    let settings = Settings::load(&dirs.config_dir).map_err(|e| format!("cannot load settings: {e}"))?;
    let mut config = PlayerConfig::new(libmpv, dirs.data_dir);
    config.settings = settings;
    config.render_api = true;
    Player::new(config, Arc::new(Listener)).map_err(|e| format!("cannot start the player: {e}"))
}

/// Core callbacks, on the core's threads: forward them to the main loop.
struct Listener;

impl PlayerListener for Listener {
    fn on_state_changed(&self, _state: PlaybackState) {}

    fn on_file_loaded(&self, info: MediaInfo) {
        // Marked here, not after the hop to the main loop, so the measure does not include the wait.
        timing::mark_loaded();
        post(Event::FileLoaded(info));
    }

    fn on_end_of_file(&self, reason: EndReason) {
        if let EndReason::Error = reason {
            post(Event::Error("the file could not be played".into()));
        }
    }

    fn on_error(&self, message: String) {
        post(Event::Error(message));
    }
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
