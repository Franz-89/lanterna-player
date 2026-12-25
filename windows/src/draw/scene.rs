//! Retained compositor layers. A changing label, playhead or preview never
//! invalidates the glass behind it. All positions below the root are local.

use std::sync::Arc;

use super::anim::settle;
use super::gfx::{Canvas, Fonts, Gfx, Panel, Result};
use super::icons::Icon;
use super::widgets::{Kind, Slider, Widget, WidgetId};
use super::{ThumbBitmap, Ui};
use crate::controls::bottom_bar::{self, BarMode};
use crate::controls::thumb::CoverArt;
use crate::empty_state::empty;
use crate::panels::about::about_panel;
use crate::panels::convert;
use crate::panels::gear::gear_panel;
use crate::panels::photo_edit::{self, CropLayer};
use crate::panels::playlist::playlist_panel;
use crate::panels::settings::settings_panel;
use crate::panels::shortcuts::shortcuts_panel;
use crate::platform::util::Rect;
use crate::strings::{self, Lang};
use crate::theme::{self, Color, SHADOW_PAD};
use crate::view360::orient_sphere;
use lanterna_core::controls::TooltipContent;
use lanterna_core::controls::notice::{self, Severity};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::DirectComposition::IDCompositionVisual;

/// The background owns the transform, the foreground owns the changing pixels.
struct Glass {
    back: Panel,
    front: Panel,
}

impl Glass {
    fn new(gfx: &Gfx) -> Result<Self> {
        let back = Panel::new(gfx, &gfx.root)?;
        let front = match Panel::new(gfx, &back.visual) {
            Ok(front) => front,
            Err(error) => {
                // SAFETY: the back visual is attached to this root by Panel::new.
                let _ = unsafe { gfx.root.RemoveVisual(&back.visual) };
                return Err(error);
            }
        };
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

#[derive(PartialEq)]
struct PromptPaint {
    rect: Rect,
    label: &'static str,
    message: Option<String>,
    hot: bool,
    pressed: bool,
    focused: bool,
    scale: f32,
    countdown: Option<crate::series::prompts::CountdownClock>,
}

const PROMPT_FOCUS_PAD: f32 = 6.0;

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
    /// The widths of the texts of the tooltip: the time or the name, and the chapter.
    tooltip_texts: (f32, Option<f32>),
    settings: Option<Glass>,
    crop: Option<CropLayer>,
    orient: Glass,
    skip: Panel,
    skip_paint: Option<PromptPaint>,
    next: Panel,
    next_paint: Option<PromptPaint>,
    audio: Option<AudioLayer>,
    transcript: Option<Panel>,
    /// The 3D model: a visual under everything else that shows the swap chain of the renderer.
    model: Option<ModelLayer>,
}

/// The visual of a 3D model and the number of the swap chain it shows.
struct ModelLayer {
    visual: IDCompositionVisual,
    version: u64,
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
            tooltip_texts: (0.0, None),
            settings: None,
            crop: None,
            orient: Glass::new(&gfx)?,
            skip: Panel::new(&gfx, &gfx.root)?,
            skip_paint: None,
            next: Panel::new(&gfx, &gfx.root)?,
            next_paint: None,
            audio: None,
            transcript: None,
            model: None,
            gfx,
        })
    }

    pub fn present(&mut self, ui: &Ui) -> Result<()> {
        self.model(ui)?;
        self.empty_state(ui)?;
        if ui.audio.is_some() || self.audio.is_some() {
            self.audio(ui)?;
        }
        self.transcript(ui)?;
        self.controls(ui)?;
        self.orient(ui)?;
        self.prompts(ui)?;
        self.feedback(ui)?;
        self.working(ui)?;
        self.preview(ui)?;
        self.settings(ui)?;
        CropLayer::sync(&mut self.crop, &self.gfx, &self.top.visual, ui)?;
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
        self.skip_paint = None;
        self.next_paint = None;
        Ok(())
    }

    /// Puts the swap chain of the open 3D model at the bottom of the tree, or takes it away.
    fn model(&mut self, ui: &Ui) -> Result<()> {
        match (&ui.model_chain, &self.model) {
            (Some((_, version)), Some(layer)) if layer.version == *version => {}
            (Some((chain, version)), _) => {
                // SAFETY: the visual and the root share the composition device; with a null
                // reference and TRUE the visual goes to the bottom, under every panel.
                unsafe {
                    if let Some(old) = self.model.take() {
                        self.gfx.root.RemoveVisual(&old.visual)?;
                    }
                    let visual = self.gfx.dcomp.CreateVisual()?;
                    visual.SetContent(chain)?;
                    self.gfx
                        .root
                        .AddVisual(&visual, true, None::<&IDCompositionVisual>)?;
                    self.model = Some(ModelLayer {
                        visual,
                        version: *version,
                    });
                }
            }
            (None, Some(_)) => {
                if let Some(old) = self.model.take() {
                    // SAFETY: this visual belongs to the root.
                    unsafe { self.gfx.root.RemoveVisual(&old.visual)? };
                }
            }
            (None, None) => {}
        }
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
        let dim = if ui.gear_ref().is_some() || ui.edit_ref().is_some() {
            0.0
        } else {
            ui.settings_t()
        };
        let layer = match &mut self.audio {
            Some(layer) if !view.dirty.get() => {
                return layer.panel.set_opacity(1.0 - 0.58 * dim);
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
        layer.panel.set_opacity(1.0 - 0.58 * dim)?;
        layer.panel.set_offset(r.x * s, r.y * s)?;
        layer.panel.paint(&self.gfx, (r.w, r.h), s, true, |c| {
            crate::audio_mode::layout::draw(
                &layout,
                c,
                layer.art.as_ref().map(|(_, bitmap)| bitmap),
                &ui.title,
                &view.details,
            )
        })?;
        view.dirty.set(false);
        Ok(())
    }

    /// Under the compact player, at the depth of the cover: the side panels and the OSD go over it.
    fn transcript(&mut self, ui: &Ui) -> Result<()> {
        let Some((view, area)) = ui.transcript.as_ref().zip(ui.transcript_area()) else {
            if let Some(panel) = self.transcript.take() {
                // SAFETY: this visual belongs to the root.
                unsafe { self.gfx.root.RemoveVisual(&panel.visual)? };
            }
            return Ok(());
        };
        let new = self.transcript.is_none();
        let panel = match &mut self.transcript {
            Some(panel) => panel,
            None => {
                let panel = Panel::new(&self.gfx, &self.gfx.root)?;
                // SAFETY: the bar and this visual share the root.
                unsafe {
                    self.gfx.root.RemoveVisual(&panel.visual)?;
                    self.gfx
                        .root
                        .AddVisual(&panel.visual, false, &self.bar.back.visual)?;
                }
                self.transcript.insert(panel)
            }
        };
        let s = ui.scale;
        panel.set_opacity(1.0 - 0.58 * ui.settings_t())?;
        panel.set_offset(area.x * s, area.y * s)?;
        let changed = new || view.dirty.get();
        panel.paint(&self.gfx, (area.w, area.h), s, changed, |c| {
            crate::transcript::draw(view, c)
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
        self.lantern.set_opacity(opacity)?;
        if ui.empty_visible && ui.empty_dirty.get() {
            let r = ui.empty_rect_px();
            let (w, h, y) = (r.w / s, r.h / s, r.y / s);
            self.empty.set_offset(r.x, r.y)?;
            let g = theme::LANTERN_SIZE;
            let (k, top) = if ui.shown_recent().is_empty() {
                // Keep the lens above the wordmark, leaving room for error feedback
                // even in a minimum-height window. The button never moves independently.
                let base = theme::LANTERN_BASE;
                let k = ((y + base - theme::OSD_PILL_H - 16.0) / (base - theme::LANTERN_TOP))
                    .clamp(0.55, 1.0);
                (k, y + (base - g / 2.0) * (1.0 - k))
            } else {
                // Small lantern at the top of the block, centred above the title.
                let k = theme::LANTERN_COMPACT;
                (k, empty::lantern_offset_y(y, theme::LANTERN_TOP, k))
            };
            self.lantern
                .paint(&self.gfx, (g, g), s, false, empty::lantern)?;
            self.lantern.set_scale_about_center(k, g * s, g * s)?;
            self.lantern
                .set_offset((ui.client_px.0 as f32 - g * s) / 2.0, top * s)?;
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
        let show_title = matches!(
            ui.bar.mode,
            BarMode::Timeline | BarMode::Picture | BarMode::Model
        ) && ui.audio.is_none()
            && !ui.title.is_empty();
        self.top.set_opacity(if show_title { t } else { 0.0 })?;
        let dim = if ui.gear_ref().is_some() || ui.edit_ref().is_some() {
            0.0
        } else {
            ui.settings_t()
        };
        self.bar.back.set_opacity(t * (1.0 - 0.58 * dim))?;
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
        let slide = ui.bar_slide_dip();
        let body = Rect::new(
            r.x / s,
            r.y / s + slide,
            ui.bar.width(),
            ui.bar.mode.height(),
        );
        let radius = match ui.bar.mode {
            BarMode::Compact => theme::AUDIO_BAR_RADIUS,
            BarMode::Pip | BarMode::Timeline | BarMode::Picture | BarMode::Model => body.h / 2.0,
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

    fn prompts(&mut self, ui: &Ui) -> Result<()> {
        let now = std::time::Instant::now();
        let pad = PROMPT_FOCUS_PAD;
        let s = ui.scale;
        for (layer, cached, prompt) in [
            (
                &mut self.skip,
                &mut self.skip_paint,
                ui.prompts.skip.as_ref(),
            ),
            (
                &mut self.next,
                &mut self.next_paint,
                ui.prompts.next.as_ref(),
            ),
        ] {
            let Some(prompt) = prompt.filter(|p| p.button.visible) else {
                layer.set_opacity(0.0)?;
                *cached = None;
                continue;
            };
            let state = PromptPaint {
                rect: prompt.button.rect,
                label: prompt.label,
                message: prompt.message.clone(),
                hot: prompt.button.hot,
                pressed: prompt.button.pressed,
                focused: prompt.button.focused,
                scale: s,
                countdown: prompt.countdown,
            };
            let running = prompt.countdown.is_some_and(|c| c.running);
            let changed = running || cached.as_ref() != Some(&state);
            let r = prompt.button.rect;
            layer.set_opacity(1.0)?;
            layer.set_offset((r.x - pad) * s, (r.y - pad) * s)?;
            layer.paint(
                &self.gfx,
                (r.w + 2.0 * pad, r.h + 2.0 * pad),
                s,
                changed,
                |c| prompt.draw(c, pad, now),
            )?;
            if changed {
                *cached = Some(state);
            }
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
        let ch = ui.player_h_dip();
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
                    let icon = if ui.playing {
                        Icon::Pause
                    } else {
                        Icon::PlayArrow
                    };
                    c.icon(icon, body, theme::GLYPH_ICON_SIZE * 1.35, theme::TEXT)?;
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
            let width = notice::pill_width(self.status_width, Severity::Info, cw);
            // Centred over the video; below the message line where that is taken (audio window, small window).
            // A notice that wrapped onto several lines is taller: stay below it.
            let extra = if ui.osd_alpha > 0.0 && !ui.osd_text.is_empty() {
                notice::extra_height(self.message_lines)
            } else {
                0.0
            };
            let pip = ui.bar.mode == BarMode::Pip;
            let notice_top = if pip { 8.0 } else { theme::OSD_TOP };
            let y = notice::status_top(ch, notice_top, extra, pip || ui.audio.is_some());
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
                let above = if ui.shown_recent().is_empty() {
                    (ch - theme::EMPTY_H) / 2.0 + theme::LANTERN_TOP
                } else {
                    ui.empty_rect_px().y / ui.scale
                };
                theme::OSD_TOP.min((above - h - 8.0).max(6.0))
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
        let (anchor_x, anchor_y) = if let Some(id) = v.prompt {
            let Some(r) = ui.prompts.widget_rect(id) else {
                return self.tooltip.back.set_opacity(0.0);
            };
            (r.center().0, r.y)
        } else {
            (
                v.anchor_px / s,
                v.above_px.unwrap_or_else(|| ui.bar_rect_px().y) / s,
            )
        };
        let chapter = v.chapter.as_deref().filter(|c| !c.is_empty());
        let changed = ui.tooltip_dirty.get();
        if changed {
            let fonts = &self.gfx.fonts;
            let width = |text: &str| fonts.measure(text, &fonts.button);
            self.tooltip_texts = (width(&v.text), chapter.map(width));
        }
        let (text_w, chapter_w) = self.tooltip_texts;
        let thumb = ui.thumb.as_ref().filter(|_| v.with_thumb);
        let place = TooltipContent {
            anchor_x,
            above_y: anchor_y,
            free_w: ui.content_width_dip(),
            text_w,
            chapter_w,
            picture: thumb.map(|_| ui.thumb_aspect),
        }
        .layout();
        let (body, radius) = (place.body, place.radius);
        self.tooltip
            .place(&self.gfx, s, body, radius, theme::FLOATING_GLASS)?;
        self.tooltip
            .front
            .paint(&self.gfx, (body.w, body.h), s, changed, |c: &Canvas| {
                if let Some((t, area)) = thumb.zip(place.picture) {
                    let inner = (radius - theme::TOOLTIP_PAD)
                        .min(area.w / 2.0)
                        .min(area.h / 2.0);
                    c.draw_bitmap_rounded(&t.bitmap, t.w as f32, t.h as f32, area, inner)?;
                    c.stroke_rrect(area, inner, c.hairline(), theme::BUTTON_BORDER);
                }
                if let Some((name, area)) = chapter.zip(place.chapter) {
                    c.text(name, area, &c.fonts.button, theme::TEXT);
                    c.text(&v.text, place.text, &c.fonts.time, theme::TEXT_DIM);
                } else {
                    c.text(&v.text, place.text, &c.fonts.button, theme::TEXT);
                }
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
        let is_gear = settings.gear.is_some();
        let height = match (
            &settings.about,
            &settings.shortcuts,
            &settings.playlist,
            &settings.gear,
        ) {
            (Some(a), _, _, _) => a.height,
            (_, Some(p), _, _) => p.height,
            (_, _, Some(p), _) => p.height,
            (_, _, _, Some(g)) => g.height(),
            _ => settings
                .convert
                .as_ref()
                .map_or(settings.model.height, |c| c.height),
        };
        let body = if is_gear {
            Rect::new(r.x / s, r.y / s, ui.overlay_width(), height)
        } else {
            let slide = (1.0 - settle(settings.t)) * theme::SETTINGS_SLIDE;
            Rect::new(r.x / s + slide, r.y / s, ui.overlay_width(), height)
        };
        let radius = if is_gear {
            theme::GEAR_RADIUS
        } else {
            theme::SETTINGS_RADIUS
        };
        layer.place(&self.gfx, s, body, radius, theme::SETTINGS_BG)?;
        layer.back.set_opacity(settings.t)?;
        layer.front.paint(
            &self.gfx,
            (body.w, body.h),
            s,
            ui.settings_dirty.get(),
            |c| match (
                &settings.about,
                &settings.shortcuts,
                &settings.playlist,
                &settings.gear,
            ) {
                (Some(about), _, _, _) => about_panel::draw(about, c),
                (_, Some(shortcuts), _, _) => shortcuts_panel::draw(shortcuts, c),
                (_, _, Some(playlist), _) => playlist_panel::draw(playlist, c),
                (_, _, _, Some(gear)) => gear_panel::draw(gear, c),
                _ => match (&settings.edit, &settings.convert) {
                    (Some(edit), _) => photo_edit::draw(edit, c),
                    (_, Some(convert)) => convert::draw(convert, c),
                    _ => settings_panel::draw(&settings.model, c),
                },
            },
        )?;
        ui.settings_dirty.set(false);
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn prompts_use_plain_composition_surfaces() {
    let _: fn(&Scene) -> (&Panel, &Panel) = |scene| (&scene.skip, &scene.next);
}
