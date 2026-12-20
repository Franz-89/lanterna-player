//! The next-episode card: its countdown and what its buttons and keys do.

use crate::app::App;
use crate::controls::osd::Osd;
use crate::controls::thumb::{Image, ThumbRequest};
use crate::panels::settings::preferences::AbLoop;
use crate::series::prompts::NextCard;
use crate::strings::{self, Key};
use lanterna_core::Repeat;
use lanterna_core::media::next_episode::{COUNTDOWN_MS, NextView};
use lanterna_core::media::sleep::SleepSetting;
use std::path::PathBuf;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};

impl App {
    pub(super) fn tick_next(&mut self, now: u64) {
        // Nothing follows a file that loops (repeat file, an A-B range) or that the sleep timer
        // stops at its end.
        let enabled = self.settings.auto_next_episode
            && self.series.sleep.setting() != SleepSetting::EndOfFile
            && self.repeat != Repeat::File
            && self.ab_loop == AbLoop::Off;
        self.series.next.set_enabled(enabled);
        let view = self
            .series
            .next
            .update(self.st.position, self.st.paused, now);
        match view {
            NextView::Hidden => self.show_next(None),
            NextView::Counting { remaining_ms } => self.show_next(Some(remaining_ms)),
            NextView::PlayNow => {
                log::info!("next episode: countdown ended, playing");
                self.show_next(None);
                self.step_file(true, true);
            }
        }
    }

    fn show_next(&mut self, remaining_ms: Option<u64>) {
        let Some(remaining) = remaining_ms else {
            if self.series.next_shown {
                self.series.next_shown = false;
                if let Some(ui) = self.ui.as_mut() {
                    ui.set_next_card(None);
                    self.needs_commit = true;
                }
            }
            return;
        };
        let episode = self.series.next_label.clone().unwrap_or_default();
        let title = strings::text_with(Key::NextEpisodeTitle, &[("episode", &episode)]);
        let detail = strings::text_with(
            Key::NextEpisodeIn,
            &[("seconds", &remaining.div_ceil(1000).to_string())],
        );
        let progress = 1.0 - remaining as f32 / COUNTDOWN_MS as f32;
        let appeared = !self.series.next_shown;
        self.series.next_shown = true;
        let thumb_slot = self.thumbs.as_ref().is_none_or(|w| !w.unavailable());
        if appeared {
            self.request_next_thumb();
            log::info!("next episode: card shown for {episode}");
            self.uia_announce(&format!("{title}. {detail}"));
        }
        if let Some(ui) = self.ui.as_mut() {
            ui.set_next_card(Some(NextCard::new(
                title,
                detail,
                progress,
                strings::text(Key::NextEpisodePlay),
                strings::text(Key::NextEpisodeCancel),
                thumb_slot,
            )));
            self.needs_commit = true;
        }
        if appeared {
            self.uia_sync_bar_events();
        }
    }

    /// Asks for a frame of the next episode, at 15 % of the length of this one (episodes of a
    /// series are about as long), for the card.
    fn request_next_thumb(&mut self) {
        let (Some(path), Some(duration)) = (
            self.series.next_path.clone(),
            self.info.as_ref().map(|i| i.duration),
        ) else {
            return;
        };
        if !(duration.is_finite() && duration > 0.0) || !self.media_preview_allowed() {
            return;
        }
        self.thumb_worker().request(ThumbRequest::Next {
            path,
            secs: duration * 0.15,
        });
    }

    /// The picture of the next episode is ready.
    pub(crate) fn on_next_thumb(&mut self, path: PathBuf, image: Image) {
        if !self.series.next_shown || self.series.next_path.as_ref() != Some(&path) {
            return;
        }
        self.with_ui(|ui| ui.set_next_thumb(&image));
        self.flush();
    }

    /// Enter plays the next episode now and Escape cancels it while the card is up (and no
    /// control has the keyboard focus). True when the key was used.
    pub(crate) fn next_card_key(&mut self, vk: u16) -> bool {
        if !self.series.next_shown || self.focus.is_some() || self.settings_open {
            return false;
        }
        // In full screen the first Esc leaves it (the card stays), a second one cancels the card.
        if vk == VK_ESCAPE.0 && self.win.fullscreen {
            return false;
        }
        if vk == VK_RETURN.0 {
            self.next_play_now();
            true
        } else if vk == VK_ESCAPE.0 {
            self.next_cancel();
            true
        } else {
            false
        }
    }

    pub(crate) fn next_play_now(&mut self) {
        if self.series.next.play_now() {
            log::info!("next episode: playing now");
            self.show_next(None);
            self.step_file(true, true);
        }
    }

    /// Cancel: the file plays to its end and playback stops there.
    pub(crate) fn next_cancel(&mut self) {
        log::info!("next episode: cancelled");
        self.series.next.cancel();
        self.show_next(None);
        self.osd(Osd::Text(Key::NextEpisodeCancelled));
    }

    /// A file reached its end: what the playlist should do.
    pub(crate) fn series_file_ended(&mut self) -> FileEnd {
        let is_last = self.is_last_file();
        if self.series.sleep.file_ended(is_last) {
            self.sleep_fire();
            return FileEnd::Stop;
        }
        if self.series.next.file_ended() {
            log::info!("next episode: file ended, playing next");
            self.show_next(None);
            self.step_file(true, true);
            return FileEnd::Advanced;
        }
        if self.series.sleep.plays_through() && !is_last {
            self.step_file(true, true);
            return FileEnd::Advanced;
        }
        if self.series.next.is_cancelled() {
            FileEnd::Stop
        } else {
            FileEnd::Continue
        }
    }
}

/// What the end of a file means for the playlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileEnd {
    /// The next file was started.
    Advanced,
    /// Playback stays at the end: the timer ran out or the next episode was cancelled.
    Stop,
    /// Nothing from this feature; the usual end-of-file rules apply.
    Continue,
}
