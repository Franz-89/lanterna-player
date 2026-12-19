//! Every colour, size, duration and font of the interface, in one place.
//! Values mirror windows/kit/src/theme.rs; keep in sync. Sizes are logical pixels (1 px = 1 dip on
//! Windows), durations are the same as on Windows.
//!
//! Most of these are consumed by the overlay widgets of later steps.
#![allow(dead_code)]

use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Color {
        Color { r, g, b, a }
    }
    pub const fn white(a: f32) -> Color {
        Color::rgba(1.0, 1.0, 1.0, a)
    }
    pub const fn black(a: f32) -> Color {
        Color::rgba(0.0, 0.0, 0.0, a)
    }
    pub const fn with_alpha(self, a: f32) -> Color {
        Color { a, ..self }
    }
    /// Scales the alpha (used for disabled and animated states).
    pub fn faded(self, k: f32) -> Color {
        Color {
            a: self.a * k,
            ..self
        }
    }
}

// ---- colours
pub const TEXT: Color = Color::white(0.98);
pub const TEXT_DIM: Color = Color::white(0.76);
pub const ICON: Color = Color::white(0.97);
pub const ICON_DISABLED: Color = Color::white(0.37);
pub const HOVER_BG: Color = Color::white(0.13);
pub const PRESSED_BG: Color = Color::white(0.23);
/// Warning icon: an amber triangle with a dark mark. At least 3:1 against the glass even over a
/// white video.
pub const NOTICE_WARNING: Color = Color::rgba(1.0, 0.78, 0.16, 1.0);
pub const NOTICE_WARNING_MARK: Color = INK;
/// Error icon: a red disc with a white mark (3:1 over the glass, whatever the video).
pub const NOTICE_ERROR: Color = Color::rgba(1.0, 0.32, 0.30, 1.0);
pub const NOTICE_ERROR_MARK: Color = Color::white(1.0);
pub const FOCUS_RING: Color = Color::rgba(1.0, 0.83, 0.52, 1.0);
pub const SLIDER_REST: Color = Color::white(0.22);
pub const SLIDER_BUFFERED: Color = Color::white(0.34);
pub const SLIDER_PLAYED: Color = Color::white(0.98);
pub const THUMB_PLACEHOLDER: Color = Color::black(0.32);
pub const WARM: Color = Color::rgba(1.0, 0.76, 0.39, 1.0);
pub const HONEY: Color = Color::rgba(0.98, 0.59, 0.19, 1.0);
pub const CREAM: Color = Color::rgba(1.0, 0.92, 0.74, 1.0);
pub const INK: Color = Color::rgba(0.16, 0.09, 0.035, 1.0);
pub const WARM_GLOW: Color = Color::rgba(1.0, 0.53, 0.12, 0.24);
pub const BUTTON_BG: Color = Color::white(0.085);
pub const BUTTON_BORDER: Color = Color::white(0.16);

// Smoke tint sets a contrast floor even over white. The lighter bevel occupies
// only the edges, leaving the centre clear for type and icon silhouettes.
pub const GLASS: Color = Color::rgba(0.047, 0.055, 0.079, 0.68);
pub const FLOATING_GLASS: Color = GLASS.with_alpha(0.78);
pub const SHADOW_PAD: f32 = 16.0;
pub const SHADOW_DROP: f32 = 4.0;
pub const GLASS_LIGHT: [Color; 4] = [
    Color::white(0.16),
    Color::white(0.045),
    Color::white(0.0),
    Color::white(0.055),
];
pub const RIM: [Color; 4] = [
    Color::white(0.61),
    Color::white(0.26),
    Color::white(0.11),
    Color::white(0.30),
];
pub const TOP_SHADE: [Color; 4] = [
    Color::black(0.77),
    Color::black(0.64),
    Color::black(0.30),
    Color::black(0.0),
];

// ---- bottom bar
pub const BAR_MAX_W: f32 = 960.0;
pub const BAR_H: f32 = 60.0;
pub const BAR_MARGIN: f32 = 16.0;
/// Space kept between subtitles and the top edge of the bar while it is shown.
pub const SUBTITLE_BAR_GAP: f32 = 8.0;
pub const MEDALLION: Color = Color::white(0.16);
pub const BAR_PAD: f32 = 12.0;
pub const BAR_GAP: f32 = 4.0;
/// Below this bar width the volume slider is dropped to make room.
pub const BAR_COMPACT_W: f32 = 640.0;
/// Below this width previous, next and mute are dropped too.
pub const BAR_NARROW_W: f32 = 432.0;
/// Below this width the elapsed and total times are dropped as well.
pub const BAR_TINY_W: f32 = 308.0;
/// The bar never gets narrower than this: play, a short seek track, subtitles and full screen.
pub const BAR_MIN_W: f32 = 176.0;
pub const BUTTON_SIZE: f32 = 36.0;
pub const PLAY_SIZE: f32 = 40.0;
pub const TIME_W: f32 = 54.0;
pub const TOTAL_W: f32 = 62.0;
pub const VOLUME_W: f32 = 84.0;
pub const SLIDER_HIT_H: f32 = 28.0;
pub const SEEK_TRACK_H: f32 = 4.0;
pub const SEEK_TRACK_HOVER_H: f32 = 6.0;
pub const VOLUME_TRACK_H: f32 = 4.0;
pub const KNOB_R: f32 = 6.0;
pub const CHAPTER_GAP: f32 = 2.0;
/// How far the bar travels while it fades in and out.
pub const BAR_SLIDE: f32 = 11.0;
pub const ICON_SIZE: f32 = 16.0;
pub const PLAY_ICON_SIZE: f32 = 20.0;

// ---- compact audio window (client area below the header bar, in logical pixels)
pub const AUDIO_CLIENT_W: u32 = 440;
pub const AUDIO_CLIENT_H: u32 = 160;
pub const AUDIO_MIN_W: u32 = 360;
pub const AUDIO_PAD: f32 = 16.0;
pub const AUDIO_BAR_H: f32 = 66.0;
pub const AUDIO_COVER_RADIUS: f32 = 10.0;
/// Share of the shorter window side the cover takes in the full-screen audio view.
pub const AUDIO_COVER_FRACTION: f32 = 0.40;
/// Radius of the bar's glass in the compact audio window.
pub const AUDIO_BAR_RADIUS: f32 = 12.0;

// ---- top bar
pub const TOP_H: f32 = 96.0;
pub const TOP_PAD_X: f32 = 24.0;
pub const TOP_TITLE_Y: f32 = 13.0;

// ---- OSD, glyph, tooltip, empty state
pub const OSD_W: f32 = 760.0;
pub const OSD_TOP: f32 = 20.0;
/// The "translating" indicator above the subtitles (as on Windows).
pub const WORKING_H: f32 = 34.0;
pub const WORKING_PAD_X: f32 = 12.0;
pub const WORKING_SPINNER: f32 = 16.0;
pub const WORKING_SPINNER_GAP: f32 = 8.0;
pub const WORKING_SUBTITLE_CLEARANCE: f32 = 26.0;
pub const WORKING_MIN_W: f32 = 200.0;
pub const WORKING_FADE: Duration = Duration::from_millis(120);
pub const WORKING_MIN_SHOW: Duration = Duration::from_millis(400);
pub const OSD_PILL_H: f32 = 44.0;
pub const OSD_PAD_X: f32 = 20.0;
/// Severity icon of a notice: about 1.2 times the cap height of the notice font, and the gap
/// before the text.
pub const OSD_ICON: f32 = 14.0;
pub const OSD_ICON_GAP: f32 = 10.0;
pub const GLYPH_SURFACE: f32 = 128.0;
pub const GLYPH_DIAMETER: f32 = 80.0;
pub const GLYPH_ICON_SIZE: f32 = 30.0;
pub const TOOLTIP_MAX_W: f32 = 232.0;
pub const TOOLTIP_RADIUS: f32 = 18.0;
pub const TOOLTIP_CAPTION_H: f32 = 32.0;
pub const TOOLTIP_THUMB_W: f32 = 208.0;
pub const TOOLTIP_THUMB_MAX_H: f32 = 118.0;
pub const TOOLTIP_PAD: f32 = 7.0;
pub const TOOLTIP_GAP: f32 = 14.0;
pub const LANTERN_SIZE: f32 = 224.0;
pub const LANTERN_TOP: f32 = 49.0;
pub const LANTERN_BASE: f32 = 130.0;
pub const EMPTY_W: f32 = 448.0;
pub const EMPTY_H: f32 = 320.0;
pub const EMPTY_BUTTON_W: f32 = 154.0;
pub const EMPTY_BUTTON_H: f32 = 44.0;

// ---- 360 orientation sphere
pub const ORIENT_SIZE: f32 = 64.0;
pub const ORIENT_MARGIN: f32 = 16.0;

// ---- Picture-in-Picture
pub const PIP_W: f32 = 400.0;
pub const PIP_MIN_W: f32 = 240.0;
pub const PIP_MARGIN: f32 = 16.0;
pub const PIP_BAR_H: f32 = 48.0;
pub const PIP_BAR_MARGIN: f32 = 8.0;
pub const PIP_BAR_MAX_W: f32 = 240.0;
/// Width of the resize zone along the edges of the borderless window.
pub const PIP_EDGE: f32 = 8.0;
pub const PIP_CORNER: f32 = 16.0;

// ---- settings panel
pub const SETTINGS_W: f32 = 360.0;
pub const SETTINGS_BG: Color = Color::rgba(0.045, 0.052, 0.073, 0.91);
pub const SETTINGS_INSET: f32 = 12.0;
pub const SETTINGS_RADIUS: f32 = 24.0;
pub const CONTROL_RADIUS: f32 = 15.0;
pub const CHEVRON_SIZE: f32 = 13.0;
pub const SETTINGS_PAD: f32 = 24.0;
pub const SETTINGS_HEADER_H: f32 = 76.0;
pub const SETTINGS_ROW_H: f32 = 78.0;
pub const SETTINGS_SWITCH_ROW_H: f32 = 64.0;
pub const SETTINGS_CONTROL_H: f32 = 40.0;
/// Space of the title of a group of settings (Playback, Audio, Subtitles, Window).
pub const SETTINGS_HEADING_H: f32 = 30.0;
pub const SETTINGS_SLIDE: f32 = 30.0;
pub const SETTINGS_FADE: Duration = Duration::from_millis(260);
pub const SELECTED_BG: Color = Color::white(0.22);
pub const SWITCH_W: f32 = 46.0;
pub const SWITCH_H: f32 = 26.0;

// ---- window
pub const MIN_CLIENT_W: i32 = 480;
pub const MIN_CLIENT_H: i32 = 270;
pub const DEFAULT_CLIENT_W: i32 = 1280;
pub const DEFAULT_CLIENT_H: i32 = 720;
/// Share of the work area a freshly opened video may take.
pub const FIT_FRACTION: f32 = 0.70;
/// Left out of the monitor when a window is sized to a video: GDK gives no work area, so room is
/// kept for a side dock, the top bar and the window frame.
pub const WORK_MARGIN_W: i32 = 96;
pub const WORK_MARGIN_H: i32 = 96;

// ---- timing
pub const HIDE_AFTER: Duration = Duration::from_millis(2000);
pub const FADE_IN: Duration = Duration::from_millis(220);
pub const FADE_OUT: Duration = Duration::from_millis(240);
pub const HOVER_ANIM: Duration = Duration::from_millis(120);
pub const OSD_FADE_IN: Duration = Duration::from_millis(150);
pub const OSD_HOLD: Duration = Duration::from_millis(1000);
/// Plain notices that still have to be read (casting ended, accept on the TV).
pub const OSD_HOLD_LONG: Duration = Duration::from_millis(4000);
/// Warnings and errors: whole sentences that have to be read (slow PC, a failed open).
pub const OSD_HOLD_NOTICE: Duration = Duration::from_millis(8000);
pub const OSD_FADE_OUT: Duration = Duration::from_millis(250);
/// Animated return of a 360 view to its initial direction.
pub const VIEW_RESET_ANIM: Duration = Duration::from_millis(250);
pub const GLYPH_ANIM: Duration = Duration::from_millis(260);
pub const THUMB_DEBOUNCE: Duration = Duration::from_millis(80);
/// How long a scrubbed position is shown while the player catches up.
pub const SEEK_SETTLE: Duration = Duration::from_millis(1200);
/// Linux only: the least time between two keyframe seeks while the seek bar is dragged.
pub const SCRUB_INTERVAL: Duration = Duration::from_millis(50);

// ---- fonts (first available family wins)
pub const UI_FONTS: &[&str] = &["Segoe UI Variable Text", "Segoe UI Variable", "Segoe UI"];
pub const ICON_FONTS: &[&str] = &["Segoe Fluent Icons", "Segoe MDL2 Assets"];
pub const FONT_BODY: f32 = 13.0;
pub const FONT_SMALL: f32 = 12.0;
pub const FONT_TITLE: f32 = 16.0;
pub const FONT_OSD: f32 = 16.0;
pub const FONT_COMPASS: f32 = 11.0;
pub const FONT_EMPTY_NAME: f32 = 36.0;

/// Window and video surface background: black from the very first frame, so nothing flashes.
pub const WINDOW_BG: &str = "#000000";

/// Application stylesheet, loaded for the whole display before the first window exists.
pub fn stylesheet() -> String {
    format!(
        "window.lanterna, .lanterna-surface {{ background-color: {WINDOW_BG}; }}\n\
         headerbar.lanterna-header {{ background: transparent; box-shadow: none; border: none; }}\n"
    )
}
