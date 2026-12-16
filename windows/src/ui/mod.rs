//! Retained-mode UI on DirectComposition: one visual (with its own surface) per panel.
//!
//! [`Ui`] owns the panels and knows how to draw and position them; *when* to do so is decided by
//! the application (`app.rs`). All geometry here is in device-independent pixels unless a name
//! ends in `_px`.

pub mod anim;
pub mod bottom_bar;
pub mod empty;
pub mod gfx;
pub mod thumb;
pub mod widgets;

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::ID2D1Bitmap;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXVIRTUALSCREEN};

use self::bottom_bar::{BarView, BottomBar, bar_width};
use self::gfx::{Canvas, Gfx, Panel, Result};
use self::widgets::{Widget, WidgetId};
use crate::theme;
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

pub struct Ui {
    gfx: Gfx,
    scale: f32,
    client_px: (i32, i32),
    top: Panel,
    bottom: Panel,
    glyph: Panel,
    osd: Panel,
    empty: Panel,
    tooltip: Panel,
    pub bar: BottomBar,
    pub empty_widgets: Vec<Widget>,
    controls_t: f32,
    title: String,
    osd_text: String,
    thumb: Option<ThumbBitmap>,
    /// Width / height of the video, used to reserve the thumbnail area.
    thumb_aspect: f32,
    tooltip_view: Option<TooltipView>,
}

impl Ui {
    pub fn new(hwnd: HWND, scale: f32, client_px: (i32, i32)) -> Result<Ui> {
        let gfx = Gfx::new(hwnd)?;
        let (empty, top, bottom, glyph, osd, tooltip) = Self::create_panels(&gfx, scale, client_px)?;
        let mut ui = Ui {
            gfx,
            scale,
            client_px,
            top,
            bottom,
            glyph,
            osd,
            empty,
            tooltip,
            bar: BottomBar::new(),
            empty_widgets: empty::widgets(),
            controls_t: 0.0,
            title: String::new(),
            osd_text: String::new(),
            thumb: None,
            thumb_aspect: 16.0 / 9.0,
            tooltip_view: None,
        };
        ui.layout()?;
        Ok(ui)
    }

    #[allow(clippy::type_complexity)]
    fn create_panels(gfx: &Gfx, scale: f32, client_px: (i32, i32)) -> Result<(Panel, Panel, Panel, Panel, Panel, Panel)> {
        // The top bar spans the window; its surface is as wide as the virtual screen (or the client)
        // so resizing never has to recreate it.
        // SAFETY: GetSystemMetrics has no preconditions.
        let virtual_w = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) }.max(client_px.0) as f32;
        let empty = Panel::new(gfx, theme::EMPTY_W, theme::EMPTY_H, scale)?;
        let top = Panel::new(gfx, virtual_w / scale, theme::TOP_H, scale)?;
        let bottom = Panel::new(gfx, theme::BAR_MAX_W, theme::BAR_H, scale)?;
        let glyph = Panel::new(gfx, theme::GLYPH_SURFACE, theme::GLYPH_SURFACE, scale)?;
        let osd = Panel::new(gfx, theme::OSD_W, theme::OSD_H, scale)?;
        let tooltip = Panel::new(gfx, theme::TOOLTIP_MAX_W, theme::TOOLTIP_MAX_H, scale)?;
        Ok((empty, top, bottom, glyph, osd, tooltip))
    }

    pub fn client_dip(&self) -> (f32, f32) {
        (self.client_px.0 as f32 / self.scale, self.client_px.1 as f32 / self.scale)
    }

    pub fn commit(&self) -> Result<()> {
        self.gfx.commit()
    }

    /// Applies a new scale (DPI change) and/or client size. Panels are recreated only for a new scale
    /// or a client wider than the top-bar surface.
    pub fn set_geometry(&mut self, scale: f32, client_px: (i32, i32)) -> Result<()> {
        let widest = self.top.size_px.0;
        let rescale = (scale - self.scale).abs() > f32::EPSILON;
        self.scale = scale;
        self.client_px = client_px;
        if rescale || client_px.0 > widest {
            self.recreate_panels()?;
        }
        self.layout()
    }

    fn recreate_panels(&mut self) -> Result<()> {
        // SAFETY: removing every child visual before creating the replacements.
        unsafe { self.gfx.root.RemoveAllVisuals()? };
        let (empty, top, bottom, glyph, osd, tooltip) = Self::create_panels(&self.gfx, self.scale, self.client_px)?;
        self.empty = empty;
        self.top = top;
        self.bottom = bottom;
        self.glyph = glyph;
        self.osd = osd;
        self.tooltip = tooltip;
        self.layout()?;
        Ok(())
    }

    /// Positions and clips every panel for the current client size and redraws the content that
    /// depends on the size.
    fn layout(&mut self) -> Result<()> {
        let s = self.scale;
        let (cw, ch) = (self.client_px.0 as f32, self.client_px.1 as f32);
        let (cw_dip, _) = self.client_dip();

        let bw = bar_width(cw_dip);
        self.bar.set_width(bw);
        self.bottom.set_clip(bw * s, theme::BAR_H * s)?;
        self.top.set_clip(cw, theme::TOP_H * s)?;
        self.top.set_offset(0.0, 0.0)?;

        let (ex, ey) = ((cw - theme::EMPTY_W * s) / 2.0, (ch - theme::EMPTY_H * s) / 2.0);
        self.empty.set_offset(ex.max(0.0), ey.max(0.0))?;
        let g = theme::GLYPH_SURFACE * s;
        self.glyph.set_offset((cw - g) / 2.0, (ch - g) / 2.0)?;
        self.place_controls()?;
        self.place_osd()?;
        self.draw_top_internal()?;
        Ok(())
    }

    fn bar_width_px(&self) -> f32 {
        self.bar.width * self.scale
    }

    /// Bar rectangle in client pixels once fully shown.
    pub fn bar_rect_px(&self) -> Rect {
        let s = self.scale;
        let w = self.bar_width_px();
        Rect::new(
            ((self.client_px.0 as f32 - w) / 2.0).round(),
            self.client_px.1 as f32 - (theme::BAR_MARGIN + theme::BAR_H) * s,
            w,
            theme::BAR_H * s,
        )
    }

    fn place_controls(&self) -> Result<()> {
        let r = self.bar_rect_px();
        let slide = (1.0 - self.controls_t) * theme::BAR_SLIDE * self.scale;
        self.bottom.set_offset(r.x, r.y + slide)?;
        self.bottom.set_opacity(self.controls_t)?;
        self.top.set_opacity(self.controls_t)?;
        Ok(())
    }

    fn place_osd(&self) -> Result<()> {
        let s = self.scale;
        self.osd.set_offset(((self.client_px.0 as f32 - theme::OSD_W * s) / 2.0).max(0.0), theme::OSD_TOP * s)
    }

    /// Fades/slides the bars: `t` is 0 (hidden) to 1 (shown).
    pub fn set_controls(&mut self, t: f32) -> Result<()> {
        self.controls_t = t.clamp(0.0, 1.0);
        self.place_controls()
    }

    pub fn controls_t(&self) -> f32 {
        self.controls_t
    }

    // ---- drawing

    pub fn draw_bar(&self) -> Result<()> {
        self.bottom.draw(&self.gfx, |c| self.bar.draw(c))
    }

    pub fn set_title(&mut self, title: &str) -> Result<()> {
        self.title = title.to_string();
        self.draw_top_internal()
    }

    fn draw_top_internal(&self) -> Result<()> {
        let (cw_dip, _) = self.client_dip();
        let surface_w = self.top.size_px.0 as f32 / self.scale;
        self.top.draw(&self.gfx, |c| {
            c.fill_vertical_gradient(Rect::new(0.0, 0.0, surface_w, theme::TOP_H), theme::TOP_GRADIENT_START, theme::TOP_GRADIENT_START.with_alpha(0.0))?;
            let w = (cw_dip - 2.0 * theme::TOP_PAD_X).max(0.0);
            c.text(&self.title, Rect::new(theme::TOP_PAD_X, theme::TOP_TITLE_Y, w, 28.0), &c.fonts.title, theme::TEXT);
            Ok(())
        })
    }

    pub fn draw_empty(&self) -> Result<()> {
        self.empty.draw(&self.gfx, |c| empty::draw(c, &self.empty_widgets))
    }

    pub fn set_empty_visible(&self, visible: bool) -> Result<()> {
        self.empty.set_opacity(if visible { 1.0 } else { 0.0 })
    }

    /// Draws the OSD pill for `text` (opacity is controlled separately).
    pub fn set_osd_text(&mut self, text: &str) -> Result<()> {
        self.osd_text = text.to_string();
        let width = (self.gfx.fonts.measure(text, &self.gfx.fonts.osd) + 2.0 * theme::OSD_PAD_X + 4.0).min(theme::OSD_W);
        let pill = Rect::new((theme::OSD_W - width) / 2.0, (theme::OSD_H - theme::OSD_PILL_H) / 2.0, width, theme::OSD_PILL_H);
        self.osd.draw(&self.gfx, |c| {
            c.fill_rrect(pill, theme::OSD_PILL_H / 2.0, theme::OSD_BG);
            c.stroke_rrect(pill, theme::OSD_PILL_H / 2.0, c.hairline(), theme::BAR_BORDER);
            c.text(text, pill.inflate(-theme::OSD_PAD_X, 0.0), &c.fonts.osd, theme::TEXT);
            Ok(())
        })
    }

    pub fn set_osd_opacity(&self, v: f32) -> Result<()> {
        self.osd.set_opacity(v)
    }

    /// Draws the centre play/pause glyph (`playing` shows the pause symbol).
    pub fn draw_glyph(&self, playing: bool) -> Result<()> {
        let g = if playing { widgets::glyph::PAUSE } else { widgets::glyph::PLAY };
        self.glyph.draw(&self.gfx, |c| {
            let m = theme::GLYPH_SURFACE / 2.0;
            c.fill_circle(m, m, theme::GLYPH_DIAMETER / 2.0, theme::GLYPH_BG);
            let r = Rect::new(m - 24.0, m - 24.0, 48.0, 48.0);
            c.icon(g, r, theme::GLYPH_ICON_SIZE, theme::TEXT);
            Ok(())
        })
    }

    /// Progress 0..1 of the glyph pop: scales up and fades out.
    pub fn set_glyph_progress(&self, p: f32) -> Result<()> {
        let s = self.scale;
        let px = theme::GLYPH_SURFACE * s;
        self.glyph.set_opacity(1.0 - p)?;
        self.glyph.set_scale_about_center(0.8 + 0.5 * p, px, px)
    }

    pub fn hide_glyph(&self) -> Result<()> {
        self.glyph.set_opacity(0.0)
    }

    // ---- thumbnail tooltip

    pub fn set_thumb_aspect(&mut self, w: u32, h: u32) {
        if w > 0 && h > 0 {
            self.thumb_aspect = w as f32 / h as f32;
        }
    }

    /// Replaces the preview image (premultiplied BGRA); `None` forgets it.
    pub fn set_thumb(&mut self, image: Option<(u32, u32, &[u8])>) -> Result<()> {
        self.thumb = match image {
            Some((w, h, px)) if w > 0 && h > 0 && px.len() >= (w * h * 4) as usize => {
                Some(ThumbBitmap { bitmap: self.gfx.bitmap_from_bgra(w, h, px, w * 4)?, w, h })
            }
            _ => None,
        };
        Ok(())
    }

    fn thumb_box(&self) -> (f32, f32) {
        let w = theme::TOOLTIP_THUMB_W;
        let h = (w / self.thumb_aspect).min(theme::TOOLTIP_THUMB_MAX_H);
        ((h * self.thumb_aspect).min(w), h)
    }

    /// Shows, moves or hides the seek tooltip.
    pub fn set_tooltip(&mut self, view: Option<TooltipView>) -> Result<()> {
        let Some(v) = view else {
            self.tooltip_view = None;
            return self.tooltip.set_opacity(0.0);
        };
        let s = self.scale;
        let pad = theme::TOOLTIP_PAD;
        let text_w = self.gfx.fonts.measure(&v.text, &self.gfx.fonts.body) + 2.0 * pad + 6.0;
        let (tw, th) = self.thumb_box();
        let width = if v.with_thumb { (tw + 2.0 * pad).max(text_w) } else { text_w }.min(theme::TOOLTIP_MAX_W);
        let height = if v.with_thumb { pad + th + 4.0 + 22.0 + pad / 2.0 } else { 30.0 };
        let redraw = self.tooltip_view.as_ref().is_none_or(|old| old.text != v.text || old.with_thumb != v.with_thumb);
        let thumb_changed = v.with_thumb && self.thumb.is_some();
        if redraw || thumb_changed {
            let thumb = self.thumb.as_ref();
            self.tooltip.draw(&self.gfx, |c: &Canvas| {
                let body = Rect::new(0.0, 0.0, width, height);
                c.fill_rrect(body, 10.0, theme::TOOLTIP_BG);
                c.stroke_rrect(body, 10.0, c.hairline(), theme::BAR_BORDER);
                if v.with_thumb {
                    let area = Rect::new((width - tw) / 2.0, pad, tw, th);
                    match thumb {
                        Some(t) => c.draw_bitmap_rounded(&t.bitmap, t.w as f32, t.h as f32, area, 6.0)?,
                        None => c.fill_rrect(area, 6.0, theme::THUMB_PLACEHOLDER),
                    }
                    c.text(&v.text, Rect::new(0.0, pad + th + 4.0, width, 22.0), &c.fonts.small_center, theme::TEXT);
                } else {
                    c.text(&v.text, body, &c.fonts.small_center, theme::TEXT);
                }
                Ok(())
            })?;
        }
        let bar = self.bar_rect_px();
        let max_x = (self.client_px.0 as f32 - width * s - 8.0 * s).max(8.0 * s);
        let x = (v.anchor_px - width * s / 2.0).clamp(8.0 * s, max_x);
        let y = bar.y - (theme::TOOLTIP_GAP + height) * s;
        self.tooltip.set_clip(width * s, height * s)?;
        self.tooltip.set_offset(x, y.max(0.0))?;
        self.tooltip.set_opacity(1.0)?;
        self.tooltip_view = Some(v);
        Ok(())
    }

    // ---- widget helpers

    /// Widgets of the bar or of the empty state, by id.
    pub fn widget_mut(&mut self, id: WidgetId) -> Option<&mut Widget> {
        if id == WidgetId::OpenFile { self.empty_widgets.iter_mut().find(|w| w.id == id) } else { self.bar.widget_mut(id) }
    }

    pub fn apply_bar_view(&mut self, v: &BarView) -> bool {
        self.bar.apply_view(v)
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
            let ox = (self.client_px.0 as f32 - theme::EMPTY_W * s) / 2.0;
            let oy = (self.client_px.1 as f32 - theme::EMPTY_H * s) / 2.0;
            return widgets::hit_test(&self.empty_widgets, (x - ox) / s, (y - oy) / s, theme::SLIDER_HIT_H);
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
