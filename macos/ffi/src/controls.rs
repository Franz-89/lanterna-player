//! The rule that hides the controls over the video (`lanterna_core::controls`).

use std::time::Duration;

use lanterna_core::controls as core;

use crate::media::MediaProfile;

/// What decides whether the controls hide by themselves.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ControlsState {
    pub visible: bool,
    pub has_media: bool,
    pub profile: MediaProfile,
    pub paused: bool,
    pub ended: bool,
    /// A panel, a menu or a question is open.
    pub something_open: bool,
    /// VoiceOver runs.
    pub screen_reader: bool,
    /// The pointer or the keyboard is on the controls, or something is being dragged.
    pub in_use: bool,
    /// Seconds since the last movement, key or click.
    pub idle: f64,
}

/// What the controls do now.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum ControlsAutoHide {
    /// They stay: something else must change first.
    Stay,
    InUse,
    /// Ask again after this many seconds.
    After {
        seconds: f64,
    },
    Hide,
}

/// Whether the controls hide after `hide_after` seconds without anything happening.
#[uniffi::export]
pub fn controls_auto_hide(state: ControlsState, hide_after: f64) -> ControlsAutoHide {
    let seconds = |s: f64| Duration::try_from_secs_f64(s).unwrap_or_default();
    let state = core::ControlsState {
        visible: state.visible,
        has_media: state.has_media,
        profile: state.profile.into(),
        paused: state.paused,
        ended: state.ended,
        something_open: state.something_open,
        screen_reader: state.screen_reader,
        in_use: state.in_use,
        idle: seconds(state.idle),
    };
    match state.auto_hide(seconds(hide_after)) {
        core::AutoHide::Stay => ControlsAutoHide::Stay,
        core::AutoHide::InUse => ControlsAutoHide::InUse,
        core::AutoHide::After(wait) => ControlsAutoHide::After {
            seconds: wait.as_secs_f64(),
        },
        core::AutoHide::Hide => ControlsAutoHide::Hide,
    }
}
