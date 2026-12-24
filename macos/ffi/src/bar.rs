//! The bottom bar of the core (`lanterna_core::controls`) for the Mac app: where its controls go, which can be used
//! and what they are called, the volume slider, the tooltip and the buttons above the bar. Swift asks when
//! something changes and keeps the answer; nothing here is called to draw a frame.

use lanterna_core::controls as core;
use lanterna_core::input::Platform::MacOs;

use crate::media::{BarSet, KeyScope, MediaProfile};
use crate::mirror::mirror_enum;
use crate::model::ModelViewState;
use crate::strings::by_id;

/// A control of the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum BarControl {
    Previous,
    PlayPause,
    Next,
    Mute,
    Volume,
    Elapsed,
    Seek,
    Total,
    Transcript,
    Subtitles,
    Zoom,
    Rotate,
    Edit,
    Motion,
    Slideshow,
    Info,
    ResetView,
    Turntable,
    Wireframe,
    Settings,
    Pip,
    Cast,
    Fullscreen,
    Restore,
    Close,
}

/// The two directions between [`BarControl`] and the core's ids; the core also names what is not in the bar.
macro_rules! bar_controls {
    ($($name:ident),+ $(,)?) => {
        impl From<BarControl> for core::WidgetId {
            fn from(control: BarControl) -> Self {
                match control { $(BarControl::$name => core::WidgetId::$name,)+ }
            }
        }

        impl BarControl {
            fn of(id: core::WidgetId) -> Option<Self> {
                match id { $(core::WidgetId::$name => Some(BarControl::$name),)+ _ => None }
            }
        }
    };
}

bar_controls!(
    Previous, PlayPause, Next, Mute, Volume, Elapsed, Seek, Total, Transcript, Subtitles, Zoom,
    Rotate, Edit, Motion, Slideshow, Info, ResetView, Turntable, Wireframe, Settings, Pip, Cast,
    Fullscreen, Restore, Close,
);

/// Which bar the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum BarMode {
    Timeline,
    Pip,
    Compact,
    Picture,
    Model,
}

mirror_enum!(core::BarMode, BarMode; Timeline, Pip, Compact, Picture, Model);

/// The bar for a file that asks for `bar`. `framed` is true while the compact window has its compact size.
#[uniffi::export]
pub fn bar_mode(bar: BarSet, framed: bool) -> BarMode {
    core::BarMode::of(bar.into(), framed).into()
}

/// A rectangle in points, its origin at the top left.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct LayoutRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl From<core::Rect> for LayoutRect {
    fn from(r: core::Rect) -> Self {
        Self {
            x: r.x.into(),
            y: r.y.into(),
            width: r.w.into(),
            height: r.h.into(),
        }
    }
}

impl From<LayoutRect> for core::Rect {
    fn from(r: LayoutRect) -> Self {
        Self::new(r.x as f32, r.y as f32, r.width as f32, r.height as f32)
    }
}

/// What the row of a bar depends on, besides how far the volume slider has opened.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct BarLayoutParams {
    pub width: f64,
    pub mode: BarMode,
    pub pip_allowed: bool,
    pub cast: bool,
    pub transcript: bool,
    pub motion: bool,
    pub play_pause: bool,
    pub timeline: bool,
    /// The widths of the two times, padding included.
    pub elapsed_width: f64,
    pub total_width: f64,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct BarControlFrame {
    pub control: BarControl,
    pub frame: LayoutRect,
}

/// The controls a bar shows, left to right. A slider has the rectangle of its track.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct BarLayout {
    /// A picture without a timeline and a 3D model have a bar as wide as their buttons.
    pub width: f64,
    pub controls: Vec<BarControlFrame>,
}

/// The row with the volume slider `volume_open` open, 0 to 1.
#[uniffi::export]
pub fn bar_layout(params: BarLayoutParams, volume_open: f64) -> BarLayout {
    let layout = core::bar_layout(&core::LayoutParams {
        width: params.width as f32,
        mode: params.mode.into(),
        pip_allowed: params.pip_allowed,
        cast: params.cast,
        transcript: params.transcript,
        motion: params.motion,
        play_pause: params.play_pause,
        timeline: params.timeline,
        volume_open: volume_open as f32,
        elapsed_w: params.elapsed_width as f32,
        total_w: params.total_width as f32,
    });
    let frame = |(id, rect): (core::WidgetId, core::Rect)| {
        BarControl::of(id).map(|control| BarControlFrame {
            control,
            frame: rect.into(),
        })
    };
    BarLayout {
        width: layout.width.into(),
        controls: layout.controls.into_iter().filter_map(frame).collect(),
    }
}

/// The room the window has for its bar.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct BarSpace {
    pub window_width: f64,
    pub window_height: f64,
    /// What a side panel leaves of the width.
    pub free_width: f64,
}

impl From<BarSpace> for core::BarSpace {
    fn from(space: BarSpace) -> Self {
        Self {
            window_w: space.window_width as f32,
            window_h: space.window_height as f32,
            free_w: space.free_width as f32,
        }
    }
}

/// The room for the bar of `mode`.
#[uniffi::export]
pub fn bar_room(space: BarSpace, mode: BarMode) -> f64 {
    core::BarSpace::from(space).bar_width(mode.into()).into()
}

/// Where a bar `width` wide sits in the window.
#[uniffi::export]
pub fn bar_place(space: BarSpace, width: f64, mode: BarMode) -> LayoutRect {
    core::BarSpace::from(space)
        .place(width as f32, mode.into(), 1.0)
        .into()
}

/// The widest texts the two times of a file show.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct WidestTimes {
    pub elapsed: String,
    pub total: String,
}

#[uniffi::export]
pub fn widest_times(duration: f64) -> WidestTimes {
    let (elapsed, total) = core::widest_times(duration, &by_id);
    WidestTimes { elapsed, total }
}

/// The state of the player the controls of the bar depend on.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct BarFacts {
    pub has_media: bool,
    pub loading: bool,
    pub profile: MediaProfile,
    pub is360: bool,
    pub has_duration: bool,
    pub paused: bool,
    pub ended: bool,
    pub muted: bool,
    pub has_previous: bool,
    pub has_next: bool,
    pub has_subtitles: bool,
    pub subtitles_on: bool,
    pub image_zoomed: bool,
    pub can_slideshow: bool,
    pub slideshow: bool,
    pub can_motion: bool,
    pub motion: bool,
    pub image_info_open: bool,
    /// The photo editor is open.
    pub edit_open: bool,
    /// The switches of the open 3D model.
    pub model: Option<ModelViewState>,
    pub gear_open: bool,
    pub cast_available: bool,
    pub casting: bool,
    /// The app has the transcript panel.
    pub transcript_available: bool,
    pub transcript_open: bool,
    pub fullscreen: bool,
    pub show_remaining: bool,
}

impl From<BarFacts> for core::BarFacts {
    fn from(f: BarFacts) -> Self {
        Self {
            has_media: f.has_media,
            loading: f.loading,
            profile: f.profile.into(),
            is_360: f.is360,
            has_duration: f.has_duration,
            paused: f.paused,
            ended: f.ended,
            muted: f.muted,
            has_previous: f.has_previous,
            has_next: f.has_next,
            has_subtitles: f.has_subtitles,
            subtitles_on: f.subtitles_on,
            image_zoomed: f.image_zoomed,
            can_slideshow: f.can_slideshow,
            slideshow: f.slideshow,
            can_motion: f.can_motion,
            motion: f.motion,
            image_info_open: f.image_info_open,
            edit_open: f.edit_open,
            model: f.model.map(Into::into),
            gear_open: f.gear_open,
            cast_available: f.cast_available,
            casting: f.casting,
            transcript_available: f.transcript_available,
            transcript_open: f.transcript_open,
            fullscreen: f.fullscreen,
            show_remaining: f.show_remaining,
        }
    }
}

/// How a control is shown.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BarControlState {
    pub control: BarControl,
    pub enabled: bool,
    /// A click does something.
    pub usable: bool,
    /// Drawn as on.
    pub active: bool,
    /// What VoiceOver calls it.
    pub name: String,
}

/// The state of every control of the bar, shown or not.
#[uniffi::export]
pub fn bar_controls(facts: BarFacts) -> Vec<BarControlState> {
    let facts = core::BarFacts::from(facts);
    let state = |id| {
        BarControl::of(id).map(|control| BarControlState {
            control,
            enabled: facts.enabled(id),
            usable: facts.usable(id),
            active: facts.active(id),
            name: facts.name(id, MacOs).map_or("", by_id).to_owned(),
        })
    };
    core::WidgetId::BAR.into_iter().filter_map(state).collect()
}

/// The tooltip of a control: what a click does, with the key that does the same.
#[uniffi::export]
pub fn bar_tooltip(control: BarControl, facts: BarFacts, scope: KeyScope) -> Option<String> {
    core::BarFacts::from(facts).tooltip(control.into(), MacOs, scope.into(), &by_id)
}

/// What is drawn of the local volume on its track, as fractions of it.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct VolumeMarks {
    pub knob: f64,
    /// Where the normal volume ends and the boost starts: the gap at 100 %.
    pub normal_end: f64,
    pub boost_start: f64,
    /// The knob covers the gap: the notch over it keeps the mark visible.
    pub notch: bool,
}

/// The marks for `volume` percent on a track `width` wide with a knob of `radius`.
#[uniffi::export]
pub fn volume_marks(width: f64, volume: f64, radius: f64) -> VolumeMarks {
    let track = core::VolumeTrack::new(width as f32, false);
    let knob = track.knob(volume);
    let (normal_end, boost_start) = track.parts.unwrap_or((1.0, 1.0));
    let area = core::Rect::new(0.0, 0.0, width as f32, 0.0);
    VolumeMarks {
        knob: knob.into(),
        normal_end: normal_end.into(),
        boost_start: boost_start.into(),
        notch: track.notch(area, area.w * knob, radius as f32).is_some(),
    }
}

/// The local volume in percent for a pointer at `fraction` of the track.
#[uniffi::export]
pub fn volume_at(width: f64, fraction: f64, dragging: bool) -> f64 {
    core::VolumeTrack::new(width as f32, false).volume(fraction as f32, dragging)
}

/// What the slider beside the speaker does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum VolumeStep {
    Keep,
    Open,
    Cancel,
    CloseLater,
    CloseNow,
}

mirror_enum!(core::VolumeStep, VolumeStep; Keep, Open, Cancel, CloseLater, CloseNow);

/// What keeps the slider beside the speaker open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct VolumeOpening {
    #[uniffi(default = false)]
    pub wanted: bool,
    /// The moment before it closes runs.
    #[uniffi(default = false)]
    pub closing: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct VolumeFollowed {
    pub opening: VolumeOpening,
    pub step: VolumeStep,
}

/// Follows the pointer and the keyboard: `wanted` while one of them is on the speaker or the slider, `open` how far
/// the slider has opened, 0 to 1.
#[uniffi::export]
pub fn follow_volume_opening(
    opening: VolumeOpening,
    wanted: bool,
    controls_visible: bool,
    open: f64,
) -> VolumeFollowed {
    let mut state = core::VolumeOpening {
        wanted: opening.wanted,
        closing: opening.closing,
    };
    let step = state.follow(wanted, controls_visible, open as f32).into();
    VolumeFollowed {
        opening: VolumeOpening {
            wanted: state.wanted,
            closing: state.closing,
        },
        step,
    }
}

/// A piece of the track of a slider between two chapters, as fractions of it.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct TrackSegment {
    pub start: f64,
    pub end: f64,
}

/// The track of a slider cut at `ticks`.
#[uniffi::export]
pub fn track_segments(ticks: Vec<f64>) -> Vec<TrackSegment> {
    let ticks: Vec<f32> = ticks.into_iter().map(|t| t as f32).collect();
    core::track_segments(&ticks)
        .into_iter()
        .map(|(start, end)| TrackSegment {
            start: start.into(),
            end: end.into(),
        })
        .collect()
}

/// What the tooltip above the bar shows and where it points.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct TooltipContent {
    pub anchor_x: f64,
    /// The top of the bar.
    pub above_y: f64,
    /// The width the tooltip stays in.
    pub free_width: f64,
    pub text_width: f64,
    pub chapter_width: Option<f64>,
    /// Width / height of the picture; `nil` without one.
    pub picture: Option<f64>,
}

/// Where the tooltip goes. The parts are local to the body.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct TooltipLayout {
    pub body: LayoutRect,
    pub radius: f64,
    pub picture: Option<LayoutRect>,
    pub chapter: Option<LayoutRect>,
    pub text: LayoutRect,
}

#[uniffi::export]
pub fn tooltip_layout(content: TooltipContent) -> TooltipLayout {
    let layout = core::TooltipContent {
        anchor_x: content.anchor_x as f32,
        above_y: content.above_y as f32,
        free_w: content.free_width as f32,
        text_w: content.text_width as f32,
        chapter_w: content.chapter_width.map(|w| w as f32),
        picture: content.picture.map(|shape| shape as f32),
    }
    .layout();
    TooltipLayout {
        body: layout.body.into(),
        radius: layout.radius.into(),
        picture: layout.picture.map(Into::into),
        chapter: layout.chapter.map(Into::into),
        text: layout.text.into(),
    }
}

/// A button above the bar: skip, or the next episode.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PromptText {
    pub label: String,
    pub message: Option<String>,
    /// It sits at the right end of the bar.
    pub at_end: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct PromptPlace {
    pub frame: LayoutRect,
    pub shown: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct PromptPlaces {
    pub skip: Option<PromptPlace>,
    pub next: Option<PromptPlace>,
}

/// Places the buttons that are offered above `bar`, a rectangle in the window.
#[uniffi::export]
pub fn prompt_places(
    skip: Option<PromptText>,
    next: Option<PromptText>,
    bar: LayoutRect,
) -> PromptPlaces {
    fn text(prompt: &PromptText) -> core::PromptText<'_> {
        core::PromptText {
            label: &prompt.label,
            message: prompt.message.as_deref(),
            at_end: prompt.at_end,
        }
    }
    let place = |placed: core::Placed| PromptPlace {
        frame: placed.rect.into(),
        shown: placed.shown,
    };
    let bar = core::Rect::from(bar);
    let (skip, next) =
        core::place_prompts(skip.as_ref().map(text), next.as_ref().map(text), bar, bar.y);
    PromptPlaces {
        skip: skip.map(place),
        next: next.map(place),
    }
}

#[cfg(test)]
mod tests;
