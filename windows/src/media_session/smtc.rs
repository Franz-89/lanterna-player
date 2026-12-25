//! System Media Transport Controls: hardware media keys, the "now playing" flyout and the lock
//! screen. The system calls back on a thread-pool thread, so button presses are only posted to the
//! UI thread as a window message.

use std::cell::RefCell;
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use lanterna_core::media::now_playing::Status;
use lanterna_core::media::profile::SessionKind;
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs,
    SystemMediaTransportControls, SystemMediaTransportControlsButton,
    SystemMediaTransportControlsButtonPressedEventArgs,
    SystemMediaTransportControlsTimelineProperties,
};
use windows::Storage::{StorageFile, Streams::RandomAccessStreamReference};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::HSTRING;

/// Posted to the main window when a media key or the flyout asks for something.
pub const WM_SMTC: u32 = WM_APP + 5;
pub const WM_SMTC_THUMBNAIL: u32 = WM_APP + 7;

/// `wParam` of [`WM_SMTC`] for a seek request; the position (milliseconds) is in [`SEEK_MS`].
const KEY_SEEK: usize = 100;
static SEEK_MS: AtomicI64 = AtomicI64::new(0);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MediaKey {
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    /// Absolute position in seconds.
    Seek(f64),
}

/// Decodes the `wParam` of a [`WM_SMTC`] message.
pub fn key_of(wparam: WPARAM) -> Option<MediaKey> {
    match wparam.0 {
        0 => Some(MediaKey::Play),
        1 => Some(MediaKey::Pause),
        2 => Some(MediaKey::Stop),
        6 => Some(MediaKey::Next),
        7 => Some(MediaKey::Previous),
        KEY_SEEK => Some(MediaKey::Seek(
            SEEK_MS.load(Ordering::Relaxed) as f64 / 1000.0,
        )),
        _ => None,
    }
}

type ThumbnailSlot = Arc<Mutex<Option<RandomAccessStreamReference>>>;

pub struct Smtc {
    hwnd: HWND,
    controls: SystemMediaTransportControls,
    buttons: Option<(bool, bool)>,
    can_play: Option<bool>,
    rate: Option<f64>,
    status: Option<Status>,
    button_token: i64,
    seek_token: i64,
    thumbnail: RefCell<Option<ThumbnailSlot>>,
}

fn ticks(secs: f64) -> TimeSpan {
    TimeSpan::from_ticks((secs.max(0.0) * 10_000_000.0) as i64)
}

impl Drop for Smtc {
    fn drop(&mut self) {
        // Stop the callbacks (they post to a window that is going away) and leave the flyout.
        let _ = self.controls.RemoveButtonPressed(self.button_token);
        let _ = self
            .controls
            .RemovePlaybackPositionChangeRequested(self.seek_token);
        let _ = self.controls.SetIsEnabled(false);
    }
}

impl Smtc {
    /// Registers the window with the system's media controls. Must run on the UI thread.
    pub fn new(hwnd: HWND) -> windows::core::Result<Smtc> {
        let interop = windows::core::factory::<
            SystemMediaTransportControls,
            ISystemMediaTransportControlsInterop,
        >()?;
        // SAFETY: `hwnd` is our live top-level window.
        let controls: SystemMediaTransportControls = unsafe { interop.GetForWindow(hwnd)? };
        controls.SetIsEnabled(true)?;
        controls.SetIsPlayEnabled(true)?;
        controls.SetIsPauseEnabled(true)?;
        controls.SetIsStopEnabled(false)?;
        controls.SetIsNextEnabled(false)?;
        controls.SetIsPreviousEnabled(false)?;
        let raw = hwnd.0 as isize;
        let post = move |key: usize| {
            // SAFETY: posting to a window handle; a destroyed window only makes the call fail.
            unsafe {
                let _ = PostMessageW(Some(HWND(raw as *mut _)), WM_SMTC, WPARAM(key), LPARAM(0));
            }
        };
        let button_token = controls.ButtonPressed(&TypedEventHandler::<
            SystemMediaTransportControls,
            SystemMediaTransportControlsButtonPressedEventArgs,
        >::new(move |_, args| {
            if let Some(args) = args.as_ref() {
                let b = args.Button()?;
                if b == SystemMediaTransportControlsButton::Play
                    || b == SystemMediaTransportControlsButton::Pause
                    || b == SystemMediaTransportControlsButton::Stop
                    || b == SystemMediaTransportControlsButton::Next
                    || b == SystemMediaTransportControlsButton::Previous
                {
                    post(b.0 as usize);
                }
            }
            Ok(())
        }))?;
        let post_seek = post;
        let seek_token =
            controls.PlaybackPositionChangeRequested(&TypedEventHandler::<
                SystemMediaTransportControls,
                PlaybackPositionChangeRequestedEventArgs,
            >::new(move |_, args| {
                if let Some(args) = args.as_ref() {
                    SEEK_MS.store(
                        args.RequestedPlaybackPosition()?.whole_millis(),
                        Ordering::Relaxed,
                    );
                    post_seek(KEY_SEEK);
                }
                Ok(())
            }))?;
        Ok(Smtc {
            hwnd,
            controls,
            buttons: None,
            can_play: None,
            rate: None,
            status: None,
            button_token,
            seek_token,
            thumbnail: RefCell::new(None),
        })
    }

    /// Metadata shown in the flyout.
    pub fn set_metadata(
        &self,
        session: SessionKind,
        title: &str,
        artist: Option<&str>,
        album: Option<&str>,
    ) {
        let result = (|| {
            let updater = self.controls.DisplayUpdater()?;
            match session {
                SessionKind::Video => {
                    updater.SetType(MediaPlaybackType::Video)?;
                    updater.VideoProperties()?.SetTitle(&HSTRING::from(title))?;
                }
                SessionKind::Music => {
                    updater.SetType(MediaPlaybackType::Music)?;
                    let music = updater.MusicProperties()?;
                    music.SetTitle(&HSTRING::from(title))?;
                    music.SetArtist(&HSTRING::from(artist.unwrap_or_default()))?;
                    music.SetAlbumTitle(&HSTRING::from(album.unwrap_or_default()))?;
                }
                SessionKind::Picture => {
                    updater.SetType(MediaPlaybackType::Image)?;
                    updater.ImageProperties()?.SetTitle(&HSTRING::from(title))?;
                }
            }
            updater.Update()
        })();
        if let Err(e) = result {
            log::debug!("cannot update the now-playing metadata: {e}");
        }
    }

    pub fn set_thumbnail(&self, path: Option<&Path>) {
        // Every request owns its result slot. Once replaced, a late completion can only
        // write to its old slot, which the UI can no longer read.
        let previous = self.thumbnail.borrow_mut().take();
        let Some(path) = path else {
            if previous.is_some() {
                self.apply_thumbnail(None);
            }
            return;
        };
        let slot: ThumbnailSlot = Arc::default();
        let result = Arc::clone(&slot);
        let raw = self.hwnd.0 as isize;
        let started =
            StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str())).and_then(|op| {
                op.when(move |file| {
                    match file.and_then(|file| RandomAccessStreamReference::CreateFromFile(&file)) {
                        Ok(thumbnail) => {
                            *result.lock().unwrap_or_else(|e| e.into_inner()) = Some(thumbnail);
                            // SAFETY: posting to a window handle; a destroyed window only makes the call fail.
                            unsafe {
                                let _ = PostMessageW(
                                    Some(HWND(raw as *mut _)),
                                    WM_SMTC_THUMBNAIL,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                        }
                        Err(e) => log::debug!("cannot open the now-playing cover: {e}"),
                    }
                })
            });
        match started {
            Ok(()) => *self.thumbnail.borrow_mut() = Some(slot),
            Err(e) => log::debug!("cannot request the now-playing cover: {e}"),
        }
    }

    pub fn on_thumbnail_ready(&self) {
        let thumbnail = self
            .thumbnail
            .borrow()
            .as_ref()
            .and_then(|s| s.lock().unwrap_or_else(|e| e.into_inner()).take());
        if let Some(thumbnail) = thumbnail {
            self.apply_thumbnail(Some(&thumbnail));
        }
    }

    fn apply_thumbnail(&self, thumbnail: Option<&RandomAccessStreamReference>) {
        if let Err(e) = self.controls.DisplayUpdater().and_then(|updater| {
            updater.SetThumbnail(thumbnail)?;
            updater.Update()
        }) {
            log::debug!("cannot update the now-playing cover: {e}");
        }
    }

    pub fn set_status(&mut self, status: Status) {
        if self.status == Some(status) {
            return;
        }
        self.status = Some(status);
        let value = match status {
            Status::Playing => MediaPlaybackStatus::Playing,
            Status::Paused => MediaPlaybackStatus::Paused,
            Status::Stopped => MediaPlaybackStatus::Stopped,
        };
        if let Err(e) = self.controls.SetPlaybackStatus(value) {
            log::debug!("cannot update the playback status: {e}");
        }
    }

    /// Play and Pause are enabled only for a file that can play (a picture cannot).
    pub fn set_can_play(&mut self, can_play: bool) {
        if self.can_play == Some(can_play) {
            return;
        }
        self.can_play = Some(can_play);
        let result = self
            .controls
            .SetIsPlayEnabled(can_play)
            .and_then(|()| self.controls.SetIsPauseEnabled(can_play));
        if let Err(e) = result {
            log::debug!("cannot update the play and pause buttons: {e}");
        }
    }

    /// The playback speed, so the flyout extrapolates the position at the right pace.
    pub fn set_rate(&mut self, rate: f64) {
        if self.rate == Some(rate) {
            return;
        }
        self.rate = Some(rate);
        if let Err(e) = self.controls.SetPlaybackRate(rate) {
            log::debug!("cannot update the playback rate: {e}");
        }
    }

    pub fn set_neighbours(&mut self, previous: bool, next: bool) {
        if self.buttons == Some((previous, next)) {
            return;
        }
        self.buttons = Some((previous, next));
        let result = self
            .controls
            .SetIsPreviousEnabled(previous)
            .and_then(|()| self.controls.SetIsNextEnabled(next));
        if let Err(e) = result {
            log::debug!("cannot update the media buttons: {e}");
        }
    }

    /// Position and length of the media, in seconds. The system extrapolates between updates.
    pub fn set_timeline(&self, position: f64, duration: f64) {
        let result = (|| {
            let t = SystemMediaTransportControlsTimelineProperties::new()?;
            t.SetStartTime(ticks(0.0))?;
            t.SetMinSeekTime(ticks(0.0))?;
            t.SetEndTime(ticks(duration))?;
            t.SetMaxSeekTime(ticks(duration))?;
            t.SetPosition(ticks(position.min(duration.max(0.0))))?;
            self.controls.UpdateTimelineProperties(&t)
        })();
        if let Err(e) = result {
            log::debug!("cannot update the timeline: {e}");
        }
    }
}

#[cfg(test)]
mod tests;
