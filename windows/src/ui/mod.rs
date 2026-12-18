//! Retained-mode UI on DirectComposition: one visual (with its own surface) per panel.
//!
//! [`Ui`] owns the panels and knows how to draw and position them; *when* to do so is decided by
//! the application (`app.rs`). All geometry here is in device-independent pixels unless a name
//! ends in `_px`.

mod audio;
pub mod bottom_bar;
pub mod orient_sphere;
pub mod empty;
mod scene;
pub mod settings_panel;
pub mod about_panel;
pub mod shortcuts_panel;
pub mod playlist_panel;
pub mod thumb;

pub use lanterna_kit::{anim, gfx, widgets};

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use lanterna_core::RecentEntry;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;

use self::bottom_bar::{BarMode, BarView, BottomBar, bar_width};
use self::orient_sphere::OrientView;
use self::gfx::{Gfx, Result};
use self::scene::Scene;
use self::about_panel::AboutPanel;
use self::settings_panel::{Part, Row, SettingsPanel};
use self::shortcuts_panel::ShortcutsPanel;
use self::playlist_panel::PlaylistPanel;
use self::thumb::{CoverArt, Image};
use self::widgets::{Kind, Widget, WidgetId};
use crate::theme;
use lanterna_kit::notice::Severity;
use crate::util::Rect;

/// Content of the seek tooltip.
#[derive(Debug, Clone, PartialEq)]
pub struct TooltipView {
    pub text: String,
    /// Horizontal anchor in client pixels (the pointer position).
    pub anchor_px: f32,
    /// Reserve room for a thumbnail.
    pub with_thumb: bool,
}

struct ThumbBitmap {
    bitmap: ID2D1Bitmap,
    w: u32,
    h: u32,
}

impl ThumbBitmap {
    fn new(gfx: &Gfx, image: &Image) -> Result<Self> {
        let Image { width: w, height: h, bgra } = image;
        let pitch = w * 4;
        Ok(Self { bitmap: gfx.bitmap_from_bgra(*w, *h, bgra, pitch)?, w: *w, h: *h })
    }
}

#[derive(Default)]
struct AudioView {
    details: String,
    cover: Option<Arc<CoverArt>>,
    dirty: Cell<bool>,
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
    t: f32,
}

struct Working {
    text: String,
    shown_at: Instant,
    frame_at: Instant,
    fade_in_at: Instant,
    fade_out_at: Option<Instant>,
}

impl Working {
    fn opacity(&self) -> f32 {
        let progress = |start| {
            (self.frame_at.saturating_duration_since(start).as_secs_f32() / theme::WORKING_FADE.as_secs_f32()).min(1.0)
        };
        self.fade_out_at.map_or(1.0, |at| 1.0 - progress(at)).min(progress(self.fade_in_at))
    }

    fn expired(&self, now: Instant) -> bool {
        self.fade_out_at.is_some_and(|at| now >= at + theme::WORKING_FADE)
    }
}

/// Layout and input work immediately. The device and all surfaces are created
/// on the UI thread, at the first commit that actually needs pixels.
pub struct Ui {
    hwnd: HWND,
    scene: RefCell<Option<Scene>>,
    scale: f32,
    client_px: (i32, i32),
    pub bar: BottomBar,
    pub empty_widgets: Vec<Widget>,
    recent_entries: Vec<RecentEntry>,
    recent_images: HashMap<(PathBuf, u64), Image>,
    recent_version: u64,
    controls_t: f32,
    empty_visible: bool,
    title: String,
    audio: Option<AudioView>,
    osd_text: String,
    osd_severity: Severity,
    osd_alpha: f32,
    /// Permanent line over the video while casting to a TV; empty otherwise.
    status: String,
    working: Option<Working>,
    playing: bool,
    glyph_progress: f32,
    thumb: Option<ThumbBitmap>,
    thumb_aspect: f32,
    tooltip_view: Option<TooltipView>,
    pub settings: Option<SettingsUi>,
    /// The 360 orient while the video is a sphere (and not in Picture-in-Picture).
    orient: Option<OrientView>,
    orient_hot: bool,
    // App::flush holds a shared reference while it batches these invalidations.
    bar_dirty: Cell<bool>,
    empty_dirty: Cell<bool>,
    settings_dirty: Cell<bool>,
    tooltip_dirty: Cell<bool>,
    orient_dirty: Cell<bool>,
}

impl Ui {
    pub fn new(hwnd: HWND, scale: f32, client_px: (i32, i32)) -> Result<Ui> {
        let mut ui = Ui {
            hwnd, scale, client_px, scene: RefCell::new(None),
            bar: BottomBar::new(), empty_widgets: empty::widgets(),
            recent_entries: Vec::new(), recent_images: HashMap::new(), recent_version: 0,
            controls_t: 0.0, empty_visible: false, title: String::new(), audio: None,
            osd_text: String::new(), osd_severity: Severity::Info, osd_alpha: 0.0, status: String::new(), working: None, playing: false, glyph_progress: 1.0,
            thumb: None, thumb_aspect: 16.0 / 9.0, tooltip_view: None, settings: None,
            orient: None, orient_hot: false, orient_dirty: Cell::new(true),
            bar_dirty: Cell::new(true), empty_dirty: Cell::new(true),
            settings_dirty: Cell::new(true), tooltip_dirty: Cell::new(true),
        };
        ui.layout();
        Ok(ui)
    }

    pub fn client_dip(&self) -> (f32, f32) {
        (self.client_px.0 as f32 / self.scale, self.client_px.1 as f32 / self.scale)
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
            if !crate::timing::first_frame_done() && !self.empty_visible
                && self.settings.is_none() && self.tooltip_view.is_none() && self.audio.is_none()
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
            empty::layout_recent(&mut self.empty_widgets, &self.recent_entries, (client_px.0 as f32 / scale, client_px.1 as f32 / scale));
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

    fn layout(&mut self) {
        let mut width = if self.bar.mode == BarMode::Audio {
            let (w, h) = self.client_dip();
            (w - 3.0 * theme::AUDIO_PAD - audio::cover_side(h)).max(0.0)
        } else {
            bar_width(self.content_width_dip(), self.bar.mode)
        };
        if self.bar.mode == BarMode::Full && self.settings_t() > 0.0 {
            width = width.max(theme::BAR_MIN_W.min(bar_width(self.client_dip().0, self.bar.mode)));
        }
        self.bar.set_width(width);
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
            (self.client_px.1 as f32 - (self.bar.mode.margin() + self.bar.mode.height()) * s).round(),
            w, self.bar.mode.height() * s,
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

    pub fn set_pip(&mut self, on: bool) -> Result<()> {
        let mode = if on { BarMode::Pip } else { BarMode::Full };
        if self.bar.mode != mode {
            self.bar.set_mode(mode);
            self.layout();
        }
        Ok(())
    }

    pub fn set_audio_mode(&mut self, on: bool, compact: bool) {
        let mode = if on && compact { BarMode::Audio } else { BarMode::Full };
        if self.audio.is_some() == on && (!on || self.bar.mode == mode) {
            return;
        }
        self.audio = on.then(|| self.audio.take().unwrap_or_default());
        if let Some(audio) = &self.audio {
            audio.dirty.set(true);
        }
        self.bar.set_mode(mode);
        self.layout();
    }

    pub fn set_audio_details(&mut self, details: &str) {
        if let Some(audio) = &mut self.audio
            && audio.details != details
        {
            details.clone_into(&mut audio.details);
            audio.dirty.set(true);
        }
    }

    pub fn set_audio_cover(&mut self, cover: Option<Arc<CoverArt>>) {
        if let Some(audio) = &mut self.audio {
            audio.cover = cover;
            audio.dirty.set(true);
        }
    }

    fn audio_layout(&self) -> Option<audio::Layout> {
        let audio = self.audio.as_ref()?;
        Some(audio::Layout::new(self.client_dip(), self.bar.mode == BarMode::Audio, !audio.details.is_empty()))
    }

    /// Audio labels and their client-pixel bounds.
    pub fn audio_label(&self, details: bool) -> Option<(&str, Rect)> {
        let layout = self.audio_layout()?;
        let (text, r) = if details {
            (&self.audio.as_ref()?.details, layout.details?)
        } else {
            (&self.title, layout.title)
        };
        let s = self.scale;
        (!text.is_empty()).then_some((text, Rect::new((layout.bounds.x + r.x) * s, (layout.bounds.y + r.y) * s, r.w * s, r.h * s)))
    }

    /// Shows the orient at this view, or hides it (`None`). True when the picture changed.
    pub fn set_orient(&mut self, view: Option<OrientView>) -> bool {
        if self.orient == view {
            return false;
        }
        self.orient = view;
        if view.is_none() {
            self.orient_hot = false;
        }
        self.orient_dirty.set(true);
        true
    }

    pub fn orient_view(&self) -> Option<OrientView> {
        self.orient
    }

    pub fn set_orient_hot(&mut self, hot: bool) -> bool {
        let hot = hot && self.orient.is_some();
        if self.orient_hot == hot {
            return false;
        }
        self.orient_hot = hot;
        self.orient_dirty.set(true);
        true
    }

    /// Where the orientation sphere sits, in client pixels: the top right of the video area.
    pub fn orient_rect_px(&self) -> Rect {
        orient_sphere::rect_px(self.content_width_px(), self.scale)
    }

    /// True when the pixel lies on the sphere (which exists only while a 360 video is shown).
    pub fn over_orient(&self, x_px: i32, y_px: i32) -> bool {
        self.orient.is_some() && orient_sphere::hit(self.orient_rect_px(), x_px, y_px)
    }

    pub fn set_controls(&mut self, t: f32) -> Result<()> {
        self.controls_t = t.clamp(0.0, 1.0);
        Ok(())
    }

    pub fn controls_t(&self) -> f32 {
        self.controls_t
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

    pub fn draw_empty(&self) -> Result<()> {
        self.empty_dirty.set(true);
        Ok(())
    }

    /// The Continue watching rows that fit in the window.
    pub fn shown_recent(&self) -> &[RecentEntry] {
        &self.recent_entries[..empty::visible_rows(self.client_dip(), self.recent_entries.len())]
    }

    pub fn empty_rect_px(&self) -> Rect {
        let (w, h) = empty::size(self.client_dip(), self.shown_recent().len());
        let (w, h) = (w * self.scale, h * self.scale);
        Rect::new((self.client_px.0 as f32 - w) / 2.0, (self.client_px.1 as f32 - h) / 2.0, w, h)
    }

    /// Takes the rows to show and returns the thumbnails to produce: `(file, position)`.
    pub fn set_recent(&mut self, entries: &[RecentEntry]) -> Vec<(PathBuf, f64)> {
        if self.recent_entries == entries {
            return Vec::new();
        }
        self.recent_entries = entries.to_vec();
        self.recent_version = self.recent_version.wrapping_add(1);
        let client = self.client_dip();
        empty::layout_recent(&mut self.empty_widgets, entries, client);
        self.empty_dirty.set(true);
        self.recent_images.retain(|key, _| entries.iter().any(|e| empty::thumb_key(e) == *key));
        entries.iter().filter(|e| !self.recent_images.contains_key(&empty::thumb_key(e)))
            .map(|e| (e.path.clone(), empty::resume_position(e).unwrap_or(0.0))).collect()
    }

    pub fn set_recent_images(&mut self, images: Vec<(PathBuf, f64, Image)>) {
        let wanted: Vec<_> = self.recent_entries.iter().map(empty::thumb_key).collect();
        self.recent_images.extend(images.into_iter()
            .map(|(path, position, image)| ((path, position.to_bits()), image))
            .filter(|(key, _)| wanted.contains(key)));
        self.recent_version = self.recent_version.wrapping_add(1);
        self.empty_dirty.set(true);
    }

    pub fn refresh_language(&mut self, rows: Vec<Row>) -> Result<()> {
        if let Some(Widget { kind: Kind::TextButton { label }, .. }) = self.widget_mut(WidgetId::OpenFile) {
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
        if let Some(scene) = self.scene.get_mut() {
            scene.refresh_text_formats()?;
        }
        Ok(())
    }

    pub fn set_empty_visible(&mut self, visible: bool) -> Result<()> {
        if visible && !self.empty_visible {
            self.empty_dirty.set(true);
        }
        self.empty_visible = visible;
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
                self.working = Some(Working { text: text.into(), shown_at: now, frame_at: now, fade_in_at: now, fade_out_at: None });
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

    fn working_area(&self) -> Option<Rect> {
        if self.empty_visible || self.audio.is_some() || self.bar.mode != BarMode::Full {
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
        if self.tooltip_view.as_ref().map(|v| (&v.text, v.with_thumb))
            != view.as_ref().map(|v| (&v.text, v.with_thumb))
        {
            self.tooltip_dirty.set(true);
        }
        self.tooltip_view = view;
        Ok(())
    }

    pub fn settings_open(&self) -> bool {
        self.settings.is_some()
    }

    pub fn open_settings(&mut self, rows: Vec<Row>) -> Result<()> {
        let height = self.settings_rect_px().h / self.scale;
        let t = self.settings_t();
        let before = self.content_width_px();
        self.settings = Some(SettingsUi {
            model: SettingsPanel::new(rows, height),
            about: None,
            shortcuts: None,
            playlist: None,
            t,
        });
        if self.content_width_px() != before {
            self.layout();
        }
        self.draw_settings()
    }

    pub fn close_settings(&mut self) -> Result<()> {
        let before = self.content_width_px();
        self.settings = None;
        if self.content_width_px() != before {
            self.layout();
        }
        Ok(())
    }

    pub fn settings_t(&self) -> f32 {
        self.settings.as_ref().map_or(0.0, |s| s.t)
    }

    pub fn set_settings_t(&mut self, t: f32) -> Result<()> {
        let before = self.content_width_px();
        if let Some(s) = self.settings.as_mut() {
            s.t = t.clamp(0.0, 1.0);
        }
        if self.content_width_px() != before {
            self.layout();
        }
        Ok(())
    }

    pub fn draw_settings(&self) -> Result<()> {
        self.settings_dirty.set(true);
        Ok(())
    }

    pub fn sync_settings_height(&mut self) {
        let before = self.content_width_px();
        let h = self.settings_rect_px().h / self.scale;
        let playlist_w = PlaylistPanel::width_for(self.client_dip().0);
        if let Some(s) = self.settings.as_mut() {
            s.model.set_height(h);
            if let Some(a) = s.about.as_mut() {
                a.set_height(h);
            }
            if let Some(p) = s.playlist.as_mut() {
                p.set_size(playlist_w, h);
            }
        }
        let w = self.shortcuts_width();
        if let Some(p) = self.settings.as_mut().and_then(|s| s.shortcuts.as_mut()) {
            p.set_size(w, h);
        }
        if self.content_width_px() != before {
            self.layout();
        }
    }

    /// Shows the About panel in the overlay (replacing the settings if they are shown).
    pub fn open_about(&mut self, components: Vec<about_panel::Component>, has_licences: bool, has_notices: bool) -> Result<()> {
        let height = self.settings_rect_px().h / self.scale;
        let panel = AboutPanel::new(components, has_licences, has_notices, height);
        let t = self.settings_t();
        let before = self.content_width_px();
        match self.settings.as_mut() {
            Some(s) => {
                s.about = Some(panel);
                s.shortcuts = None;
                s.playlist = None;
            }
            None => {
                self.settings = Some(SettingsUi {
                    model: SettingsPanel::new(Vec::new(), height),
                    about: Some(panel),
                    shortcuts: None,
                    playlist: None,
                    t,
                })
            }
        }
        if self.content_width_px() != before {
            self.layout();
        }
        self.draw_settings()
    }

    /// Width of the shortcuts panel for the current window, in dip.
    fn shortcuts_width(&self) -> f32 {
        ShortcutsPanel::width_for(self.client_dip().0)
    }

    pub fn shortcuts_ref(&self) -> Option<&ShortcutsPanel> {
        self.settings.as_ref()?.shortcuts.as_ref()
    }

    /// Shows the shortcuts panel in the overlay (replacing the settings or the About panel if shown). It is
    /// built here, on first use, so that the startup path never pays for it.
    pub fn open_shortcuts(&mut self) -> Result<()> {
        let height = self.settings_rect_px().h / self.scale;
        // The widths come from DirectWrite, once, so the long texts of other languages fit.
        let fonts = gfx::Fonts::new()?;
        let measure = |t: &str, face| match face {
            shortcuts_panel::Face::Cap => fonts.measure(t, &fonts.button),
            shortcuts_panel::Face::Desc => fonts.measure(t, &fonts.note),
        };
        let panel = ShortcutsPanel::new(self.shortcuts_width(), height, &measure);
        let t = self.settings_t();
        let before = self.content_width_px();
        match self.settings.as_mut() {
            Some(s) => {
                s.about = None;
                s.shortcuts = Some(panel);
                s.playlist = None;
            }
            None => {
                self.settings = Some(SettingsUi {
                    model: SettingsPanel::new(Vec::new(), height),
                    about: None,
                    shortcuts: Some(panel),
                    playlist: None,
                    t,
                })
            }
        }
        if self.content_width_px() != before {
            self.layout();
        }
        self.draw_settings()
    }

    pub fn shortcuts_mut(&mut self) -> Option<&mut ShortcutsPanel> {
        self.settings.as_mut().and_then(|s| s.shortcuts.as_mut())
    }

    /// What lies under a client-pixel point while the shortcuts panel is shown: `None` outside the panel.
    pub fn shortcuts_hit(&self, x_px: i32, y_px: i32) -> Option<Option<shortcuts_panel::Part>> {
        let p = self.shortcuts_ref()?;
        let r = self.settings_rect_px();
        if !r.contains(x_px as f32, y_px as f32) {
            return None;
        }
        Some(p.hit(
            (x_px as f32 - r.x) / self.scale,
            (y_px as f32 - r.y) / self.scale,
        ))
    }

    /// Width of the overlay in dip: the settings width, or the shortcuts panel's own.
    pub fn overlay_width(&self) -> f32 {
        self.settings.as_ref().map_or(theme::SETTINGS_W, |s| {
            s.shortcuts.as_ref().map(|p| p.width).or_else(|| s.playlist.as_ref().map(|p| p.width)).unwrap_or(theme::SETTINGS_W)
        })
    }

    pub fn open_playlist(&mut self, paths: Vec<std::path::PathBuf>, current: usize) -> Result<()> {
        let height = self.settings_rect_px().h / self.scale;
        let width = PlaylistPanel::width_for(self.client_dip().0);
        let panel = PlaylistPanel::new(width, height, paths, current);
        let t = self.settings_t();
        let before = self.content_width_px();
        self.settings = Some(SettingsUi {
            model: SettingsPanel::new(Vec::new(), height), about: None, shortcuts: None, playlist: Some(panel), t,
        });
        if self.content_width_px() != before {
            self.layout();
        }
        self.draw_settings()
    }

    pub fn playlist_ref(&self) -> Option<&PlaylistPanel> {
        self.settings.as_ref()?.playlist.as_ref()
    }

    pub fn playlist_mut(&mut self) -> Option<&mut PlaylistPanel> {
        self.settings.as_mut()?.playlist.as_mut()
    }

    pub fn playlist_hit(&self, x_px: i32, y_px: i32) -> Option<Option<playlist_panel::Part>> {
        let panel = self.playlist_ref()?;
        let r = self.settings_rect_px();
        let (x, y) = (x_px as f32, y_px as f32);
        r.contains(x, y).then(|| panel.hit((x - r.x) / self.scale, (y - r.y) / self.scale))
    }

    pub fn about_mut(&mut self) -> Option<&mut AboutPanel> {
        self.settings.as_mut().and_then(|s| s.about.as_mut())
    }

    /// What lies under a client-pixel point while the About panel is shown: `None` outside the panel.
    pub fn about_hit(&self, x_px: i32, y_px: i32) -> Option<Option<about_panel::Part>> {
        let a = self.settings.as_ref()?.about.as_ref()?;
        let r = self.settings_rect_px();
        if !r.contains(x_px as f32, y_px as f32) {
            return None;
        }
        Some(a.hit((x_px as f32 - r.x) / self.scale, (y_px as f32 - r.y) / self.scale))
    }

    /// Panel-local rectangle (dip) converted to client pixels.
    pub fn about_local_to_px(&self, r: Rect) -> Rect {
        let origin = self.settings_rect_px();
        let k = self.scale;
        Rect::new(origin.x + r.x * k, origin.y + r.y * k, r.w * k, r.h * k)
    }

    /// Where the overlay sits when fully shown, in client pixels.
    pub fn settings_rect_px(&self) -> Rect {
        let w = self.overlay_width() * self.scale;
        let inset = (theme::SETTINGS_INSET * self.scale).round();
        Rect::new((self.client_px.0 as f32 - w - inset).round(), inset, w, (self.client_px.1 as f32 - 2.0 * inset).max(0.0))
    }

    /// What lies under a client-pixel point while the overlay is open: `None` outside the panel.
    pub fn settings_hit(&self, x_px: i32, y_px: i32) -> Option<Option<Part>> {
        let s = self.settings.as_ref()?;
        let r = self.settings_rect_px();
        if !r.contains(x_px as f32, y_px as f32) {
            return None;
        }
        Some(s.model.hit((x_px as f32 - r.x) / self.scale, (y_px as f32 - r.y) / self.scale))
    }

    /// Panel-local rectangle of a part, converted to client pixels.
    #[cfg(test)]
    pub fn settings_part_rect_px(&self, part: Part) -> Option<Rect> {
        let s = self.settings.as_ref()?;
        let origin = self.settings_rect_px();
        let r = s.model.parts().into_iter().find(|(p, _)| *p == part)?.1;
        let k = self.scale;
        Some(Rect::new(origin.x + r.x * k, origin.y + r.y * k, r.w * k, r.h * k))
    }

    // ---- widget helpers

    /// Widgets of the bar or of the empty state, by id.
    pub fn widget_mut(&mut self, id: WidgetId) -> Option<&mut Widget> {
        if id.is_empty_state() { self.empty_widgets.iter_mut().find(|w| w.id == id) } else { self.bar.widget_mut(id) }
    }

    pub fn apply_bar_view(&mut self, v: &BarView) -> bool {
        self.bar.apply_view(v) || (self.scene.borrow().is_none() && crate::timing::first_frame_done())
    }

    /// Hit test in client pixels for the bar (when `bar_active`) and the empty state (when `empty_active`).
    pub fn hit(&self, x_px: i32, y_px: i32, bar_active: bool, empty_active: bool) -> Option<WidgetId> {
        let s = self.scale;
        let (x, y) = (x_px as f32, y_px as f32);
        if bar_active {
            let r = self.bar_rect_px();
            if r.contains(x, y) {
                return self.bar.hit((x - r.x) / s, (y - r.y) / s);
            }
        }
        if empty_active {
            let r = self.empty_rect_px();
            return widgets::hit_test(&self.empty_widgets, (x - r.x) / s, (y - r.y) / s, theme::SLIDER_HIT_H);
        }
        None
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
mod tests {
    use super::*;
    use crate::strings::{self, Lang};
    use lanterna_core::Settings;

    #[test]
    fn language_refresh_keeps_the_open_panel_and_replaces_the_button_label() {
        let mut ui = Ui::new(HWND::default(), 1.0, (800, 350)).unwrap();
        let settings = Settings { audio_languages: vec!["fr".into()], ..Settings::default() };
        ui.open_settings(settings_panel::rows_for(&settings, true)).unwrap();
        ui.set_settings_t(1.0).unwrap();
        let model = &mut ui.settings.as_mut().unwrap().model;
        model.focus = settings_panel::Stop::Row(2);
        model.scroll_by(40.0);
        let scroll = model.scroll;
        ui.empty_widgets[0].hover_t = 0.5;

        strings::set_language(Lang::De);
        ui.refresh_language(settings_panel::rows_for(&settings, true)).unwrap();

        assert_eq!(ui.settings_t(), 1.0);
        let model = &ui.settings.as_ref().unwrap().model;
        assert_eq!(model.scroll, scroll);
        assert_eq!(model.focus, settings_panel::Stop::Row(2));
        let audio = model.rows.iter().find(|row| row.id == settings_panel::RowId::AudioLanguage).unwrap();
        assert_eq!(audio.selected_label(), "Französisch");
        assert_eq!(ui.empty_widgets[0].kind, Kind::TextButton { label: "Datei öffnen" });
        assert_eq!(ui.empty_widgets[0].hover_t, 0.5);
    }

    #[test]
    fn layout_is_available_without_a_graphics_device() {
        let mut ui = Ui::new(HWND::default(), 1.0, (1280, 720)).unwrap();
        ui.set_controls(1.0).unwrap();
        ui.set_title("Demo").unwrap();
        ui.draw_bar().unwrap();
        ui.commit().unwrap();
        assert!(ui.scene.borrow().is_none());
        assert_eq!(ui.bar.width, theme::BAR_MAX_W);
    }

    #[test]
    fn playlist_fits_and_hits_rows_at_two_hundred_percent_scale() {
        let mut ui = Ui::new(HWND::default(), 2.0, (1366, 768)).unwrap();
        let paths = (0..20).map(|i| std::path::PathBuf::from(format!("clip {i}.mp4"))).collect();
        ui.open_playlist(paths, 14).unwrap();
        ui.set_settings_t(1.0).unwrap();
        let rect = ui.settings_rect_px();
        assert!(rect.x >= 0.0 && rect.right() <= 1366.0 && rect.bottom() <= 768.0);
        assert_eq!(ui.playlist_hit(25, 30), None);
        let row = ui.playlist_ref().unwrap().visible_row_rect(14).unwrap();
        let (x, y) = ui.about_local_to_px(row).center();
        assert_eq!(ui.playlist_hit(x as i32, y as i32), Some(Some(playlist_panel::Part::File(14))));
        ui.set_geometry(2.0, (640, 480)).unwrap();
        ui.sync_settings_height();
        let narrow = ui.settings_rect_px();
        assert!(narrow.x >= 0.0 && narrow.right() <= 640.0);
    }

    #[test]
    fn client_bounds_and_hit_testing_agree_at_fractional_dpi() {
        for s in [1.0, 1.25, 1.5, 1.75, 2.0] {
            let client = ((480.0 * s) as i32, (270.0 * s) as i32);
            let mut ui = Ui::new(HWND::default(), s, client).unwrap();
            let open = ui.empty_widgets[0].rect;
            let x = (client.0 as f32 - theme::EMPTY_W * s) / 2.0 + open.center().0 * s;
            let y = (client.1 as f32 - theme::EMPTY_H * s) / 2.0 + open.center().1 * s;
            assert!(y + open.h * s / 2.0 <= client.1 as f32);
            assert_eq!(ui.hit(x as i32, y as i32, false, true), Some(WidgetId::OpenFile));

            ui.open_settings(settings_panel::rows_for(&Settings::default(), true)).unwrap();
            for part in [Part::Close, Part::Toggle(0), Part::Toggle(1)] {
                let (x, y) = ui.settings_part_rect_px(part).unwrap().center();
                assert_eq!(ui.settings_hit(x as i32, y as i32), Some(Some(part)));
            }
            let model = &mut ui.settings.as_mut().unwrap().model;
            let last_segmented_row = model.rows.iter().position(|row| row.id == settings_panel::RowId::CastQuality).unwrap();
            for _ in 0..last_segmented_row {
                model.key(settings_panel::PanelKey::Down);
            }
            let part = Part::Segment(last_segmented_row, 2);
            let (x, y) = ui.settings_part_rect_px(part).unwrap().center();
            assert_eq!(ui.settings_hit(x as i32, y as i32), Some(Some(part)));
            assert_eq!(ui.settings_hit(client.0 - 1, 25), None);

            for pip in [false, true] {
                ui.set_pip(pip).unwrap();
                let bar = ui.bar_rect_px();
                for widget in ui.bar.widgets.iter().filter(|w| w.is_interactive()) {
                    let (x, y) = widget.rect.center();
                    assert_eq!(ui.hit((bar.x + x * s) as i32, (bar.y + y * s) as i32, true, false), Some(widget.id));
                }
            }
        }
    }

    #[test]
    fn animation_ticks_do_not_invalidate_widget_pixels() {
        let bar = BottomBar::new();
        for w in bar.widgets.iter().chain(empty::widgets().iter()) {
            let mut changed = w.clone();
            changed.hot = true;
            changed.hover_t = 0.62;
            assert!(w.same_paint(&changed));
            changed.pressed = true;
            assert_eq!(w.same_paint(&changed), !w.visible);
        }
    }
}
