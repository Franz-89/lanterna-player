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

mod page;
pub(crate) mod panel;

use std::cell::RefCell;
use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::glib;
use lanterna_core::cast::http::LanHttp;
use lanterna_core::cast::http::remote::{
    RemoteCommand, RemoteControl, RemoteNetwork, RemoteSkip, RemoteState, RemoteTrack, qr,
};
use lanterna_core::media::chapters::ChapterKind;
use lanterna_core::media::profile::Renderer;
use lanterna_core::{MediaInfo, MediaProfile, TrackKind};

use crate::app::state::Inner;
use crate::cast::{local_interfaces, usable_subnets};
use crate::controls::thumb::ThumbWorker;
use crate::i18n::{self, Key};
use crate::input::Command;
use crate::panels::panel::Panel;
use crate::panels::settings::{PanelKind, SettingsPanel};
use crate::series::SkipShown;
use crate::theme;

/// How often the state goes to the phones while at least one is connected.
const TICK: Duration = Duration::from_millis(100);

/// What the session keeps in the application.
pub(crate) struct Remote {
    /// The listener the phones and a TV share (see `cast::CastJob`).
    pub(crate) lan: Arc<LanHttp>,
    control: Option<RemoteControl>,
    /// The phones that were connected at the last look.
    clients: Vec<IpAddr>,
    image: Option<Box<qr::Matrix>>,
    /// The load the state describes, to tell another file from the same one.
    media: Option<Instant>,
    /// Counts the files shown to the phones: their thumbnail belongs to one of them.
    revision: u64,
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
            media: None,
            revision: 0,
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

/// The subnet the phones are offered: the first private one of a usable interface that the core
/// accepts, or this computer alone (127.0.0.1) when there is none.
fn pick_subnet(subnets: &[(Ipv4Addr, u8)]) -> (Ipv4Addr, u8) {
    subnets
        .iter()
        .copied()
        .find(|&(address, prefix)| RemoteNetwork::new(address, prefix).is_some())
        .unwrap_or((Ipv4Addr::LOCALHOST, 8))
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
        if crate::pip::is_pip() || self.cast.borrow().closed {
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
                    if !accepted || crate::pip::is_pip() || i.cast.borrow().closed {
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
        let (address, prefix) = pick_subnet(&usable_subnets(&local_interfaces()));
        let Some(network) = RemoteNetwork::new(address, prefix) else {
            return false;
        };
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
        let control = match RemoteControl::start(lan, network, page::build(), wake.clone()) {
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
            r.media = None;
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
        let ready = {
            let s = self.s.borrow();
            s.wanted && s.loading == 0
        };
        let media = ready.then(|| self.controller.media()).flatten();
        let state = self.phone_state(media.as_ref());
        let identity = media.as_ref().map(|m| m.loaded_at);
        let preview = self.media_preview_allowed();
        let (clients, thumbnail, new_file, who_changed) = {
            let mut r = self.remote.borrow_mut();
            let Some(control) = r.control.as_ref() else {
                return;
            };
            let clients = control.clients();
            let new_file = identity != r.media;
            let revision = if new_file {
                r.revision.wrapping_add(1)
            } else {
                r.revision
            };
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
            control.publish(state, revision);
            r.media = identity;
            r.revision = revision;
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

    /// The state of the player as the phone page draws it. The TV's while casting.
    fn phone_state(&self, media: Option<&MediaInfo>) -> RemoteState {
        let st = self.controller.state();
        let tv = self.cast_bar_overrides();
        let casting = tv.is_some();
        let mut state = RemoteState::from_playback(&st);
        let shown = media.is_some();
        state.media = shown;
        state.title = media.map(crate::window::media_title).unwrap_or_default();
        match &tv {
            Some(tv) => {
                state.position = tv.position;
                state.duration = tv.duration.unwrap_or(st.duration);
                state.paused = tv.paused;
                state.volume = tv.volume;
                state.muted = tv.muted;
            }
            None => {
                state.position = st.position;
                state.duration = st.duration;
                state.paused = st.paused;
                state.volume = st.volume;
                state.muted = st.muted;
            }
        }
        // A still picture has no time, no play or pause, no sound and no speed.
        let profile = self.profile();
        if !profile.play_pause {
            state.paused = true;
        }
        if !profile.timeline {
            state.position = 0.0;
            state.duration = 0.0;
        }
        state.can_seek = shown && profile.timeline && state.duration > 0.0;
        state.volume_enabled = profile.volume && !self.passthrough_active();
        state.volume_max = crate::a11y::volume_max(casting);
        state.speed_enabled = profile.speed && !casting;
        state.fullscreen = self.window.is_fullscreen();
        state.can_fullscreen = shown && profile.full_screen;
        state.previous = shown && self.can_step_file(false);
        state.next = shown && self.can_step_file(true);
        if shown {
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
            state.audio = of(TrackKind::Audio);
            state.subtitles = of(TrackKind::Subtitle);
            state.skip = self.phone_skip();
        }
        state
    }

    /// The skip button of the series as the phone shows it: nothing while a TV plays, as the
    /// button does nothing then.
    fn phone_skip(&self) -> Option<RemoteSkip> {
        if self.cast_active() {
            return None;
        }
        phone_skip_of(self.series.borrow().skip_shown)
    }

    // ------------------------------------------------------------------ commands

    /// Runs what the phones sent, on the main thread, through the paths of the keyboard and the
    /// bar. Nothing runs while a file loads or none is open: the phone decided for another one.
    fn run_phone_commands(self: &Rc<Self>) {
        let commands = match &self.remote.borrow().control {
            Some(control) => control.take_commands(),
            None => return,
        };
        for command in commands {
            let ready = {
                let s = self.s.borrow();
                s.wanted && s.loading == 0
            };
            if !ready {
                continue;
            }
            // The phone saw the file of the last state it was sent: a command made for an earlier
            // load never acts on the next one.
            let shown = self.remote.borrow().media;
            if self.controller.media().map(|m| m.loaded_at) != shown {
                continue;
            }
            // Behind a dialog only the transport and the sound act.
            if self.dialog_blocks_keys() && !works_behind_a_dialog(command) {
                continue;
            }
            self.run_phone_command(command);
        }
    }

    fn run_phone_command(self: &Rc<Self>, command: RemoteCommand) {
        let casting = self.cast_active();
        match command {
            RemoteCommand::PlayPause => self.execute(Command::TogglePause),
            RemoteCommand::SeekRelative(secs) => self.execute(Command::SeekSecs(secs)),
            RemoteCommand::SeekTo(secs) if self.profile().timeline => self.phone_seek_to(secs),
            RemoteCommand::Volume(v) if self.profile().volume => {
                let v = v.clamp(0.0, crate::a11y::volume_max(casting)).round();
                self.set_volume_by_key(v, true, casting);
            }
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
            RemoteCommand::Speed(v) if !casting && self.profile().speed => self.set_speed(v),
            RemoteCommand::Fullscreen if self.profile().full_screen => {
                self.execute(Command::ToggleFullscreen)
            }
            RemoteCommand::Skip if self.phone_skip().is_some() => self.execute(Command::SkipIntro),
            RemoteCommand::SeekTo(_)
            | RemoteCommand::Volume(_)
            | RemoteCommand::Speed(_)
            | RemoteCommand::Fullscreen
            | RemoteCommand::Skip => {}
        }
        self.sync_bar();
    }

    /// The seek bar's way to an exact moment: the TV's while casting, kept inside the file.
    fn phone_seek_to(self: &Rc<Self>, secs: f64) {
        let duration = self.view_duration();
        let target = if duration > 0.0 {
            secs.min(duration)
        } else {
            secs
        };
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
        panel::remote_rows(&control.address(), control.code(), &clients)
    }

    fn show_phone_remote_panel(self: &Rc<Self>) {
        let rows = self.phone_remote_rows();
        let qr = self.remote.borrow().image.clone();
        self.show_panel(|height| Panel::Settings(SettingsPanel::remote(rows, height, qr)));
    }

    /// The list of connected phones changed: the open panel shows it.
    fn refresh_phone_remote_panel(self: &Rc<Self>) {
        if !self.phone_remote_panel_showing() {
            return;
        }
        let rows = self.phone_remote_rows();
        let changed = self.layer.with(|m| match &mut m.panel {
            Some(Panel::Settings(s)) if s.kind == PanelKind::Remote && s.rows != rows => {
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

/// Commands that still act behind a dialog: the transport and the sound change nothing on screen
/// that the dialog is about. Everything else waits for the user.
fn works_behind_a_dialog(command: RemoteCommand) -> bool {
    matches!(
        command,
        RemoteCommand::PlayPause
            | RemoteCommand::SeekRelative(_)
            | RemoteCommand::SeekTo(_)
            | RemoteCommand::Volume(_)
            | RemoteCommand::Mute
    )
}

/// What the phone is offered for the skip button of the series.
fn phone_skip_of(shown: SkipShown) -> Option<RemoteSkip> {
    Some(match shown {
        SkipShown::Hidden => return None,
        SkipShown::Undo(_) => RemoteSkip::Undo,
        SkipShown::Offer(ChapterKind::Intro) => RemoteSkip::Intro,
        SkipShown::Offer(ChapterKind::Recap) => RemoteSkip::Recap,
        SkipShown::Offer(ChapterKind::Credits) => RemoteSkip::Credits,
        SkipShown::Offer(ChapterKind::Preview) => RemoteSkip::Preview,
    })
}

#[cfg(test)]
mod tests;
