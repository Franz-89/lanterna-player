//! Subtitle styling and the bottom-margin conversion.

use super::*;

/// The subtitle border style mpv starts with, so turning the dark background off restores it exactly.
pub(super) struct SubStyle {
    pub(super) border: String,
    pub(super) back: Option<String>,
}

impl SubStyle {
    /// Dark box behind plain text subtitles when `background`, mpv's own style otherwise. ASS subtitles keep their
    /// own style: the ASS override stays at mpv's default ("scale").
    pub(super) fn apply(&self, mpv: &Mpv, background: bool) -> Result<()> {
        if background {
            mpv.set_property_string("sub-border-style", "background-box")?;
            mpv.set_property_string("sub-back-color", SUBTITLE_BACKGROUND)
        } else {
            mpv.set_property_string("sub-border-style", &self.border)?;
            match &self.back {
                Some(back) => mpv.set_property_string("sub-back-color", back),
                None => Ok(()),
            }
        }
    }
}

/// Semi-opaque black behind text subtitles (mpv colours are #AARRGGBB).
const SUBTITLE_BACKGROUND: &str = "#B0000000";

/// mpv's default bottom subtitle margin (`sub-margin-y`), in pixels of a 720-pixel-high window.
const DEFAULT_SUB_MARGIN_720: f64 = 22.0;

/// The `sub-pos` value (percent of the window height from the top, 100 = default) that lifts
/// subtitles so they clear an `inset_px` strip at the bottom of a window `window_height_px` high. An app
/// compares it with the last one it sent, so it posts only when the player would move the subtitles.
pub fn subtitle_pos_for_inset(inset_px: Option<u32>, window_height_px: u32) -> i64 {
    let Some(inset) = inset_px.filter(|_| window_height_px > 0) else {
        return 100;
    };
    let h = f64::from(window_height_px);
    let raise = f64::from(inset) - DEFAULT_SUB_MARGIN_720 * h / 720.0;
    if raise <= 0.0 {
        return 100;
    }
    (100.0 - (raise * 100.0 / h).ceil()).clamp(0.0, 100.0) as i64
}
