//! Every colour, size, duration and font of the interface, in one place.
//! Sizes are device-independent pixels (1 dip = 1/96 inch) unless stated otherwise.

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
        Color { a: self.a * k, ..self }
    }
}

// ---- colours
pub const TEXT: Color = Color::white(0.95);
pub const TEXT_DIM: Color = Color::white(0.62);
pub const ICON: Color = Color::white(0.92);
pub const ICON_DISABLED: Color = Color::white(0.30);
pub const BAR_BG: Color = Color::black(0.55);
pub const BAR_BORDER: Color = Color::white(0.08);
pub const HOVER_BG: Color = Color::white(0.12);
pub const PRESSED_BG: Color = Color::white(0.20);
pub const FOCUS_RING: Color = Color::rgba(1.0, 0.78, 0.35, 0.95);
pub const SLIDER_REST: Color = Color::white(0.18);
pub const SLIDER_BUFFERED: Color = Color::white(0.35);
pub const SLIDER_PLAYED: Color = Color::white(0.96);
pub const TOP_GRADIENT_START: Color = Color::black(0.60);
pub const TOOLTIP_BG: Color = Color::rgba(0.07, 0.07, 0.08, 0.92);
pub const THUMB_PLACEHOLDER: Color = Color::white(0.08);
pub const OSD_BG: Color = Color::black(0.62);
pub const GLYPH_BG: Color = Color::black(0.55);
/// The warm lantern light of the empty state and accents.
pub const WARM: Color = Color::rgba(1.0, 0.78, 0.38, 1.0);
pub const WARM_GLOW: Color = Color::rgba(1.0, 0.62, 0.20, 0.30);
pub const BUTTON_BG: Color = Color::white(0.10);
pub const BUTTON_BORDER: Color = Color::white(0.16);

// ---- bottom bar
pub const BAR_MAX_W: f32 = 960.0;
pub const BAR_H: f32 = 56.0;
pub const BAR_MARGIN: f32 = 16.0;
pub const BAR_RADIUS: f32 = 12.0;
pub const BAR_PAD: f32 = 10.0;
pub const BAR_GAP: f32 = 4.0;
/// Below this bar width the volume slider is dropped to make room.
pub const BAR_COMPACT_W: f32 = 640.0;
pub const BUTTON_SIZE: f32 = 36.0;
pub const PLAY_SIZE: f32 = 40.0;
pub const TIME_W: f32 = 50.0;
pub const TOTAL_W: f32 = 56.0;
pub const VOLUME_W: f32 = 84.0;
pub const SLIDER_HIT_H: f32 = 28.0;
pub const SEEK_TRACK_H: f32 = 4.0;
pub const SEEK_TRACK_HOVER_H: f32 = 6.0;
pub const VOLUME_TRACK_H: f32 = 4.0;
pub const KNOB_R: f32 = 6.0;
pub const CHAPTER_GAP: f32 = 2.0;
/// How far the bar travels while it fades in and out.
pub const BAR_SLIDE: f32 = 8.0;
pub const ICON_SIZE: f32 = 16.0;
pub const PLAY_ICON_SIZE: f32 = 20.0;

// ---- top bar
pub const TOP_H: f32 = 76.0;
pub const TOP_PAD_X: f32 = 24.0;
pub const TOP_TITLE_Y: f32 = 18.0;

// ---- OSD, glyph, tooltip, empty state
pub const OSD_W: f32 = 520.0;
pub const OSD_H: f32 = 56.0;
pub const OSD_TOP: f32 = 24.0;
pub const OSD_PILL_H: f32 = 40.0;
pub const OSD_PAD_X: f32 = 20.0;
pub const GLYPH_SURFACE: f32 = 128.0;
pub const GLYPH_DIAMETER: f32 = 72.0;
pub const GLYPH_ICON_SIZE: f32 = 30.0;
pub const TOOLTIP_MAX_W: f32 = 232.0;
pub const TOOLTIP_MAX_H: f32 = 168.0;
pub const TOOLTIP_THUMB_W: f32 = 208.0;
pub const TOOLTIP_THUMB_MAX_H: f32 = 118.0;
pub const TOOLTIP_PAD: f32 = 8.0;
pub const TOOLTIP_GAP: f32 = 12.0;
pub const EMPTY_W: f32 = 560.0;
pub const EMPTY_H: f32 = 360.0;
pub const EMPTY_BUTTON_W: f32 = 140.0;
pub const EMPTY_BUTTON_H: f32 = 40.0;

// ---- Picture-in-Picture
pub const PIP_W: f32 = 400.0;
pub const PIP_MIN_W: f32 = 240.0;
pub const PIP_MARGIN: f32 = 16.0;
pub const PIP_BAR_H: f32 = 44.0;
pub const PIP_BAR_MARGIN: f32 = 8.0;
pub const PIP_BAR_MAX_W: f32 = 240.0;
/// Width of the resize zone along the edges of the borderless window.
pub const PIP_EDGE: f32 = 8.0;
pub const PIP_CORNER: f32 = 16.0;

// ---- settings panel
pub const SETTINGS_W: f32 = 360.0;
pub const SETTINGS_BG: Color = Color::rgba(0.055, 0.055, 0.065, 0.90);
pub const SETTINGS_PAD: f32 = 24.0;
pub const SETTINGS_HEADER_H: f32 = 68.0;
pub const SETTINGS_ROW_H: f32 = 64.0;
pub const SETTINGS_SWITCH_ROW_H: f32 = 58.0;
pub const SETTINGS_CONTROL_H: f32 = 36.0;
pub const SETTINGS_SLIDE: f32 = 24.0;
pub const SETTINGS_FADE: Duration = Duration::from_millis(180);
pub const SELECTED_BG: Color = Color::white(0.20);
pub const SWITCH_W: f32 = 44.0;
pub const SWITCH_H: f32 = 24.0;

// ---- window
pub const MIN_CLIENT_W: i32 = 480;
pub const MIN_CLIENT_H: i32 = 270;
pub const DEFAULT_CLIENT_W: i32 = 1280;
pub const DEFAULT_CLIENT_H: i32 = 720;
/// Share of the work area a freshly opened video may take.
pub const FIT_FRACTION: f32 = 0.70;

// ---- timing
pub const HIDE_AFTER: Duration = Duration::from_millis(2000);
pub const FADE_IN: Duration = Duration::from_millis(150);
pub const FADE_OUT: Duration = Duration::from_millis(300);
pub const HOVER_ANIM: Duration = Duration::from_millis(120);
pub const OSD_FADE_IN: Duration = Duration::from_millis(100);
pub const OSD_HOLD: Duration = Duration::from_millis(1000);
/// Error messages stay long enough to be read.
pub const OSD_HOLD_ERROR: Duration = Duration::from_millis(4000);
pub const OSD_FADE_OUT: Duration = Duration::from_millis(250);
pub const GLYPH_ANIM: Duration = Duration::from_millis(200);
pub const THUMB_DEBOUNCE: Duration = Duration::from_millis(80);
/// How long a scrubbed position is shown while the player catches up.
pub const SEEK_SETTLE: Duration = Duration::from_millis(1200);

// ---- fonts (first available family wins)
pub const UI_FONTS: &[&str] = &["Segoe UI Variable Text", "Segoe UI"];
pub const ICON_FONTS: &[&str] = &["Segoe Fluent Icons", "Segoe MDL2 Assets"];
pub const FONT_BODY: f32 = 13.0;
pub const FONT_SMALL: f32 = 12.0;
pub const FONT_TITLE: f32 = 15.0;
pub const FONT_OSD: f32 = 16.0;
pub const FONT_EMPTY_NAME: f32 = 34.0;
