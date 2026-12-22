//! Bottom bar, title, on-screen display, working indicator, thumbnail and tooltip of the compositor.

use crate::controls::bottom_bar::BarMode;
use crate::controls::thumb::Image;
use crate::draw::Ui;
use crate::draw::gfx::Result;
use crate::draw::scene::Scene;
use crate::draw::{ThumbBitmap, TooltipView};
use crate::platform::util::Rect;
use crate::theme;
use lanterna_core::controls::notice::Severity;
use std::time::Instant;

pub(crate) struct Working {
    pub(crate) text: String,
    pub(crate) shown_at: Instant,
    pub(crate) frame_at: Instant,
    pub(crate) fade_in_at: Instant,
    pub(crate) fade_out_at: Option<Instant>,
}

impl Working {
    pub(crate) fn opacity(&self) -> f32 {
        let progress = |start| {
            (self.frame_at.saturating_duration_since(start).as_secs_f32()
                / theme::WORKING_FADE.as_secs_f32())
            .min(1.0)
        };
        self.fade_out_at
            .map_or(1.0, |at| 1.0 - progress(at))
            .min(progress(self.fade_in_at))
    }

    pub(crate) fn expired(&self, now: Instant) -> bool {
        self.fade_out_at
            .is_some_and(|at| now >= at + theme::WORKING_FADE)
    }
}

impl Ui {
    pub fn set_controls(&mut self, t: f32) -> Result<()> {
        self.controls_t = t.clamp(0.0, 1.0);
        self.layout_prompts();
        Ok(())
    }

    pub fn controls_t(&self) -> f32 {
        self.controls_t
    }

    pub fn volume_expand_t(&self) -> f32 {
        self.bar.volume_expand_t()
    }

    pub fn set_volume_expand(&mut self, t: f32) {
        if self.bar.set_volume_expand(t) {
            self.bar_dirty.set(true);
        }
    }

    pub fn draw_bar(&self) -> Result<()> {
        self.bar_dirty.set(true);
        Ok(())
    }

    pub fn set_title(&mut self, title: &str) -> Result<()> {
        if let Some(audio) = &self.audio
            && self.title != title
        {
            audio.dirty.set(true);
        }
        title.clone_into(&mut self.title);
        Ok(())
    }

    pub fn set_osd(&mut self, text: &str, severity: Severity) -> Result<()> {
        text.clone_into(&mut self.osd_text);
        self.osd_severity = severity;
        Ok(())
    }

    /// Sets the permanent status line (empty hides it). True when it changed.
    pub fn set_status(&mut self, text: &str) -> bool {
        if self.status == text {
            return false;
        }
        text.clone_into(&mut self.status);
        true
    }

    /// Sets the translation indicator, allowing a brief hold and fade when cleared.
    pub fn set_working(&mut self, text: Option<&str>) -> bool {
        let now = Instant::now();
        if self.working.as_ref().is_some_and(|w| w.expired(now)) {
            self.working = None;
            if text.is_none() {
                return true;
            }
        }
        match (&mut self.working, text) {
            (None, None) => false,
            (None, Some(text)) => {
                self.working = Some(Working {
                    text: text.into(),
                    shown_at: now,
                    frame_at: now,
                    fade_in_at: now,
                    fade_out_at: None,
                });
                true
            }
            (Some(w), Some(text)) => {
                let changed = w.text != text || w.fade_out_at.is_some();
                if w.fade_out_at.is_some_and(|at| w.frame_at >= at) {
                    w.fade_in_at = w.frame_at - theme::WORKING_FADE.mul_f32(w.opacity());
                }
                w.fade_out_at = None;
                if w.text != text {
                    text.clone_into(&mut w.text);
                }
                changed
            }
            (Some(w), None) => {
                if w.fade_out_at.is_some() {
                    return false;
                }
                w.fade_out_at = Some(now.max(w.fade_in_at + theme::WORKING_MIN_SHOW));
                true
            }
        }
    }

    pub fn working_visible(&self) -> bool {
        self.working.is_some() && self.working_area().is_some()
    }

    pub fn tick_working(&mut self) {
        if let Some(w) = &mut self.working {
            w.frame_at = Instant::now();
        }
    }

    pub(crate) fn working_area(&self) -> Option<Rect> {
        if self.empty_visible || self.audio.is_some() || self.bar.mode != BarMode::Timeline {
            return None;
        }
        let width = self.content_width_dip() - 2.0 * theme::SUBTITLE_BAR_GAP;
        let height = self.client_dip().1;
        let inset = if self.controls_t > 0.0 {
            self.bar_top_inset_px() as f32 / self.scale
        } else {
            theme::SUBTITLE_BAR_GAP
        };
        let y = height - inset - theme::WORKING_SUBTITLE_CLEARANCE - theme::WORKING_H;
        // Even with a lowered OSD over a long title, this strip stays below the OSD and compass.
        let top = theme::OSD_BELOW_TITLE_TOP + theme::OSD_PILL_H + theme::SUBTITLE_BAR_GAP;
        (width >= theme::WORKING_MIN_W && y >= top)
            .then(|| Rect::new(theme::SUBTITLE_BAR_GAP, y, width, theme::WORKING_H))
    }

    pub fn set_osd_opacity(&mut self, v: f32) -> Result<()> {
        self.osd_alpha = v;
        Ok(())
    }

    pub fn draw_glyph(&mut self, playing: bool) -> Result<()> {
        self.playing = playing;
        Ok(())
    }

    pub fn set_glyph_progress(&mut self, p: f32) -> Result<()> {
        self.glyph_progress = p;
        Ok(())
    }

    pub fn hide_glyph(&mut self) -> Result<()> {
        self.set_glyph_progress(1.0)
    }

    pub fn set_thumb_aspect(&mut self, w: u32, h: u32) {
        if w > 0 && h > 0 {
            self.thumb_aspect = w as f32 / h as f32;
            self.tooltip_dirty.set(true);
        }
    }

    pub fn set_thumb(&mut self, image: Option<&Image>) -> Result<()> {
        self.thumb = match image {
            Some(image) => {
                // The box takes the picture's own shape: an Insta360 thumbnail is a 16:9 piece of a
                // 2:1 video, and must not be stretched to the video's shape.
                self.set_thumb_aspect(image.width, image.height);
                let scene = match self.scene.get_mut() {
                    Some(scene) => scene,
                    slot => slot.insert(Scene::new(self.hwnd)?),
                };
                Some(ThumbBitmap::new(&scene.gfx, image)?)
            }
            _ => None,
        };
        self.tooltip_dirty.set(true);
        Ok(())
    }

    pub fn set_tooltip(&mut self, view: Option<TooltipView>) -> Result<()> {
        // Changing the cursor's x alone only moves the existing visual.
        if self
            .tooltip_view
            .as_ref()
            .map(|v| (&v.text, &v.chapter, v.with_thumb))
            != view.as_ref().map(|v| (&v.text, &v.chapter, v.with_thumb))
        {
            self.tooltip_dirty.set(true);
        }
        self.tooltip_view = view;
        Ok(())
    }
}
