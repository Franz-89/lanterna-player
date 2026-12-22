//! Windows consent, panel and playback integration for the shared phone remote.

mod page;
pub(crate) mod panel;

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use lanterna_core::cast::http::LanHttp;
use lanterna_core::cast::http::remote::{
    RemoteCommand, RemoteControl, RemoteNetwork, RemoteSkip, RemoteState, RemoteTrack, qr,
};
use lanterna_core::media::chapters::ChapterKind;
use lanterna_core::media::profile::Renderer;
use lanterna_core::{MediaProfile, SeekPrecision, TrackKind};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use crate::app::{App, TIMER_REMOTE};
use crate::cast::{Failure, LanUse, adapters, firewall_access};
use crate::controls::osd::Osd;
use crate::input::Command;
use crate::menus::menu::Action;
use crate::series::SkipShown;
use crate::strings::Key;
use crate::video::engine::CoreEvent;

#[derive(Default)]
pub(crate) struct PhoneRemote {
    pub lan: Arc<LanHttp>,
    pub panel_open: bool,
    pub control: Option<RemoteControl>,
    pending: Option<Arc<AtomicBool>>,
    clients: Vec<IpAddr>,
    image: Option<Box<qr::Matrix>>,
    media: Option<Instant>,
    revision: u64,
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
                    let (address, network) = adapters::usable_subnets(&adapters)
                        .find_map(|(address, prefix)| {
                            RemoteNetwork::new(address, prefix).map(|network| (address, network))
                        })
                        .unwrap_or_else(|| {
                            (
                                Ipv4Addr::LOCALHOST,
                                RemoteNetwork::new(Ipv4Addr::LOCALHOST, 8).unwrap(),
                            )
                        });
                    firewall_access(owner, &exe, Some(address.into()), &cancel, LanUse::Phone)?;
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
            page::build(),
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
        self.remote.media = None;
        self.remote.thumbnail_requested = false;
    }

    pub(crate) fn poll_phone_remote(&mut self) {
        let Some(control) = &self.remote.control else {
            return;
        };
        let media = self
            .info
            .as_ref()
            .filter(|_| self.has_media && !self.loading);
        let identity = media.map(|i| i.loaded_at);
        if identity != self.remote.media {
            self.remote.media = identity;
            self.remote.revision = self.remote.revision.wrapping_add(1);
            self.remote.thumbnail_requested = false;
        }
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
                control.thumbnail_target(self.remote.revision),
            ));
            self.remote.thumbnail_requested = true;
        }
        control.publish(self.phone_playback(media.is_some()), self.remote.revision);
        if let Some((path, secs, target)) = thumbnail {
            self.thumb_worker().request_remote(path, secs, target);
        }
        if self.remote.clients != clients {
            self.remote.clients = clients;
            self.refresh_phone_remote_panel();
            self.flush();
        }
    }

    fn phone_playback(&self, media: bool) -> RemoteState {
        let view = self.playback_view();
        let tracks = |kind| {
            self.track_items(kind)
                .into_iter()
                .map(|track| RemoteTrack {
                    id: track.id,
                    label: track.label,
                })
                .collect()
        };
        let mut state = RemoteState::from_playback(&self.st);
        state.media = media;
        state.title = if media {
            self.title.clone()
        } else {
            String::new()
        };
        state.position = if self.profile.timeline {
            view.position
        } else {
            0.0
        };
        state.duration = if self.profile.timeline {
            view.duration
        } else {
            0.0
        };
        state.can_seek = media && self.profile.timeline && state.duration > 0.0;
        state.paused = if self.profile.play_pause {
            view.paused
        } else {
            true
        };
        state.volume = view.volume;
        state.muted = view.muted;
        state.volume_enabled = self.profile.volume && !self.passthrough_active();
        state.volume_max = if self.cast_active() {
            100.0
        } else {
            lanterna_core::VOLUME_MAX
        };
        state.speed_enabled = self.profile.speed && !self.cast_active();
        state.fullscreen = self.win.fullscreen;
        state.can_fullscreen = media && self.profile.full_screen;
        state.previous = self.can_step_file(false);
        state.next = self.can_step_file(true);
        if media {
            state.audio = tracks(TrackKind::Audio);
            state.subtitles = tracks(TrackKind::Subtitle);
            state.skip = self.phone_skip();
        }
        state
    }

    fn phone_skip(&self) -> Option<RemoteSkip> {
        Some(match self.series.skip_shown {
            SkipShown::Hidden => return None,
            SkipShown::Undo(_) => RemoteSkip::Undo,
            SkipShown::Offer(ChapterKind::Intro) => RemoteSkip::Intro,
            SkipShown::Offer(ChapterKind::Recap) => RemoteSkip::Recap,
            SkipShown::Offer(ChapterKind::Credits) => RemoteSkip::Credits,
            SkipShown::Offer(ChapterKind::Preview) => RemoteSkip::Preview,
        })
    }

    pub(crate) fn on_phone_remote_commands(&mut self) {
        let Some(control) = &self.remote.control else {
            return;
        };
        for command in control.take_commands() {
            if self.loading || !self.has_media {
                continue;
            }
            // The phone saw the file of the last state it was sent: a command made for an earlier
            // load never acts on the next one.
            let current = self.info.as_ref().map(|i| i.loaded_at);
            if !command_is_for_current_file(self.remote.media, current) {
                continue;
            }
            match command {
                RemoteCommand::PlayPause => self.execute(Command::TogglePause),
                RemoteCommand::SeekRelative(v) => self.execute(Command::SeekSecs(v)),
                RemoteCommand::SeekTo(v) if self.profile.timeline => {
                    self.seek_to(v, SeekPrecision::Exact);
                }
                RemoteCommand::Volume(v) if self.profile.volume => self.set_volume(v, true),
                RemoteCommand::Mute => self.execute(Command::ToggleMute),
                RemoteCommand::Previous => self.execute(Command::PreviousFile),
                RemoteCommand::Next => self.execute(Command::NextFile),
                RemoteCommand::CycleAudio => self.execute(Command::CycleAudio),
                RemoteCommand::CycleSubtitle => self.execute(Command::CycleSubtitles),
                RemoteCommand::Audio(id) if self.profile.volume => {
                    self.on_menu_action(Action::Audio(id))
                }
                RemoteCommand::Subtitle(id) if self.profile.subtitles => {
                    self.on_menu_action(Action::Subtitle(id))
                }
                RemoteCommand::Speed(v) if self.profile.speed && !self.cast_active() => {
                    self.set_speed(v)
                }
                RemoteCommand::Fullscreen if self.profile.full_screen => {
                    self.execute(Command::ToggleFullscreen)
                }
                RemoteCommand::Skip if self.phone_skip().is_some() => {
                    self.execute(Command::SkipIntro)
                }
                RemoteCommand::SeekTo(_)
                | RemoteCommand::Volume(_)
                | RemoteCommand::Audio(_)
                | RemoteCommand::Subtitle(_)
                | RemoteCommand::Speed(_)
                | RemoteCommand::Fullscreen
                | RemoteCommand::Skip => {}
            }
        }
        self.poll_phone_remote();
    }
}

/// A phone command acts only when the phone saw the file that is loaded now: `shown` is the load of
/// the last state published to it, `current` the load now.
fn command_is_for_current_file(shown: Option<Instant>, current: Option<Instant>) -> bool {
    shown.is_some() && shown == current
}

#[cfg(test)]
mod command_tests {
    use super::*;

    #[test]
    fn a_command_for_an_earlier_file_is_dropped() {
        let first = Instant::now();
        let second = first + std::time::Duration::from_secs(1);
        assert!(command_is_for_current_file(Some(first), Some(first)));
        assert!(!command_is_for_current_file(Some(first), Some(second)));
        assert!(!command_is_for_current_file(None, Some(second)));
        assert!(!command_is_for_current_file(None, None));
    }
}
