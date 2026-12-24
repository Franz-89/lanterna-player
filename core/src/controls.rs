//! Rules of the controls over the video that are the same on every platform: which controls the bar shows and
//! where ([`bar_layout`], [`BarSpace`]), which can be used and what they are called ([`BarFacts`]), the volume
//! slider ([`VolumeTrack`], [`VolumeOpening`]), the tooltip ([`TooltipContent`]), the buttons above the bar
//! ([`place_prompts`]), the messages ([`notice`]), and when all of them hide by themselves ([`ControlsState`]). Plain arithmetic: the apps
//! measure the texts, draw, animate and take the input.

use std::time::Duration;

use crate::media::profile::MediaProfile;

mod facts;
mod geometry;
mod layout;
pub mod notice;
mod place;
mod prompts;
mod text;
mod tooltip;
mod track;
mod volume;
mod widget;
mod working;

pub use facts::{BarFacts, text_ids};
pub use geometry::Rect;
pub use layout::{BarLayout, LayoutParams, bar_layout, nearest_usable, slider_hit_rect};
pub use place::BarSpace;
pub use prompts::{Placed, PromptText, place_prompts};
pub use text::{rough_time_width, time_width, widest_times};
pub use tooltip::{TooltipContent, TooltipLayout};
pub use track::{fraction_at, track_segments};
pub use volume::{VolumeOpening, VolumeStep, VolumeTrack};
pub use widget::{BarMode, WidgetId};
pub use working::Working;

/// The shortest wait before asking again.
const MINIMUM_WAIT: Duration = Duration::from_millis(30);

/// What decides whether the controls hide by themselves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlsState {
    pub visible: bool,
    pub has_media: bool,
    /// What the kind of the open file allows.
    pub profile: MediaProfile,
    pub paused: bool,
    pub ended: bool,
    /// A panel, a menu or a question is open.
    pub something_open: bool,
    /// The system says that a screen reader runs. Its user has no pointer to wake the controls with, and cannot
    /// find what is hidden.
    pub screen_reader: bool,
    /// The pointer or the keyboard is on the controls, or something is being dragged.
    pub in_use: bool,
    /// Since the last movement, key or click.
    pub idle: Duration,
}

/// What the controls do now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoHide {
    /// They stay, whatever the time: something else must change first.
    Stay,
    /// They stay as long as they are in use, or a screen reader runs. Nothing may tell when that ends: look again
    /// now and then.
    InUse,
    /// They stay for now: ask again after this long.
    After(Duration),
    Hide,
}

impl ControlsState {
    /// Whether the controls hide after `hide_after` without anything happening.
    pub fn auto_hide(&self, hide_after: Duration) -> AutoHide {
        let holds = !self.visible
            || !self.has_media
            || !self.profile.auto_hide
            || (self.profile.play_pause && self.paused)
            || self.ended
            || self.something_open;
        if holds {
            AutoHide::Stay
        } else if self.in_use || self.screen_reader {
            AutoHide::InUse
        } else if self.idle < hide_after {
            AutoHide::After((hide_after - self.idle).max(MINIMUM_WAIT))
        } else {
            AutoHide::Hide
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::formats::MediaKind;

    const AFTER: Duration = Duration::from_secs(2);

    fn playing() -> ControlsState {
        ControlsState {
            visible: true,
            has_media: true,
            profile: MediaProfile::for_kind(MediaKind::Video),
            paused: false,
            ended: false,
            something_open: false,
            screen_reader: false,
            in_use: false,
            idle: AFTER,
        }
    }

    #[test]
    fn the_controls_hide_after_a_while_without_use() {
        let mut s = playing();
        assert_eq!(s.auto_hide(AFTER), AutoHide::Hide);
        s.idle = Duration::from_millis(500);
        assert_eq!(
            s.auto_hide(AFTER),
            AutoHide::After(Duration::from_millis(1500))
        );
        s.idle = Duration::from_millis(1999);
        assert_eq!(s.auto_hide(AFTER), AutoHide::After(MINIMUM_WAIT));
        s.in_use = true;
        assert_eq!(s.auto_hide(AFTER), AutoHide::InUse);
    }

    #[test]
    fn they_stay_while_something_holds_them() {
        type Change = fn(&mut ControlsState);
        let holds: [Change; 6] = [
            |s| s.visible = false,
            |s| s.has_media = false,
            |s| s.profile = MediaProfile::for_kind(MediaKind::Audio),
            |s| s.paused = true,
            |s| s.ended = true,
            |s| s.something_open = true,
        ];
        for (i, change) in holds.into_iter().enumerate() {
            let mut s = playing();
            change(&mut s);
            assert_eq!(s.auto_hide(AFTER), AutoHide::Stay, "{i}");
            s.in_use = true;
            assert_eq!(s.auto_hide(AFTER), AutoHide::Stay, "{i} in use");
        }
        // A screen reader that stops lets them go without a new movement, so the app has to look again.
        let mut read_aloud = playing();
        read_aloud.screen_reader = true;
        assert_eq!(read_aloud.auto_hide(AFTER), AutoHide::InUse);
        read_aloud.screen_reader = false;
        assert_eq!(read_aloud.auto_hide(AFTER), AutoHide::Hide);
        // A still picture is never paused.
        let picture = ControlsState {
            profile: MediaProfile::for_kind(MediaKind::Image),
            paused: true,
            ..playing()
        };
        assert_eq!(picture.auto_hide(AFTER), AutoHide::Hide);
    }
}
