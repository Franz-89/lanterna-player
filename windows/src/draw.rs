//! Retained-mode UI on DirectComposition: one visual (with its own surface) per panel.
//!
//! [`Ui`] owns the panels and knows how to draw and position them; *when* to do so is decided by
//! the application (`app.rs` and the feature folders). All geometry here is in device-independent pixels unless a name
//! ends in `_px`.

pub(crate) mod scene;

pub use lanterna_kit::{anim, gfx, icons, widgets};

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;

use lanterna_core::RecentEntry;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;

use self::gfx::{Gfx, Result};
use self::scene::Scene;
use self::widgets::{Kind, Widget, WidgetId};
use crate::audio_mode::layout as audio;
use crate::audio_mode::ui_audio::AudioView;
use crate::controls::bottom_bar::{BarMode, BarView, BottomBar, bar_width};
use crate::controls::thumb::Image;
use crate::controls::ui_bar::Working;
use crate::empty_state::empty;
use crate::panels::about::about_panel::AboutPanel;
use crate::panels::playlist::playlist_panel::PlaylistPanel;
use crate::panels::settings::settings_panel::{Row, SettingsPanel};
use crate::panels::shortcuts::shortcuts_panel::ShortcutsPanel;
use crate::platform::util::Rect;
use crate::series::prompts::{NextCard, Prompts, SkipPill};
use crate::theme;
use crate::view360::orient_sphere::OrientView;
use lanterna_kit::notice::Severity;

/// Content of the seek tooltip.
#[derive(Debug, Clone, PartialEq)]
pub struct TooltipView {
    pub text: String,
    /// Horizontal anchor in client pixels (the pointer position).
    pub anchor_px: f32,
    /// Reserve room for a thumbnail.
    pub with_thumb: bool,
}

pub(crate) struct ThumbBitmap {
    pub(crate) bitmap: ID2D1Bitmap,
    pub(crate) w: u32,
    pub(crate) h: u32,
}

impl ThumbBitmap {
    pub(crate) fn new(gfx: &Gfx, image: &Image) -> Result<Self> {
        let Image {
            width: w,
            height: h,
            bgra,
        } = image;
        let pitch = w * 4;
        Ok(Self {
            bitmap: gfx.bitmap_from_bgra(*w, *h, bgra, pitch)?,
            w: *w,
            h: *h,
        })
    }
}

/// The settings overlay while it is open or fading out.
pub struct SettingsUi {
    pub model: SettingsPanel,
    /// The About panel takes the place of the settings in the same overlay while it is shown.
    pub about: Option<AboutPanel>,
    /// So does the keyboard shortcuts panel, which is wider than the settings.
    pub shortcuts: Option<ShortcutsPanel>,
    pub playlist: Option<PlaylistPanel>,
    /// 0 hidden, 1 fully shown.
    pub(crate) t: f32,
}

/// Shape of the formatted duration string for caching measured bar time widths without
/// re-running DirectWrite layouts on every playback tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TimeShape {
    None,
    Minutes1,
    Minutes2,
    Hours(u8),
}

impl TimeShape {
    pub(crate) fn for_duration(dur: f64) -> Self {
        if !dur.is_finite() || dur <= 0.0 {
            return Self::None;
        }
        let secs = dur as u64;
        if secs < 600 {
            Self::Minutes1
        } else if secs < 3600 {
            Self::Minutes2
        } else {
            let mut hours = secs / 3600;
            let mut digits = 1u8;
            while hours >= 10 {
                hours /= 10;
                digits = digits.saturating_add(1);
            }
            Self::Hours(digits)
        }
    }

    fn probe(self, dur: f64) -> String {
        if self == Self::None {
            return "0:00:00".to_string();
        }
        let total = crate::platform::util::fmt_bar_time(dur);
        let zeros: String = total
            .chars()
            .map(|c| if c.is_ascii_digit() { '0' } else { c })
            .collect();
        format!(
            "{} / {total}",
            crate::strings::text_with(crate::strings::Key::RemainingTime, &[("time", &zeros)])
        )
    }
}

#[derive(Default)]
pub(crate) struct BarWidthCache {
    time: Option<(TimeShape, u64, u32, f32)>,
    chapter: Option<(String, u64, u32, f32)>,
}

impl BarWidthCache {
    pub(crate) fn time_width(
        &mut self,
        dur: f64,
        fonts_gen: u64,
        scale: f32,
        measure: impl FnOnce(&str) -> f32,
    ) -> f32 {
        let shape = TimeShape::for_duration(dur);
        let key = (shape, fonts_gen, scale.to_bits());
        if let Some((s, g, sc, w)) = self.time
            && (s, g, sc) == key
        {
            return w;
        }
        let w = measure(&shape.probe(dur)).ceil() + theme::BAR_TIME_PAD;
        self.time = Some((key.0, key.1, key.2, w));
        w
    }

    pub(crate) fn chapter_width(
        &mut self,
        name: Option<&str>,
        fonts_gen: u64,
        scale: f32,
        measure: impl FnOnce(&str) -> f32,
    ) -> Option<f32> {
        let name = name?;
        let scale_bits = scale.to_bits();
        if let Some((cached, g, sc, w)) = &self.chapter
            && cached == name
            && *g == fonts_gen
            && *sc == scale_bits
        {
            return Some(*w);
        }
        let w = measure(name).ceil() + theme::BAR_TIME_PAD;
        self.chapter = Some((name.to_string(), fonts_gen, scale_bits, w));
        Some(w)
    }
}

/// Layout and input work immediately. The device and all surfaces are created
/// on the UI thread, at the first commit that actually needs pixels.
pub struct Ui {
    pub(crate) hwnd: HWND,
    pub(crate) scene: RefCell<Option<Scene>>,
    pub(crate) scale: f32,
    pub(crate) client_px: (i32, i32),
    pub bar: BottomBar,
    pub(crate) fonts_gen: u64,
    pub(crate) bar_width_cache: BarWidthCache,
    pub empty_widgets: Vec<Widget>,
    pub(crate) recent_entries: Vec<RecentEntry>,
    pub(crate) recent_images: HashMap<(PathBuf, u64), Image>,
    pub(crate) recent_version: u64,
    pub(crate) controls_t: f32,
    pub(crate) empty_visible: bool,
    pub(crate) title: String,
    pub(crate) audio: Option<AudioView>,
    pub(crate) osd_text: String,
    pub(crate) osd_severity: Severity,
    pub(crate) osd_alpha: f32,
    /// Permanent line over the video while casting to a TV; empty otherwise.
    pub(crate) status: String,
    pub(crate) working: Option<Working>,
    pub(crate) playing: bool,
    pub(crate) glyph_progress: f32,
    pub(crate) thumb: Option<ThumbBitmap>,
    pub(crate) thumb_aspect: f32,
    pub(crate) tooltip_view: Option<TooltipView>,
    pub settings: Option<SettingsUi>,
    /// The 360 orient while the video is a sphere (and not in Picture-in-Picture).
    pub(crate) orient: Option<OrientView>,
    pub(crate) orient_hot: bool,
    /// The skip button and the next-episode card over the video.
    pub(crate) prompts: Prompts,
    /// The picture on the next-episode card.
    pub(crate) next_thumb: Option<ThumbBitmap>,
    // App::flush holds a shared reference while it batches these invalidations.
    pub(crate) bar_dirty: Cell<bool>,
    pub(crate) empty_dirty: Cell<bool>,
    pub(crate) settings_dirty: Cell<bool>,
    pub(crate) tooltip_dirty: Cell<bool>,
    pub(crate) orient_dirty: Cell<bool>,
}

impl Ui {
    pub fn new(hwnd: HWND, scale: f32, client_px: (i32, i32)) -> Result<Ui> {
        let mut ui = Ui {
            hwnd,
            scale,
            client_px,
            scene: RefCell::new(None),
            bar: BottomBar::new(),
            fonts_gen: 0,
            bar_width_cache: BarWidthCache::default(),
            empty_widgets: empty::widgets(),
            recent_entries: Vec::new(),
            recent_images: HashMap::new(),
            recent_version: 0,
            controls_t: 0.0,
            empty_visible: false,
            title: String::new(),
            audio: None,
            osd_text: String::new(),
            osd_severity: Severity::Info,
            osd_alpha: 0.0,
            status: String::new(),
            working: None,
            playing: false,
            glyph_progress: 1.0,
            thumb: None,
            thumb_aspect: 16.0 / 9.0,
            tooltip_view: None,
            settings: None,
            orient: None,
            orient_hot: false,
            prompts: Prompts::default(),
            next_thumb: None,
            orient_dirty: Cell::new(true),
            bar_dirty: Cell::new(true),
            empty_dirty: Cell::new(true),
            settings_dirty: Cell::new(true),
            tooltip_dirty: Cell::new(true),
        };
        ui.layout();
        Ok(ui)
    }

    pub fn client_dip(&self) -> (f32, f32) {
        (
            self.client_px.0 as f32 / self.scale,
            self.client_px.1 as f32 / self.scale,
        )
    }

    pub fn commit(&self) -> Result<()> {
        if self.client_px.0 <= 0 || self.client_px.1 <= 0 {
            return Ok(());
        }
        let mut slot = self.scene.borrow_mut();
        if slot.is_none() {
            // Loading and resume notifications only update the model. Empty/error
            // launches have no playback restart to wait for. Explicit settings
            // and scrubbing requests must also work during a slow open.
            if !crate::platform::timing::first_frame_done()
                && !self.empty_visible
                && self.settings.is_none()
                && self.tooltip_view.is_none()
                && self.audio.is_none()
            {
                return Ok(());
            }
            *slot = Some(Scene::new(self.hwnd)?);
        }
        if let Some(scene) = slot.as_mut() {
            scene.present(self)?;
        }
        Ok(())
    }

    pub fn set_geometry(&mut self, scale: f32, client_px: (i32, i32)) -> Result<()> {
        if scale != self.scale || client_px != self.client_px {
            self.scale = scale;
            self.client_px = client_px;
            self.layout();
            empty::layout_recent(
                &mut self.empty_widgets,
                &self.recent_entries,
                (client_px.0 as f32 / scale, client_px.1 as f32 / scale),
            );
            self.empty_dirty.set(true);
            if let Some(audio) = &self.audio {
                audio.dirty.set(true);
            }
        }
        Ok(())
    }

    /// Width in pixels of the video area left of the settings overlay while it is open (or
    /// animating): the bar, tooltip and centred feedback lay out within it.
    pub fn content_width_px(&self) -> f32 {
        let full = self.client_px.0 as f32;
        if matches!(self.bar.mode, BarMode::Pip | BarMode::Audio) {
            return full;
        }
        // The wide shortcuts panel covers the video instead of squeezing it.
        let reserve = if self.shortcuts_ref().is_some() {
            0.0
        } else {
            (self.overlay_width() + theme::SETTINGS_INSET) * self.scale * self.settings_t()
        };
        (full - reserve).max(0.0)
    }

    /// Same as [`Ui::content_width_px`], in dip.
    pub fn content_width_dip(&self) -> f32 {
        self.content_width_px() / self.scale
    }

    pub(crate) fn layout(&mut self) {
        let mut width = if self.bar.mode == BarMode::Audio {
            let (w, h) = self.client_dip();
            (w - 3.0 * theme::AUDIO_PAD - audio::cover_side(h)).max(0.0)
        } else {
            bar_width(self.content_width_dip(), self.bar.mode)
        };
        if self.bar.mode == BarMode::Full && self.settings_t() > 0.0 {
            width = width
                .max(theme::BAR_TWO_ROW_MIN_W.min(bar_width(self.client_dip().0, self.bar.mode)));
        }
        self.bar.set_width(width);
        self.layout_prompts();
        self.bar_dirty.set(true);
        self.tooltip_dirty.set(true);
    }

    /// The shadow is outside the interactive rectangle shared with UI Automation.
    pub fn bar_rect_px(&self) -> Rect {
        let s = self.scale;
        let w = self.bar.width * s;
        let x = if self.bar.mode == BarMode::Audio {
            self.client_px.0 as f32 - theme::AUDIO_PAD * s - w
        } else {
            (self.content_width_px() - w) / 2.0
        };
        Rect::new(
            x.round().max(0.0),
            (self.client_px.1 as f32 - (self.bar.mode.margin() + self.bar.mode.height()) * s)
                .round(),
            w,
            self.bar.mode.height() * s,
        )
    }

    pub fn client_px(&self) -> (i32, i32) {
        self.client_px
    }

    /// Distance in pixels from the bottom of the window to a little above the bar's top edge: the
    /// strip subtitles must stay out of while the bar is shown.
    pub fn bar_top_inset_px(&self) -> u32 {
        let top = self.bar_rect_px().y;
        let gap = theme::SUBTITLE_BAR_GAP * self.scale;
        (self.client_px.1 as f32 - top + gap).round().max(0.0) as u32
    }

    pub fn refresh_language(&mut self, rows: Vec<Row>) -> Result<()> {
        if let Some(Widget {
            kind: Kind::TextButton { label },
            ..
        }) = self.widget_mut(WidgetId::OpenFile)
        {
            *label = crate::strings::open_file();
        }
        if let Some(settings) = &mut self.settings {
            settings.model.set_rows(rows);
        }
        if let Some(audio) = &self.audio {
            audio.dirty.set(true);
        }
        self.orient_dirty.set(true);
        self.tooltip_dirty.set(true);
        self.fonts_gen = self.fonts_gen.wrapping_add(1);
        if let Some(scene) = self.scene.get_mut() {
            scene.refresh_text_formats()?;
        }
        Ok(())
    }

    /// Width of the overlay in dip: the settings width, or the shortcuts panel's own.
    pub fn overlay_width(&self) -> f32 {
        self.settings.as_ref().map_or(theme::SETTINGS_W, |s| {
            s.shortcuts
                .as_ref()
                .map(|p| p.width)
                .or_else(|| s.playlist.as_ref().map(|p| p.width))
                .unwrap_or(theme::SETTINGS_W)
        })
    }

    /// Shows, changes or removes the skip button.
    pub(crate) fn set_skip(&mut self, pill: Option<SkipPill>) {
        self.prompts.skip = pill;
        self.layout_prompts();
    }

    /// Shows, changes or removes the next-episode card.
    pub(crate) fn set_next_card(&mut self, card: Option<NextCard>) {
        if card.is_none() {
            self.next_thumb = None;
        }
        self.prompts.next = card;
        self.layout_prompts();
    }

    /// Puts the picture of the next episode on the card.
    pub(crate) fn set_next_thumb(&mut self, image: &Image) -> Result<()> {
        let scene = match self.scene.get_mut() {
            Some(scene) => scene,
            slot => slot.insert(Scene::new(self.hwnd)?),
        };
        self.next_thumb = Some(ThumbBitmap::new(&scene.gfx, image)?);
        Ok(())
    }

    pub(crate) fn clear_prompts(&mut self) {
        self.next_thumb = None;
        self.prompts = Prompts::default();
    }

    /// Places the prompts above the controls at the right of the video.
    pub(crate) fn layout_prompts(&mut self) {
        let client = self.client_dip();
        let width = self.content_width_dip();
        let gap = self.bar.mode.margin() + self.bar.mode.height();
        self.prompts.layout(client, width, gap);
    }

    /// Widgets of the bar, of the empty state or of the prompts, by id.
    pub fn widget_mut(&mut self, id: WidgetId) -> Option<&mut Widget> {
        if id.is_prompt() {
            self.prompts.widget_mut(id)
        } else if id.is_empty_state() {
            self.empty_widgets.iter_mut().find(|w| w.id == id)
        } else {
            self.bar.widget_mut(id)
        }
    }

    pub fn apply_bar_view(&mut self, v: &BarView, measure: bool) -> bool {
        let dur = v.duration.max(0.0);
        let (time_w, chapter_w) = if measure && let Some(scene) = self.scene.borrow().as_ref() {
            let f = &scene.gfx.fonts;
            let tw = Some(
                self.bar_width_cache
                    .time_width(dur, self.fonts_gen, self.scale, |s| f.measure(s, &f.time)),
            );
            let cw = self.bar_width_cache.chapter_width(
                v.chapter_name.as_deref(),
                self.fonts_gen,
                self.scale,
                |s| f.measure(s, &f.chapter),
            );
            (tw, cw)
        } else {
            (None, None)
        };
        self.bar.apply_view_with_widths(v, time_w, chapter_w)
            || (self.scene.borrow().is_none() && crate::platform::timing::first_frame_done())
    }

    /// Hit test in client pixels for the bar (when `bar_active`) and the empty state (when `empty_active`).
    pub fn hit(
        &self,
        x_px: i32,
        y_px: i32,
        bar_active: bool,
        empty_active: bool,
    ) -> Option<WidgetId> {
        let s = self.scale;
        let (x, y) = (x_px as f32, y_px as f32);
        if let Some(id) = self.prompts.hit(x / s, y / s) {
            return Some(id);
        }
        if bar_active {
            let r = self.bar_rect_px();
            if r.contains(x, y) {
                return self.bar.hit((x - r.x) / s, (y - r.y) / s);
            }
        }
        if empty_active {
            let r = self.empty_rect_px();
            return widgets::hit_test(
                &self.empty_widgets,
                (x - r.x) / s,
                (y - r.y) / s,
                theme::SLIDER_HIT_H,
            );
        }
        None
    }

    /// True when the pixel lies on a prompt (a click there is not a click on the video).
    pub fn over_prompt(&self, x_px: i32, y_px: i32) -> bool {
        self.prompts
            .covers(x_px as f32 / self.scale, y_px as f32 / self.scale)
    }

    /// True when the pixel lies on the bar surface (also on its padding), for click swallowing.
    pub fn over_bar(&self, x_px: i32, y_px: i32) -> bool {
        self.bar_rect_px().contains(x_px as f32, y_px as f32)
    }

    /// Converts a client x in pixels to a panel-local dip x of the bar.
    pub fn bar_local_x(&self, x_px: i32) -> f32 {
        (x_px as f32 - self.bar_rect_px().x) / self.scale
    }
}

#[cfg(test)]
mod tests;
