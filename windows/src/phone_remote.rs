//! Windows consent, panel and playback integration for the shared phone remote.

pub(crate) mod panel;

use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use lanterna_core::cast::http::LanHttp;
use lanterna_core::cast::http::remote::{
    FileWatch, RemoteCommand, RemoteControl, RemoteInput, RemoteNetwork, RemotePage, RemoteTrack,
    TvView, qr,
};
use lanterna_core::media::profile::Renderer;
use lanterna_core::{MediaProfile, SeekPrecision, TrackKind};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use crate::app::{App, TIMER_REMOTE};
use crate::cast::{Failure, LanUse, adapters, firewall_access};
use crate::controls::osd::Osd;
use crate::input::{Command, text_of};
use crate::menus::menu::Action;
use crate::strings::{self, Key};
use crate::video::engine::CoreEvent;
use lanterna_core::cast::machine::Phase;

#[derive(Default)]
pub(crate) struct PhoneRemote {
    pub lan: Arc<LanHttp>,
    pub panel_open: bool,
    pub control: Option<RemoteControl>,
    pending: Option<Arc<AtomicBool>>,
    clients: Vec<IpAddr>,
    image: Option<Box<qr::Matrix>>,
    /// The file the phones were shown, and the number their thumbnail goes by.
    file: FileWatch<Instant>,
    thumbnail_requested: bool,
}

impl App {
    pub(crate) fn open_phone_remote(&mut self) {
        if self.shutting_down || self.win.is_pip() || self.ui.is_none() {
            return;
        }
        if self.remote.control.is_some() {
            self.show_phone_remote_panel();
            return;
        }
        if self.remote.pending.is_some() {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.remote.pending = Some(Arc::clone(&cancel));
        let events = Arc::clone(&self.events);
        let owner = self.hwnd.0 as isize;
        let spawned = std::thread::Builder::new()
            .name("lanterna-phone-access".into())
            .spawn(move || {
                let result = (|| {
                    let exe = std::env::current_exe().map_err(|_| Failure::Other)?;
                    let adapters = adapters::local_adapters();
                    let network = RemoteNetwork::pick(adapters::usable_subnets(&adapters));
                    firewall_access(
                        owner,
                        &exe,
                        Some(network.address().into()),
                        &cancel,
                        LanUse::Phone,
                    )?;
                    Ok(network)
                })();
                events.push(CoreEvent::RemoteReady(cancel, result));
            });
        if let Err(e) = spawned {
            log::warn!("cannot start phone remote preflight: {e}");
            self.remote.pending = None;
            self.osd(Osd::error(Key::RemoteFailed));
        }
    }

    pub(crate) fn on_phone_remote_ready(
        &mut self,
        cancel: &Arc<AtomicBool>,
        result: Result<RemoteNetwork, Failure>,
    ) {
        if !self
            .remote
            .pending
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, cancel))
        {
            return;
        }
        self.remote.pending = None;
        if self.shutting_down || self.win.is_pip() || self.ui.is_none() {
            return;
        }
        let network = match result {
            Ok(network) => network,
            Err(Failure::NotStarted) => return,
            Err(Failure::FirewallError) => return self.osd(Osd::error(Key::CastFirewallFailed)),
            Err(_) => return self.osd(Osd::error(Key::RemoteFailed)),
        };
        let events = Arc::clone(&self.events);
        match RemoteControl::start(
            Arc::clone(&self.remote.lan),
            network,
            RemotePage::new(strings::language().code(), &text_of),
            move || {
                events.push(CoreEvent::RemoteCommands);
            },
        ) {
            Ok(control) => {
                self.remote.image = qr::encode(&control.address()).map(Box::new);
                self.remote.control = Some(control);
            }
            Err(e) => {
                log::warn!("phone remote could not start: {e}");
                return self.osd(Osd::error(Key::RemoteFailed));
            }
        }
        // SAFETY: timer for this live main window, removed when the session stops.
        if unsafe { SetTimer(Some(self.hwnd), TIMER_REMOTE, 100, None) } == 0 {
            self.stop_phone_remote();
            return self.osd(Osd::error(Key::RemoteFailed));
        }
        self.poll_phone_remote();
        self.show_phone_remote_panel();
    }

    pub(crate) fn stop_phone_remote(&mut self) {
        if let Some(pending) = self.remote.pending.take() {
            pending.store(true, Ordering::SeqCst);
        }
        if self.remote.control.take().is_some() {
            // SAFETY: stops the timer installed on this window by the remote.
            let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_REMOTE) };
        }
        self.remote.clients.clear();
        self.remote.image = None;
        self.remote.file.forget();
        self.remote.thumbnail_requested = false;
    }

    pub(crate) fn poll_phone_remote(&mut self) {
        let Some(control) = &self.remote.control else {
            return;
        };
        let media = self
            .info
            .as_ref()
            .filter(|_| self.has_media && !self.loading && !self.stepping);
        if self.remote.file.observe(media.map(|i| i.loaded_at)) {
            self.remote.thumbnail_requested = false;
        }
        let revision = self.remote.file.revision();
        let clients = control.clients();
        let mut thumbnail = None;
        if !clients.is_empty()
            && !self.remote.thumbnail_requested
            && self.media_preview_allowed()
            && let Some(info) = media
        {
            // A frame of a video, the one still of a 3D model (duration 0), or the cover (audio): pictures show none.
            let profile = MediaProfile::for_info(info);
            let secs = (profile.seek_preview || profile.renderer == Renderer::Model)
                .then(|| (info.duration * 0.1).max(0.0));
            thumbnail = Some((
                PathBuf::from(&info.path),
                secs,
                control.thumbnail_target(revision),
            ));
            self.remote.thumbnail_requested = true;
        }
        control.publish(self.remote_input().state(), revision);
        if let Some((path, secs, target)) = thumbnail {
            self.thumb_worker().request_remote(path, secs, target);
        }
        if self.remote.clients != clients {
            self.remote.clients = clients;
            self.refresh_phone_remote_panel();
            self.flush();
        }
    }

    /// What the core needs of the player to build the phone's state and to judge its commands. The
    /// Windows dialogs are not a reason to hold phone commands back (see the parity matrix).
    fn remote_input(&self) -> RemoteInput {
        let tracks = |kind| {
            self.track_items(kind)
                .into_iter()
                .map(|track| RemoteTrack {
                    id: track.id,
                    label: track.label,
                })
                .collect()
        };
        RemoteInput {
            title: self.title.clone(),
            has_media: self.has_media && self.info.is_some(),
            loading: self.loading || self.stepping,
            profile: self.profile,
            playback: self.st.clone(),
            tv: self.cast.mode.view().map(|v| TvView {
                position: v.position,
                duration: v.duration,
                paused: v.phase == Phase::Paused,
                volume: v.volume,
                muted: v.muted,
            }),
            casting: self.cast_active(),
            passthrough: self.passthrough_active(),
            fullscreen: self.win.fullscreen,
            can_previous: self.can_step_file(false),
            can_next: self.can_step_file(true),
            audio: tracks(TrackKind::Audio),
            subtitles: tracks(TrackKind::Subtitle),
            skip: self.series.session.skip_shown(),
            dialog_open: false,
        }
    }

    pub(crate) fn on_phone_remote_commands(&mut self) {
        let Some(control) = &self.remote.control else {
            return;
        };
        for command in control.take_commands() {
            // The phone saw the file of the last state it was sent: a command made for an earlier
            // load never acts on the next one.
            let current = self.info.as_ref().map(|i| i.loaded_at);
            let Some(command) = self
                .remote_input()
                .allow(command, self.remote.file.is_current(current))
            else {
                continue;
            };
            match command {
                RemoteCommand::PlayPause => self.execute(Command::TogglePause),
                RemoteCommand::SeekRelative(v) => self.execute(Command::SeekSecs(v)),
                RemoteCommand::SeekTo(v) => {
                    self.seek_to(v, SeekPrecision::Exact);
                }
                RemoteCommand::Volume(v) => self.set_volume(v, true),
                RemoteCommand::Mute => self.execute(Command::ToggleMute),
                RemoteCommand::Previous => self.execute(Command::PreviousFile),
                RemoteCommand::Next => self.execute(Command::NextFile),
                RemoteCommand::CycleAudio => self.execute(Command::CycleAudio),
                RemoteCommand::CycleSubtitle => self.execute(Command::CycleSubtitles),
                RemoteCommand::Audio(id) => self.on_menu_action(Action::Audio(id)),
                RemoteCommand::Subtitle(id) => self.on_menu_action(Action::Subtitle(id)),
                RemoteCommand::Speed(v) => self.set_speed(v),
                RemoteCommand::Fullscreen => self.execute(Command::ToggleFullscreen),
                RemoteCommand::Skip => self.execute(Command::SkipIntro),
            }
        }
        self.poll_phone_remote();
    }
}
