//! Retained compositor layers. A changing label, playhead or preview never
//! invalidates the glass behind it. All positions below the root are local.

use std::sync::Arc;

use super::anim::settle;
use super::gfx::{Canvas, Fonts, Gfx, Panel, Result};
use super::widgets::{Kind, Slider, Widget, WidgetId, glyph};
use super::{ThumbBitmap, Ui};
use crate::controls::bottom_bar::{self, BarMode};
use crate::controls::thumb::CoverArt;
use crate::empty_state::empty;
use crate::platform::util::Rect;
use crate::strings::{self, Lang};
use crate::theme::{self, Color, SHADOW_PAD};
use crate::view360::orient_sphere;
use lanterna_kit::notice::{self, Severity};
use windows::Win32::Foundation::HWND;

/// The background owns the transform, the foreground owns the changing pixels.
struct Glass {
    back: Panel,
    front: Panel,
}

impl Glass {
    fn new(gfx: &Gfx) -> Result<Self> {
        let back = Panel::new(gfx, &gfx.root)?;
        let front = Panel::new(gfx, &back.visual)?;
        Ok(Self { back, front })
    }

    fn place(&mut self, gfx: &Gfx, scale: f32, rect: Rect, radius: f32, tint: Color) -> Result<()> {
        let pad = (SHADOW_PAD * scale).round();
        let body = Rect::new(pad / scale, pad / scale, rect.w, rect.h);
        let size = (rect.w + 2.0 * body.x, rect.h + 2.0 * body.y);
        self.back
            .set_offset(rect.x * scale - pad, rect.y * scale - pad)?;
        self.front.set_offset(pad, pad)?;
        self.back
            .paint(gfx, size, scale, false, |c| c.glass(body, radius, tint))
    }
}

struct WorkingLayer {
    glass: Glass,
    spinner: Panel,
    text: String,
    text_width: f32,
}

impl WorkingLayer {
    fn new(gfx: &Gfx) -> Result<Self> {
        let glass = Glass::new(gfx)?;
        let spinner = Panel::new(gfx, &glass.front.visual)?;
        Ok(Self {
            glass,
            spinner,
            text: String::new(),
            text_width: 0.0,
        })
    }
}

struct Hover {
    id: WidgetId,
    layer: Panel,
    slider: Option<Slider>,
}

struct AudioLayer {
    panel: Panel,
    art: Option<(Arc<CoverArt>, ThumbBitmap)>,
}

#[derive(Default)]
struct Widgets {
    painted: Vec<Widget>,
    highlights: Vec<Hover>,
}

impl Widgets {
    fn changed(&self, widgets: &[Widget]) -> bool {
        self.painted.len() != widgets.len()
            || !self
                .painted
                .iter()
                .zip(widgets)
                .all(|(a, b)| a.same_paint(b))
    }

    fn sync(&mut self, gfx: &Gfx, parent: &Panel, scale: f32, widgets: &[Widget]) -> Result<()> {
        for hover in &mut self.highlights {
            if !widgets.iter().any(|w| w.id == hover.id) {
                hover.layer.set_opacity(0.0)?;
            }
        }
        for w in widgets {
            let opacity = if w.visible && w.enabled && !w.pressed {
                w.hover_t
            } else {
                0.0
            };
            let hover = match self.highlights.iter_mut().find(|h| h.id == w.id) {
                Some(h) => h,
                None if opacity <= 0.0 => continue,
                None => {
                    let layer = Panel::new(gfx, &parent.visual)?;
                    self.highlights.push(Hover {
                        id: w.id,
                        layer,
                        slider: None,
                    });
                    self.highlights.last_mut().unwrap()
                }
            };
            hover.layer.set_opacity(opacity)?;
            if opacity <= 0.0 {
                continue;
            }
            let r = bottom_bar::hover_bounds(w);
            let slider = match &w.kind {
                Kind::Slider(s) => Some(s),
                _ => None,
            };
            let changed = slider != hover.slider.as_ref();
            hover.layer.set_offset(r.x * scale, r.y * scale)?;
            hover.layer.paint(gfx, (r.w, r.h), scale, changed, |c| {
                bottom_bar::draw_hover(c, w);
                Ok(())
            })?;
            if changed {
                hover.slider = slider.cloned();
            }
        }
        Ok(())
    }
}

pub(crate) struct Scene {
    pub gfx: Gfx,
    lantern: Panel,
    empty: Panel,
    empty_widgets: Widgets,
    empty_language: Option<Lang>,
    recent_version: u64,
    top: Panel,
    title: String,
    title_width: f32,
    bar: Glass,
    bar_widgets: Widgets,
    glyph: Panel,
    playing: bool,
    status: Glass,
    status_msg: String,
    status_width: f32,
    working: WorkingLayer,
    osd: Glass,
    message: String,
    message_width: f32,
    /// Lines the message takes in the pill, and the pill width they were counted for.
    message_lines: usize,
    message_wrap_width: f32,
    message_severity: Severity,
    tooltip: Glass,
    tooltip_size: (f32, f32),
    settings: Option<Glass>,
    orient: Glass,
    skip: Glass,
    next: Glass,
    audio: Option<AudioLayer>,
}

impl Scene {
    pub fn new(hwnd: HWND) -> Result<Self> {
        let gfx = Gfx::new(hwnd)?;
        // Establish z order once. No surface is allocated until it has content.
        Ok(Self {
            lantern: Panel::new(&gfx, &gfx.root)?,
            empty: Panel::new(&gfx, &gfx.root)?,
            empty_widgets: Widgets::default(),
            empty_language: None,
            recent_version: 0,
            top: Panel::new(&gfx, &gfx.root)?,
            title: String::new(),
            title_width: 0.0,
            bar: Glass::new(&gfx)?,
            bar_widgets: Widgets::default(),
            glyph: Panel::new(&gfx, &gfx.root)?,
            playing: false,
            status: Glass::new(&gfx)?,
            status_msg: String::new(),
            status_width: 0.0,
            working: WorkingLayer::new(&gfx)?,
            osd: Glass::new(&gfx)?,
            message: String::new(),
            message_width: 0.0,
            message_lines: 1,
            message_wrap_width: 0.0,
            message_severity: Severity::Info,
            tooltip: Glass::new(&gfx)?,
            tooltip_size: (0.0, 0.0),
            settings: None,
            orient: Glass::new(&gfx)?,
            skip: Glass::new(&gfx)?,
            next: Glass::new(&gfx)?,
            audio: None,
            gfx,
        })
    }

    pub fn present(&mut self, ui: &Ui) -> Result<()> {
        self.empty_state(ui)?;
        if ui.audio.is_some() || self.audio.is_some() {
            self.audio(ui)?;
        }
        self.controls(ui)?;
        self.orient(ui)?;
        self.prompts(ui)?;
        self.feedback(ui)?;
        self.working(ui)?;
        self.preview(ui)?;
        self.settings(ui)?;
        self.gfx.commit()
    }

    pub fn refresh_text_formats(&mut self) -> Result<()> {
        self.gfx.fonts = Fonts::new()?;
        self.title.clear();
        self.title_width = 0.0;
        self.message.clear();
        self.status_msg.clear();
        self.working.text.clear();
        self.bar_widgets.painted.clear();
        Ok(())
    }

    fn audio(&mut self, ui: &Ui) -> Result<()> {
        let Some(view) = &ui.audio else {
            if let Some(layer) = self.audio.take() {
                // SAFETY: this visual belongs to the root.
                unsafe { self.gfx.root.RemoveVisual(&layer.panel.visual)? };
            }
            return Ok(());
        };
        let layer = match &mut self.audio {
            Some(layer) if !view.dirty.get() => {
                return layer.panel.set_opacity(1.0 - 0.58 * ui.settings_t());
            }
            Some(layer) => layer,
            None => {
                let panel = Panel::new(&self.gfx, &self.gfx.root)?;
                // SAFETY: the bar and this visual share the root. Keep the artwork below the controls and OSD.
                unsafe {
                    self.gfx.root.RemoveVisual(&panel.visual)?;
                    self.gfx
                        .root
                        .AddVisual(&panel.visual, false, &self.bar.back.visual)?;
                }
                self.audio.insert(AudioLayer { panel, art: None })
            }
        };
        match &view.cover {
            Some(cover)
                if !layer
                    .art
                    .as_ref()
                    .is_some_and(|(cached, _)| Arc::ptr_eq(cover, cached)) =>
            {
                layer.art = Some((
                    Arc::clone(cover),
                    ThumbBitmap::new(&self.gfx, &cover.image)?,
                ));
            }
            None => layer.art = None,
            Some(_) => {}
        }
        let layout = ui.audio_layout().unwrap();
        let r = layout.bounds;
        let s = ui.scale;
        layer.panel.set_opacity(1.0 - 0.58 * ui.settings_t())?;
        layer.panel.set_offset(r.x * s, r.y * s)?;
        layer.panel.paint(&self.gfx, (r.w, r.h), s, true, |c| {
            layout.draw(
                c,
                layer.art.as_ref().map(|(_, bitmap)| bitmap),
                &ui.title,
                &view.details,
            )
        })?;
        view.dirty.set(false);
        Ok(())
    }

    fn empty_state(&mut self, ui: &Ui) -> Result<()> {
        let s = ui.scale;
        let opacity = if ui.empty_visible {
            1.0 - 0.5 * ui.settings_t()
        } else {
            0.0
        };
        self.empty.set_opacity(opacity)?;
        self.lantern.set_opacity(if ui.shown_recent().is_empty() {
            opacity
        } else {
            0.0
        })?;
        if ui.empty_visible && ui.empty_dirty.get() {
            let r = ui.empty_rect_px();
            let (w, h, y) = (r.w / s, r.h / s, r.y / s);
            self.empty.set_offset(r.x, r.y)?;
            // Keep the lens above the wordmark, leaving room for error feedback
            // even in a minimum-height window. The button never moves independently.
            if ui.shown_recent().is_empty() {
                let g = theme::LANTERN_SIZE;
                let base = theme::LANTERN_BASE;
                let k = ((y + base - theme::OSD_PILL_H - 16.0) / (base - theme::LANTERN_TOP))
                    .clamp(0.55, 1.0);
                self.lantern
                    .paint(&self.gfx, (g, g), s, false, empty::lantern)?;
                self.lantern.set_scale_about_center(k, g * s, g * s)?;
                self.lantern.set_offset(
                    (ui.client_px.0 as f32 - g * s) / 2.0,
                    (y + (base - g / 2.0) * (1.0 - k)) * s,
                )?;
            }
            let widgets = &ui.empty_widgets;
            let language = strings::language();
            let changed = self.empty_widgets.changed(widgets)
                || self.empty_language != Some(language)
                || self.recent_version != ui.recent_version;
            self.empty.paint(&self.gfx, (w, h), s, changed, |c| {
                if ui.shown_recent().is_empty() {
                    empty::draw(c, widgets)
                } else {
                    empty::draw_recent(
                        c,
                        &self.gfx,
                        w,
                        widgets,
                        ui.shown_recent(),
                        &ui.recent_images,
                    )
                }
            })?;
            if changed {
                self.empty_widgets.painted.clone_from(widgets);
                self.empty_language = Some(language);
                self.recent_version = ui.recent_version;
            }
            self.empty_widgets
                .sync(&self.gfx, &self.empty, s, widgets)?;
            ui.empty_dirty.set(false);
        }
        Ok(())
    }

    fn controls(&mut self, ui: &Ui) -> Result<()> {
        let s = ui.scale;
        let t = ui.controls_t;
        let show_title = ui.bar.mode == BarMode::Full && ui.audio.is_none() && !ui.title.is_empty();
        self.top.set_opacity(if show_title { t } else { 0.0 })?;
        self.bar
            .back
            .set_opacity(t * (1.0 - 0.58 * ui.settings_t()))?;
        if t <= 0.0 {
            return Ok(());
        }
        if show_title {
            let width = ui.client_dip().0;
            let changed = self.title != ui.title;
            self.top
                .paint(&self.gfx, (width, theme::TOP_H), s, changed, |c| {
                    c.wash(
                        Rect::new(0.0, 0.0, width, theme::TOP_H),
                        0.0,
                        theme::TOP_SHADE,
                    )?;
                    let pad = theme::TOP_PAD_X;
                    let r = Rect::new(pad, theme::TOP_TITLE_Y, (width - 2.0 * pad).max(0.0), 30.0);
                    c.text(
                        &ui.title,
                        Rect { y: r.y + 1.0, ..r },
                        &c.fonts.title,
                        Color::black(0.65),
                    );
                    c.text(&ui.title, r, &c.fonts.title, theme::TEXT);
                    Ok(())
                })?;
            if changed {
                self.title.clone_from(&ui.title);
                self.title_width = self.gfx.fonts.measure(&self.title, &self.gfx.fonts.title);
            }
        }
        let r = ui.bar_rect_px();
        let slide = (1.0 - settle(t)) * theme::BAR_SLIDE;
        let body = Rect::new(r.x / s, r.y / s + slide, ui.bar.width, ui.bar.mode.height());
        let radius = if ui.bar.mode == BarMode::Audio {
            12.0
        } else {
            body.h / 2.0
        };
        self.bar.place(&self.gfx, s, body, radius, theme::GLASS)?;
        if ui.bar_dirty.get() {
            let widgets = &ui.bar.widgets;
            let changed = self.bar_widgets.changed(widgets);
            self.bar
                .front
                .paint(&self.gfx, (body.w, body.h), s, changed, |c| ui.bar.draw(c))?;
            if changed {
                self.bar_widgets.painted.clone_from(widgets);
            }
            self.bar_widgets
                .sync(&self.gfx, &self.bar.front, s, widgets)?;
            ui.bar_dirty.set(false);
        }
        Ok(())
    }

    /// The skip button and the next-episode card, redrawn at every present while they show.
    fn prompts(&mut self, ui: &Ui) -> Result<()> {
        let s = ui.scale;
        match &ui.prompts.skip {
            Some(pill) => {
                self.skip.back.set_opacity(1.0)?;
                let b = pill.body;
                self.skip.place(&self.gfx, s, b, b.h / 2.0, theme::GLASS)?;
                self.skip
                    .front
                    .paint(&self.gfx, (b.w, b.h), s, true, |c| pill.draw(c))?;
            }
            None => self.skip.back.set_opacity(0.0)?,
        }
        match &ui.prompts.next {
            Some(card) => {
                self.next.back.set_opacity(1.0)?;
                let b = card.body;
                self.next
                    .place(&self.gfx, s, b, theme::CONTROL_RADIUS * 2.0, theme::GLASS)?;
                self.next.front.paint(&self.gfx, (b.w, b.h), s, true, |c| {
                    card.draw(c, ui.next_thumb.as_ref())
                })?;
            }
            None => self.next.back.set_opacity(0.0)?,
        }
        Ok(())
    }

    /// The 360 orient fades and slides with the controls; its content is redrawn only when the
    /// view (or the hover) changed.
    fn orient(&mut self, ui: &Ui) -> Result<()> {
        let Some(view) = ui.orient else {
            return self.orient.back.set_opacity(0.0);
        };
        let t = ui.controls_t;
        self.orient.back.set_opacity(t)?;
        if t <= 0.0 {
            return Ok(());
        }
        let s = ui.scale;
        let d = theme::ORIENT_SIZE;
        let r = ui.orient_rect_px();
        let slide = (1.0 - settle(t)) * theme::BAR_SLIDE;
        let body = Rect::new(r.x / s, r.y / s - slide, d, d);
        self.orient
            .place(&self.gfx, s, body, d / 2.0, theme::GLASS)?;
        let hot = ui.orient_hot;
        self.orient
            .front
            .paint(&self.gfx, (d, d), s, ui.orient_dirty.get(), |c| {
                orient_sphere::draw(c, d, view, hot)
            })?;
        ui.orient_dirty.set(false);
        Ok(())
    }

    fn feedback(&mut self, ui: &Ui) -> Result<()> {
        let s = ui.scale;
        let ch = ui.client_dip().1;
        let cw = ui.content_width_dip();
        let p = ui.glyph_progress;
        self.glyph.set_opacity(1.0 - p * p)?;
        if p < 1.0 {
            let g = theme::GLYPH_SURFACE;
            self.glyph
                .paint(&self.gfx, (g, g), s, self.playing != ui.playing, |c| {
                    let d = theme::GLYPH_DIAMETER;
                    let body = Rect::new((g - d) / 2.0, (g - d) / 2.0, d, d);
                    c.glass(body, d / 2.0, theme::GLASS)?;
                    let (icon, dx) = if ui.playing {
                        (glyph::PAUSE, 0.0)
                    } else {
                        (glyph::PLAY, 1.5)
                    };
                    c.icon(
                        icon,
                        Rect {
                            x: body.x + dx,
                            ..body
                        },
                        theme::GLYPH_ICON_SIZE,
                        theme::TEXT,
                    );
                    Ok(())
                })?;
            self.playing = ui.playing;
            self.glyph
                .set_offset((cw - g) * s / 2.0, (ch - g) * s / 2.0)?;
            self.glyph
                .set_scale_about_center(0.78 + 0.32 * settle(p), g * s, g * s)?;
        }
        let has_status = !ui.status.is_empty();
        self.status
            .back
            .set_opacity(if has_status { 1.0 } else { 0.0 })?;
        if has_status {
            let changed = self.status_msg != ui.status;
            if changed {
                self.status_width = self.gfx.fonts.measure(&ui.status, &self.gfx.fonts.osd);
            }
            let (pad, h) = (theme::OSD_PAD_X, theme::OSD_PILL_H);
            let width = (self.status_width.ceil() + 2.0 * pad + 4.0)
                .min(theme::OSD_W)
                .min(cw - 16.0)
                .max(1.0);
            // Centred over the video; below the message line where that is taken (audio window, small window).
            // A notice that wrapped onto several lines is taller: stay below it.
            let extra = if ui.osd_alpha > 0.0 && !ui.osd_text.is_empty() {
                notice::extra_height(self.message_lines)
            } else {
                0.0
            };
            let y = if ui.bar.mode == BarMode::Pip {
                8.0 + h + 8.0 + extra
            } else if ui.audio.is_some() {
                theme::OSD_TOP + h + 8.0 + extra
            } else {
                ((ch - h) / 2.0).max(theme::OSD_TOP + h + 8.0 + extra)
            };
            self.status.place(
                &self.gfx,
                s,
                Rect::new((cw - width) / 2.0, y, width, h),
                h / 2.0,
                theme::FLOATING_GLASS,
            )?;
            self.status
                .front
                .paint(&self.gfx, (width, h), s, changed, |c| {
                    c.text(
                        &ui.status,
                        Rect::new(pad, 0.0, (width - 2.0 * pad).max(0.0), h),
                        &c.fonts.osd,
                        theme::TEXT,
                    );
                    Ok(())
                })?;
            if changed {
                self.status_msg.clone_from(&ui.status);
            }
        }
        let alpha = ui.osd_alpha;
        self.osd.back.set_opacity(alpha)?;
        if alpha > 0.0 && !ui.osd_text.is_empty() {
            let severity = ui.osd_severity;
            let changed = self.message != ui.osd_text || self.message_severity != severity;
            if changed {
                self.message_width = self.gfx.fonts.measure(&ui.osd_text, &self.gfx.fonts.osd);
            }
            let pad = theme::OSD_PAD_X;
            let width = notice::pill_width(self.message_width, severity, cw);
            let text_w = notice::text_width(width, severity);
            let fonts = &self.gfx.fonts;
            // A text wider than its room wraps (up to `MAX_LINES`) and the pill grows with it.
            let lines = if changed || width != self.message_wrap_width {
                if self.message_width.ceil() <= text_w {
                    1
                } else {
                    fonts
                        .line_count(&ui.osd_text, &fonts.osd_wrap, text_w)
                        .unwrap_or(1)
                        .clamp(1, notice::MAX_LINES)
                }
            } else {
                self.message_lines
            };
            let changed =
                changed || lines != self.message_lines || width != self.message_wrap_width;
            self.message_lines = lines;
            self.message_wrap_width = width;
            let h = notice::pill_height(lines);
            let x = (cw - width) / 2.0;
            let y = if ui.empty_visible {
                theme::OSD_TOP
                    .min(((ch - theme::EMPTY_H) / 2.0 + theme::LANTERN_TOP - h - 8.0).max(6.0))
            } else if ui.bar.mode == BarMode::Pip {
                8.0
            } else if ui.audio.is_none()
                && ui.controls_t > 0.0
                && self.title_width + theme::TOP_PAD_X + 12.0 > x
            {
                theme::OSD_BELOW_TITLE_TOP
            } else {
                theme::OSD_TOP
            };
            let body = Rect::new(x, y - 5.0 * (1.0 - settle(alpha)), width, h);
            self.osd.place(
                &self.gfx,
                s,
                body,
                notice::pill_radius(),
                theme::FLOATING_GLASS,
            )?;
            self.osd
                .front
                .paint(&self.gfx, (width, h), s, changed, |c| {
                    let lead = severity.icon_extent();
                    if lines > 1 {
                        let top = notice::text_top(lines);
                        let block = lines as f32 * notice::LINE_H;
                        c.text(
                            &ui.osd_text,
                            Rect::new(pad + lead, top, text_w, block),
                            &c.fonts.osd_wrap,
                            theme::TEXT,
                        );
                    } else {
                        c.text(
                            &ui.osd_text,
                            Rect::new(pad + lead, 0.0, text_w, h),
                            &c.fonts.osd,
                            theme::TEXT,
                        );
                    }
                    let icon = theme::OSD_ICON;
                    c.notice_icon(severity, Rect::new(pad, (h - icon) / 2.0, icon, icon))
                })?;
            if changed {
                self.message.clone_from(&ui.osd_text);
                self.message_severity = severity;
            }
        }
        Ok(())
    }

    fn working(&mut self, ui: &Ui) -> Result<()> {
        let layer = &mut self.working;
        let (Some(w), Some(area)) = (&ui.working, ui.working_area()) else {
            return layer.glass.back.set_opacity(0.0);
        };
        layer.glass.back.set_opacity(w.opacity())?;
        let (s, h, pad, d) = (
            ui.scale,
            area.h,
            theme::WORKING_PAD_X,
            theme::WORKING_SPINNER,
        );
        let changed = layer.text != w.text;
        if changed {
            layer.text_width = self.gfx.fonts.measure(&w.text, &self.gfx.fonts.osd);
        }
        let text_x = pad + d + theme::WORKING_SPINNER_GAP;
        let width = (text_x + layer.text_width.ceil() + pad + 4.0).min(area.w);
        let body = Rect::new(area.x + (area.w - width) / 2.0, area.y, width, h);
        layer
            .glass
            .place(&self.gfx, s, body, h / 2.0, theme::FLOATING_GLASS)?;
        layer
            .glass
            .front
            .paint(&self.gfx, (width, h), s, changed, |c| {
                c.text(
                    &w.text,
                    Rect::new(text_x, 0.0, width - text_x - pad, h),
                    &c.fonts.osd,
                    theme::TEXT,
                );
                Ok(())
            })?;
        if changed {
            layer.text.clone_from(&w.text);
        }
        layer.spinner.set_offset(pad * s, (h - d) * s / 2.0)?;
        layer.spinner.paint(&self.gfx, (d, d), s, false, |c| {
            c.stroke_arc((d / 2.0, d / 2.0), d / 2.0 - 2.0, 4.4, 1.75, theme::TEXT)
        })?;
        let angle = w.frame_at.duration_since(w.shown_at).as_secs_f64().fract() as f32
            * std::f32::consts::TAU;
        layer.spinner.set_rotation(angle, d * s / 2.0, d * s / 2.0)
    }

    fn preview(&mut self, ui: &Ui) -> Result<()> {
        let Some(v) = &ui.tooltip_view else {
            return self.tooltip.back.set_opacity(0.0);
        };
        let s = ui.scale;
        let bar_y = ui.bar_rect_px().y / s;
        let pad = theme::TOOLTIP_PAD;
        let caption = theme::TOOLTIP_CAPTION_H;
        let changed = ui.tooltip_dirty.get();
        let th = (theme::TOOLTIP_THUMB_W / ui.thumb_aspect)
            .min(theme::TOOLTIP_THUMB_MAX_H)
            .min((bar_y - theme::TOOLTIP_GAP - caption - pad - 8.0).max(0.0));
        let tw = (th * ui.thumb_aspect).min(theme::TOOLTIP_THUMB_W);
        let image = v.with_thumb && th > 1.0 && tw > 1.0;
        if changed {
            let text = self
                .gfx
                .fonts
                .measure(&v.text, &self.gfx.fonts.button)
                .ceil()
                + 32.0;
            let w = if image {
                (tw + 2.0 * pad).max(text)
            } else {
                text
            };
            self.tooltip_size = (
                w.min(theme::TOOLTIP_MAX_W),
                if image { pad + th + caption } else { caption },
            );
        }
        let (w, h) = self.tooltip_size;
        let max_x = (ui.content_width_dip() - w - 8.0).max(8.0);
        let x = (v.anchor_px / s - w / 2.0).clamp(8.0, max_x);
        let y = (bar_y - theme::TOOLTIP_GAP - h).max(0.0);
        let radius = theme::TOOLTIP_RADIUS.min(h / 2.0);
        self.tooltip.place(
            &self.gfx,
            s,
            Rect::new(x, y, w, h),
            radius,
            theme::FLOATING_GLASS,
        )?;
        self.tooltip
            .front
            .paint(&self.gfx, (w, h), s, changed, |c: &Canvas| {
                if image {
                    let area = Rect::new((w - tw) / 2.0, pad, tw, th);
                    let inner = (radius - pad).min(tw / 2.0).min(th / 2.0);
                    match &ui.thumb {
                        Some(t) => {
                            c.draw_bitmap_rounded(&t.bitmap, t.w as f32, t.h as f32, area, inner)?
                        }
                        None => c.fill_rrect(area, inner, theme::THUMB_PLACEHOLDER),
                    }
                    c.stroke_rrect(area, inner, c.hairline(), theme::BUTTON_BORDER);
                }
                c.text(
                    &v.text,
                    Rect::new(12.0, h - caption, w - 24.0, caption),
                    &c.fonts.button,
                    theme::TEXT,
                );
                Ok(())
            })?;
        ui.tooltip_dirty.set(false);
        self.tooltip.back.set_opacity(1.0)
    }

    fn settings(&mut self, ui: &Ui) -> Result<()> {
        let Some(settings) = &ui.settings else {
            if let Some(old) = self.settings.take() {
                // SAFETY: the glass visual is a direct child of this root.
                unsafe { self.gfx.root.RemoveVisual(&old.back.visual)? };
            }
            return Ok(());
        };
        let layer = match &mut self.settings {
            Some(layer) => layer,
            None => self.settings.insert(Glass::new(&self.gfx)?),
        };
        let s = ui.scale;
        let r = ui.settings_rect_px();
        let slide = (1.0 - settle(settings.t)) * theme::SETTINGS_SLIDE;
        let height = match (&settings.about, &settings.shortcuts, &settings.playlist) {
            (Some(a), _, _) => a.height,
            (_, Some(p), _) => p.height,
            (_, _, Some(p)) => p.height,
            _ => settings.model.height,
        };
        let body = Rect::new(r.x / s + slide, r.y / s, ui.overlay_width(), height);
        layer.place(
            &self.gfx,
            s,
            body,
            theme::SETTINGS_RADIUS,
            theme::SETTINGS_BG,
        )?;
        layer.back.set_opacity(settings.t)?;
        layer.front.paint(
            &self.gfx,
            (body.w, body.h),
            s,
            ui.settings_dirty.get(),
            |c| match (&settings.about, &settings.shortcuts, &settings.playlist) {
                (Some(about), _, _) => about.draw(c),
                (_, Some(shortcuts), _) => shortcuts.draw(c),
                (_, _, Some(playlist)) => playlist.draw(c),
                _ => settings.model.draw(c),
            },
        )?;
        ui.settings_dirty.set(false);
        Ok(())
    }
}
