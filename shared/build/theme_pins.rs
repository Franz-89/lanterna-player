//! Pins every constant generated from `shared/theme/theme.toml` to the literal it replaced in the theme
//! files, so moving the values to the shared file changed nothing on screen. Included by the theme module of
//! the Windows kit and of the Linux app with `#[path]`; a deliberate change of a shared value updates the
//! file and this pin together.

use super::*;

#[test]
fn shared_values_equal_the_literals_they_replaced() {
    assert_eq!(TEXT, Color::white(0.98));
    assert_eq!(TEXT_DIM, Color::white(0.76));
    assert_eq!(ICON, Color::white(0.97));
    assert_eq!(ICON_DISABLED, Color::white(0.37));
    assert_eq!(HOVER_BG, Color::white(0.13));
    assert_eq!(PRESSED_BG, Color::white(0.23));
    assert_eq!(NOTICE_WARNING, Color::rgba(1.0, 0.78, 0.16, 1.0));
    assert_eq!(NOTICE_ERROR, Color::rgba(1.0, 0.32, 0.30, 1.0));
    assert_eq!(NOTICE_ERROR_MARK, Color::white(1.0));
    assert_eq!(FOCUS_RING, Color::rgba(1.0, 0.83, 0.52, 1.0));
    assert_eq!(SLIDER_REST, Color::white(0.22));
    assert_eq!(SLIDER_BUFFERED, Color::white(0.34));
    assert_eq!(SLIDER_PLAYED, Color::white(0.98));
    assert_eq!(THUMB_PLACEHOLDER, Color::black(0.32));
    assert_eq!(WARM, Color::rgba(1.0, 0.76, 0.39, 1.0));
    assert_eq!(HONEY, Color::rgba(0.98, 0.59, 0.19, 1.0));
    assert_eq!(CREAM, Color::rgba(1.0, 0.92, 0.74, 1.0));
    assert_eq!(INK, Color::rgba(0.16, 0.09, 0.035, 1.0));
    assert_eq!(WARM_GLOW, Color::rgba(1.0, 0.53, 0.12, 0.24));
    assert_eq!(BUTTON_BG, Color::white(0.085));
    assert_eq!(BUTTON_BORDER, Color::white(0.16));
    assert_eq!(GLASS, Color::rgba(0.047, 0.055, 0.079, 0.68));
    assert_eq!(FLOATING_GLASS, Color::rgba(0.047, 0.055, 0.079, 0.78));
    assert_eq!(SHADOW_PAD, 16.0);
    assert_eq!(SHADOW_DROP, 4.0);
    assert_eq!(
        GLASS_LIGHT,
        [
            Color::white(0.16),
            Color::white(0.045),
            Color::white(0.0),
            Color::white(0.055),
        ]
    );
    assert_eq!(
        RIM,
        [
            Color::white(0.61),
            Color::white(0.26),
            Color::white(0.11),
            Color::white(0.30),
        ]
    );
    assert_eq!(
        TOP_SHADE,
        [
            Color::black(0.77),
            Color::black(0.64),
            Color::black(0.30),
            Color::black(0.0),
        ]
    );
    assert_eq!(AUDIO_CLIENT_W, 440);
    assert_eq!(AUDIO_CLIENT_H, 160);
    assert_eq!(AUDIO_MIN_W, 360);
    assert_eq!(AUDIO_PAD, 16.0);
    assert_eq!(AUDIO_BAR_H, 66.0);
    assert_eq!(AUDIO_BAR_RADIUS, 12.0);
    assert_eq!(AUDIO_BAR_PAD, 6.0);
    assert_eq!(AUDIO_BUTTON_SIZE, 32.0);
    assert_eq!(AUDIO_PLAY_SIZE, 36.0);
    assert_eq!(AUDIO_ICON_SIZE, 18.0);
    assert_eq!(AUDIO_PLAY_ICON_SIZE, 20.0);
    assert_eq!(AUDIO_GROUP_GAP, 4.0);
    assert_eq!(AUDIO_VOLUME_W, 48.0);
    assert_eq!(AUDIO_COVER_RADIUS, 10.0);
    assert_eq!(AUDIO_COVER_FRACTION, 0.40);
    assert_eq!(BAR_MAX_W, 960.0);
    assert_eq!(SEEK_MIN_W, 96.0);
    assert_eq!(BAR_FULL_MIN_W, 424.0);
    assert_eq!(AUDIO_WINDOW_DEFAULT_W, 660);
    assert_eq!(AUDIO_WINDOW_MIN_W, 432);
    assert_eq!(OSD_W, 760.0);
    assert_eq!(OSD_PILL_SLACK, 4.0);
    assert_eq!(ORIENT_SIZE, 64.0);
    assert_eq!(ORIENT_MARGIN, 16.0);
    assert_eq!(BAR_H, 60.0);
    assert_eq!(BAR_MARGIN, 16.0);
    assert_eq!(MEDALLION, Color::white(0.16));
    assert_eq!(BAR_PAD, 12.0);
    assert_eq!(BAR_GAP, 4.0);
    assert_eq!(BAR_COMPACT_W, 640.0);
    assert_eq!(BAR_NARROW_W, 432.0);
    assert_eq!(BAR_TINY_W, 308.0);
    assert_eq!(BAR_MIN_W, 176.0);
    assert_eq!(BUTTON_SIZE, 36.0);
    assert_eq!(PLAY_SIZE, 40.0);
    assert_eq!(TIME_W, 54.0);
    assert_eq!(TOTAL_W, 62.0);
    assert_eq!(VOLUME_W, 84.0);
    assert_eq!(SLIDER_HIT_H, 28.0);
    assert_eq!(SEEK_TRACK_H, 4.0);
    assert_eq!(SEEK_TRACK_HOVER_H, 6.0);
    assert_eq!(VOLUME_TRACK_H, 4.0);
    assert_eq!(KNOB_R, 6.0);
    assert_eq!(CHAPTER_GAP, 2.0);
    assert_eq!(BAR_BUTTON_GAP, 2.0);
    assert_eq!(BAR_GROUP_GAP, 8.0);
    assert_eq!(BAR_VOLUME_GAP, 4.0);
    assert_eq!(BAR_VOLUME_MIN_W, 8.0);
    assert_eq!(PROMPT_PAD_X, 16.0);
    assert_eq!(BAR_ICON_SIZE, 24.0);
    assert_eq!(BAR_VOLUME_W, 64.0);
    assert_eq!(BAR_KNOB_REST_R, 6.0);
    assert_eq!(BAR_KNOB_HOVER_R, 8.0);
    assert_eq!(BAR_TIME_PAD, 16.0);
    assert_eq!(TIME_BOX_H, 32.0);
    assert_eq!(BAR_ELAPSED_MIN_W, 36.0);
    assert_eq!(BAR_TOTAL_MIN_W, 40.0);
    assert_eq!(CC_UNDERLINE_W, 16.0);
    assert_eq!(CC_UNDERLINE_H, 2.0);
    assert_eq!(CC_UNDERLINE_OFFSET, 12.0);
    assert_eq!(PANEL_ICON_SIZE, 20.0);
    assert_eq!(BAR_SLIDE, 11.0);
    assert_eq!(ICON_SIZE, 16.0);
    assert_eq!(PLAY_ICON_SIZE, 20.0);
    assert_eq!(TOP_H, 96.0);
    assert_eq!(TOP_PAD_X, 24.0);
    assert_eq!(TOP_TITLE_Y, 13.0);
    assert_eq!(OSD_TOP, 20.0);
    assert_eq!(OSD_PILL_H, 44.0);
    assert_eq!(OSD_PAD_X, 20.0);
    assert_eq!(WORKING_H, 34.0);
    assert_eq!(WORKING_PAD_X, 12.0);
    assert_eq!(WORKING_SPINNER, 16.0);
    assert_eq!(WORKING_SPINNER_GAP, 8.0);
    assert_eq!(WORKING_SUBTITLE_CLEARANCE, 26.0);
    assert_eq!(WORKING_MIN_W, 200.0);
    assert_eq!(OSD_ICON, 14.0);
    assert_eq!(OSD_ICON_GAP, 10.0);
    assert_eq!(GLYPH_SURFACE, 128.0);
    assert_eq!(GLYPH_DIAMETER, 80.0);
    assert_eq!(GLYPH_ICON_SIZE, 30.0);
    assert_eq!(TOOLTIP_MAX_W, 232.0);
    assert_eq!(TOOLTIP_CAPTION_MAX_W, 320.0);
    assert_eq!(TOOLTIP_RADIUS, 18.0);
    assert_eq!(TOOLTIP_CAPTION_H, 32.0);
    assert_eq!(TOOLTIP_THUMB_W, 208.0);
    assert_eq!(TOOLTIP_THUMB_MAX_H, 118.0);
    assert_eq!(TOOLTIP_PAD, 7.0);
    assert_eq!(TOOLTIP_GAP, 14.0);
    assert_eq!(LANTERN_SIZE, 224.0);
    assert_eq!(LANTERN_TOP, 49.0);
    assert_eq!(LANTERN_BASE, 130.0);
    assert_eq!(EMPTY_W, 448.0);
    assert_eq!(EMPTY_H, 320.0);
    assert_eq!(EMPTY_BUTTON_W, 154.0);
    assert_eq!(EMPTY_BUTTON_H, 44.0);
    assert_eq!(PIP_W, 400.0);
    assert_eq!(PIP_MIN_W, 240.0);
    assert_eq!(PIP_MARGIN, 16.0);
    assert_eq!(PIP_BAR_H, 48.0);
    assert_eq!(PIP_BAR_MARGIN, 8.0);
    assert_eq!(PIP_BAR_MAX_W, 240.0);
    assert_eq!(PIP_BAR_PAD, 6.0);
    assert_eq!(PIP_EDGE, 8.0);
    assert_eq!(PIP_CORNER, 16.0);
    assert_eq!(SETTINGS_W, 360.0);
    assert_eq!(SETTINGS_BG, Color::rgba(0.045, 0.052, 0.073, 0.91));
    assert_eq!(SETTINGS_INSET, 12.0);
    assert_eq!(SETTINGS_RADIUS, 24.0);
    assert_eq!(CONTROL_RADIUS, 15.0);
    assert_eq!(SETTINGS_PAD, 24.0);
    assert_eq!(SETTINGS_HEADER_H, 76.0);
    assert_eq!(SETTINGS_ROW_H, 78.0);
    assert_eq!(SETTINGS_SWITCH_ROW_H, 64.0);
    assert_eq!(SETTINGS_CONTROL_H, 40.0);
    assert_eq!(SETTINGS_SLIDE, 30.0);
    assert_eq!(SETTINGS_FADE, Duration::from_millis(260));
    assert_eq!(SELECTED_BG, Color::white(0.22));
    assert_eq!(SWITCH_W, 46.0);
    assert_eq!(SWITCH_H, 26.0);
    assert_eq!(GEAR_W, 320.0);
    assert_eq!(GEAR_ROW_H, 44.0);
    assert_eq!(GEAR_PAD, 8.0);
    assert_eq!(GEAR_GAP, 12.0);
    assert_eq!(GEAR_RADIUS, 18.0);
    assert_eq!(GEAR_MAX_H_FRACTION, 0.70);
    assert_eq!(MIN_CLIENT_W, 480);
    assert_eq!(MIN_CLIENT_H, 270);
    assert_eq!(DEFAULT_CLIENT_W, 1280);
    assert_eq!(DEFAULT_CLIENT_H, 720);
    assert_eq!(FIT_FRACTION, 0.70);
    assert_eq!(HIDE_AFTER, Duration::from_millis(2000));
    assert_eq!(FADE_IN, Duration::from_millis(220));
    assert_eq!(FADE_OUT, Duration::from_millis(240));
    assert_eq!(HOVER_ANIM, Duration::from_millis(120));
    assert_eq!(OSD_FADE_IN, Duration::from_millis(150));
    assert_eq!(OSD_HOLD, Duration::from_millis(1000));
    assert_eq!(OSD_HOLD_LONG, Duration::from_millis(4000));
    assert_eq!(OSD_HOLD_NOTICE, Duration::from_millis(8000));
    assert_eq!(OSD_FADE_OUT, Duration::from_millis(250));
    assert_eq!(WORKING_FADE, Duration::from_millis(120));
    assert_eq!(WORKING_MIN_SHOW, Duration::from_millis(400));
    assert_eq!(GLYPH_ANIM, Duration::from_millis(260));
    assert_eq!(THUMB_DEBOUNCE, Duration::from_millis(80));
    assert_eq!(VOLUME_EXPAND, Duration::from_millis(150));
    assert_eq!(VOLUME_COLLAPSE, Duration::from_millis(400));
    assert_eq!(BAR_TOOLTIP_DELAY, Duration::from_millis(400));
    assert_eq!(SEEK_SETTLE, Duration::from_millis(1200));
    assert_eq!(FONT_BODY, 13.0);
    assert_eq!(FONT_SMALL, 12.0);
    assert_eq!(FONT_TITLE, 16.0);
    assert_eq!(FONT_OSD, 16.0);
    assert_eq!(FONT_EMPTY_NAME, 36.0);
}
