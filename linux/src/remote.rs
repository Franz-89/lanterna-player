//! Phone remote control: a page the phone opens in its browser, served by the core on the local
//! network, that drives the player through the same paths as the keyboard and the bar. Same
//! behaviour as windows/src/phone_remote.rs, without the firewall step Windows has (nothing on
//! Linux asks, as for casting).
//!
//! Nothing listens until the user opens Playback ▸ Phone remote control…. The session lives until
//! the user turns it off in its panel or the window closes; closing only the panel keeps it. The
//! core owns the server, the page, the pairing code and the protocol; this file picks the network,
//! pushes the player's state to the phones while any is connected and runs their commands on the
//! main thread.

pub(crate) mod panel;

use std::cell::RefCell;
use std::net::IpAddr;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::glib;
use lanterna_core::cast::http::LanHttp;
use lanterna_core::cast::http::remote::{
    FileWatch, RemoteCommand, RemoteControl, RemoteInput, RemoteNetwork, RemotePage, RemoteTrack,
    TvView, qr,
};
use lanterna_core::media::profile::Renderer;
use lanterna_core::panels::remote::remote_rows;
use lanterna_core::{MediaProfile, TrackKind};

use crate::app::state::Inner;
use crate::cast::local_networks;
use crate::controls::thumb::ThumbWorker;
use crate::i18n::{self, Key};
use crate::input::{Command, text_of};
use crate::panels::panel::Panel;
use crate::panels::settings::{PanelKind, rows_panel};
use crate::theme;

/// How often the state goes to the phones while at least one is connected.
const TICK: Duration = Duration::from_millis(100);

/// What the session keeps in the application.
pub(crate) struct Remote {
    /// The listener the phones and a TV share (see `cast_request`).
    pub(crate) lan: Arc<LanHttp>,
    control: Option<RemoteControl>,
    /// The phones that were connected at the last look.
    clients: Vec<IpAddr>,
    image: Option<Box<qr::Matrix>>,
    /// The load the phones were shown, and the number their thumbnail goes by.
    file: FileWatch<Instant>,
    thumbnail_requested: bool,
    /// Sends the state while a phone is connected.
    timer: Option<glib::SourceId>,
    /// A hand-over to the main thread is on its way.
    wake: Arc<AtomicBool>,
    /// The timer is running its callback now.
    in_tick: bool,
    /// The question before starting is on screen.
    asking: bool,
}

impl Remote {
    pub(crate) fn new() -> Remote {
        Remote {
            lan: Arc::default(),
            control: None,
            clients: Vec::new(),
            image: None,
            file: FileWatch::default(),
            thumbnail_requested: false,
            timer: None,
            wake: Arc::default(),
            in_tick: false,
            asking: false,
        }
    }

    pub(crate) fn is_on(&self) -> bool {
        self.control.is_some()
    }
}

thread_local! {
    /// What the main thread does when a phone sent a command or connected or left.
    static SINK: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

impl Inner {
    /// Connects the session to the main loop. Call once, on the main thread.
    pub(crate) fn install_remote(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        SINK.with(|s| {
            *s.borrow_mut() = Some(Rc::new(move || {
                crate::app::state::alive(&weak, |i| i.on_phone_remote_wake());
            }));
        });
    }

    pub(crate) fn phone_remote_on(&self) -> bool {
        self.remote.borrow().is_on()
    }

    /// Playback ▸ Phone remote control…: shows the panel of a running session. Starting one asks
    /// first, every time: anyone with the link controls the player, and nothing listens before
    /// the user says yes. Cancel, Esc or a closed window leave nothing open.
    pub(crate) fn open_phone_remote(self: &Rc<Self>) {
        if crate::pip::is_pip() || self.cast.borrow().mode.is_closed() {
            return;
        }
        if self.leave_editor_for(|i| i.open_phone_remote()) {
            return;
        }
        if self.phone_remote_on() {
            self.show_phone_remote_panel();
            return;
        }
        if std::mem::replace(&mut self.remote.borrow_mut().asking, true) {
            return;
        }
        self.s.borrow_mut().dialog_open = true;
        let weak = Rc::downgrade(self);
        crate::dialogs::confirm::ask(
            &self.window,
            i18n::text(Key::RemoteConsent),
            crate::dialogs::confirm::Buttons::OkCancel,
            move |accepted| {
                crate::app::state::alive(&weak, |i| {
                    i.remote.borrow_mut().asking = false;
                    i.s.borrow_mut().dialog_open = false;
                    if !accepted || crate::pip::is_pip() || i.cast.borrow().mode.is_closed() {
                        return;
                    }
                    if i.start_phone_remote() {
                        i.show_phone_remote_panel();
                    } else {
                        i.osd_error(|| i18n::text(Key::RemoteFailed).to_owned());
                    }
                })
            },
        );
    }

    /// Opens the listener and the pairing. False when the system refuses.
    fn start_phone_remote(self: &Rc<Self>) -> bool {
        let network = RemoteNetwork::pick(local_networks());
        let wake = {
            let pending = Arc::clone(&self.remote.borrow().wake);
            move || {
                if !pending.swap(true, Ordering::SeqCst) {
                    let pending = Arc::clone(&pending);
                    glib::idle_add_once(move || {
                        pending.store(false, Ordering::SeqCst);
                        if let Some(sink) = SINK.with(|s| s.borrow().clone()) {
                            sink();
                        }
                    });
                }
            }
        };
        let lan = Arc::clone(&self.remote.borrow().lan);
        let control = match RemoteControl::start(
            lan,
            network,
            RemotePage::new(i18n::language().code(), &text_of),
            wake.clone(),
        ) {
            Ok(control) => control,
            Err(e) => {
                log::warn!("phone remote could not start: {e}");
                return false;
            }
        };
        control.on_clients_changed(wake);
        {
            let mut r = self.remote.borrow_mut();
            r.image = qr::encode(&control.address()).map(Box::new);
            r.control = Some(control);
        }
        self.poll_phone_remote();
        true
    }

    /// Turns the session off: the address stops working, the phones are cut and nothing stays
    /// armed.
    pub(crate) fn stop_phone_remote(self: &Rc<Self>) {
        let (control, timer) = {
            let mut r = self.remote.borrow_mut();
            r.clients.clear();
            r.image = None;
            r.file.forget();
            r.thumbnail_requested = false;
            (r.control.take(), r.timer.take())
        };
        if let Some(timer) = timer {
            timer.remove();
        }
        // Closes the sockets and, when no TV needs it, the listener.
        drop(control);
    }

    /// The window closes: the session ends with it.
    pub(crate) fn phone_remote_shutdown(self: &Rc<Self>) {
        self.stop_phone_remote();
    }

    /// Commands that were decided for the file that is leaving are not for the next one.
    pub(crate) fn forget_phone_commands(&self) {
        if let Some(control) = &self.remote.borrow().control {
            drop(control.take_commands());
        }
    }

    /// A phone sent a command or connected or left: run the commands, then look at the phones and
    /// send the state.
    fn on_phone_remote_wake(self: &Rc<Self>) {
        self.run_phone_commands();
        self.poll_phone_remote();
    }

    // ------------------------------------------------------------------ state

    /// What the phones see now, and who is connected. Called when something woke the session and,
    /// while a phone is connected, every tick.
    pub(crate) fn poll_phone_remote(self: &Rc<Self>) {
        if !self.phone_remote_on() {
            return;
        }
        let input = self.remote_input();
        let media = input.has_media.then(|| self.controller.media()).flatten();
        let identity = media.as_ref().map(|m| m.loaded_at);
        let preview = self.media_preview_allowed();
        let (clients, thumbnail, new_file, who_changed) = {
            let mut r = self.remote.borrow_mut();
            let new_file = r.file.observe(identity);
            let revision = r.file.revision();
            let Some(control) = r.control.as_ref() else {
                return;
            };
            let clients = control.clients();
            let needs_thumbnail = new_file || !r.thumbnail_requested;
            let thumbnail = match &media {
                Some(info) if needs_thumbnail && preview && !clients.is_empty() => {
                    // A frame of a video, the one still of a 3D model (duration 0), or the cover (audio): pictures show none.
                    let profile = MediaProfile::for_info(info);
                    let secs = (profile.seek_preview || profile.renderer == Renderer::Model)
                        .then(|| (info.duration * 0.1).max(0.0));
                    Some((
                        PathBuf::from(&info.path),
                        secs,
                        control.thumbnail_target(revision),
                    ))
                }
                _ => None,
            };
            control.publish(input.state(), revision);
            if new_file || thumbnail.is_some() {
                r.thumbnail_requested = thumbnail.is_some();
            }
            let who_changed = r.clients != clients;
            r.clients = clients.clone();
            (clients, thumbnail, new_file, who_changed)
        };
        if new_file {
            // Commands a phone sent about the file that went are not for this one.
            self.forget_phone_commands();
        }
        if let Some((path, secs, target)) = thumbnail {
            self.s
                .borrow_mut()
                .thumbs
                .get_or_insert_with(ThumbWorker::spawn_default)
                .request_remote(path, secs, target);
        }
        self.sync_phone_timer(!clients.is_empty());
        if who_changed {
            self.refresh_phone_remote_panel();
        }
    }

    /// The timer runs while a phone is connected and not otherwise.
    fn sync_phone_timer(self: &Rc<Self>, wanted: bool) {
        let mut r = self.remote.borrow_mut();
        match (wanted, r.timer.is_some()) {
            (true, false) => {
                let weak = Rc::downgrade(self);
                r.timer = Some(glib::timeout_add_local(TICK, move || {
                    let Some(inner) = weak.upgrade() else {
                        return glib::ControlFlow::Break;
                    };
                    inner.remote.borrow_mut().in_tick = true;
                    inner.poll_phone_remote();
                    let mut r = inner.remote.borrow_mut();
                    r.in_tick = false;
                    if r.timer.is_some() {
                        glib::ControlFlow::Continue
                    } else {
                        glib::ControlFlow::Break
                    }
                }));
            }
            (false, true) => {
                if let Some(timer) = r.timer.take() {
                    // Inside its own call the timer ends by returning from it.
                    if !r.in_tick {
                        timer.remove();
                    }
                }
            }
            _ => {}
        }
    }

    /// What the core needs of the player to build the phone's state and to judge its commands.
    fn remote_input(&self) -> RemoteInput {
        let (wanted, loading) = {
            let s = self.s.borrow();
            (s.wanted, s.loading > 0)
        };
        let media = self.controller.media();
        let tracks = self.controller.tracks();
        let of = |kind: TrackKind| -> Vec<RemoteTrack> {
            tracks
                .iter()
                .filter(|t| t.kind == kind)
                .map(|t| RemoteTrack {
                    id: t.id,
                    label: i18n::track_label(t.title.as_deref(), t.lang.as_deref(), t.id),
                })
                .collect()
        };
        RemoteInput {
            title: media
                .as_ref()
                .map(crate::window::media_title)
                .unwrap_or_default(),
            has_media: wanted && media.is_some(),
            loading,
            profile: self.profile(),
            playback: self.controller.state(),
            tv: self.cast_bar_overrides().map(|tv| TvView {
                position: tv.position,
                duration: tv.duration,
                paused: tv.paused,
                volume: tv.volume,
                muted: tv.muted,
            }),
            casting: self.cast_active(),
            passthrough: self.passthrough_active(),
            fullscreen: self.window.is_fullscreen(),
            can_previous: self.can_step_file(false),
            can_next: self.can_step_file(true),
            audio: of(TrackKind::Audio),
            subtitles: of(TrackKind::Subtitle),
            skip: self.series.borrow().session.skip_shown(),
            dialog_open: self.dialog_blocks_keys(),
        }
    }

    // ------------------------------------------------------------------ commands

    /// Runs what the phones sent, on the main thread, through the paths of the keyboard and the
    /// bar. The core decides which commands may act now (see `RemoteInput::allow`).
    fn run_phone_commands(self: &Rc<Self>) {
        let commands = match &self.remote.borrow().control {
            Some(control) => control.take_commands(),
            None => return,
        };
        for command in commands {
            // The phone saw the file of the last state it was sent: a command made for an earlier
            // load never acts on the next one.
            let current = self.controller.media().map(|m| m.loaded_at);
            let file_is_current = self.remote.borrow().file.is_current(current);
            if let Some(command) = self.remote_input().allow(command, file_is_current) {
                self.run_phone_command(command);
            }
        }
    }

    fn run_phone_command(self: &Rc<Self>, command: RemoteCommand) {
        match command {
            RemoteCommand::PlayPause => self.execute(Command::TogglePause),
            RemoteCommand::SeekRelative(secs) => self.execute(Command::SeekSecs(secs)),
            RemoteCommand::SeekTo(secs) => self.phone_seek_to(secs),
            RemoteCommand::Volume(v) => self.set_volume_by_key(v, true, self.cast_active()),
            RemoteCommand::Mute => self.execute(Command::ToggleMute),
            RemoteCommand::Previous => self.execute(Command::PreviousFile),
            RemoteCommand::Next => self.execute(Command::NextFile),
            RemoteCommand::CycleAudio => self.execute(Command::CycleAudio),
            RemoteCommand::CycleSubtitle => self.execute(Command::CycleSubtitles),
            RemoteCommand::Audio(id) => {
                self.pick_audio(id);
            }
            RemoteCommand::Subtitle(id) => {
                self.pick_subtitle(id);
            }
            RemoteCommand::Speed(v) => self.set_speed(v),
            RemoteCommand::Fullscreen => self.execute(Command::ToggleFullscreen),
            RemoteCommand::Skip => self.execute(Command::SkipIntro),
        }
        self.sync_bar();
    }

    /// The seek bar's way to an exact moment: the TV's while casting.
    fn phone_seek_to(self: &Rc<Self>, target: f64) {
        if self.cast_active() {
            self.cast_seek_to(target);
        } else {
            self.controller.seek_exact(target);
            self.s.borrow_mut().seek_shown = Some((target, Instant::now()));
        }
    }

    // ------------------------------------------------------------------ panel

    fn phone_remote_rows(&self) -> Vec<crate::panels::settings::Row> {
        let r = self.remote.borrow();
        let Some(control) = &r.control else {
            return Vec::new();
        };
        let clients: Vec<String> = r.clients.iter().map(ToString::to_string).collect();
        remote_rows(&control.address(), control.code(), &clients, &text_of)
    }

    fn show_phone_remote_panel(self: &Rc<Self>) {
        let rows = self.phone_remote_rows();
        let qr = self.remote.borrow().image.clone();
        self.show_panel(|height| {
            let mut panel = rows_panel(PanelKind::Remote, rows, height, &self.layer);
            panel.remote_qr = qr;
            Panel::Settings(panel)
        });
    }

    /// The list of connected phones changed: the open panel shows it.
    fn refresh_phone_remote_panel(self: &Rc<Self>) {
        if !self.phone_remote_panel_showing() {
            return;
        }
        let rows = self.phone_remote_rows();
        let changed = self.layer.with(|m| match &mut m.panel {
            Some(Panel::Settings(s)) if s.kind == PanelKind::Remote && s.rows() != rows => {
                s.set_rows(rows);
                true
            }
            _ => false,
        });
        if changed {
            self.layer.queue_draw();
        }
    }

    pub(crate) fn phone_remote_panel_showing(&self) -> bool {
        self.panel_open()
            && self.layer.read(
                |m| matches!(&m.panel, Some(Panel::Settings(s)) if s.kind == PanelKind::Remote),
            )
    }

    /// The button that copies the pairing link.
    pub(crate) fn copy_phone_remote(self: &Rc<Self>) {
        let Some(address) = self.remote.borrow().control.as_ref().map(|c| c.address()) else {
            return;
        };
        self.window.clipboard().set_text(&address);
        self.osd(|| i18n::text(Key::RemoteCopied).to_owned(), theme::OSD_HOLD);
    }

    /// The button that turns the remote off: the session ends and so does the panel.
    pub(crate) fn turn_off_phone_remote(self: &Rc<Self>) {
        self.stop_phone_remote();
        self.close_panel();
    }
}
