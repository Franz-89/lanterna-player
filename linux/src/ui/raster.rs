//! Cairo drawing of the static parts of the controls: the glass panels and the icons.
//!
//! They are drawn once into textures and cached, then drawn as plain texture nodes. That keeps
//! the scene graph made of cheap nodes: path fills and strokes, gradient masks and group effects
//! each cost the GPU an offscreen pass per frame, which the video underneath repeats at its frame
//! rate (and which stalled the virtual GPU of the development VM).

use std::f64::consts::PI;

use gtk::prelude::*;
use gtk::{cairo, gdk, glib};

use super::layout::Rect;
use super::model::Icon;
use crate::theme::{self, Color};

/// Room kept around a glass panel for its shadow.
pub const GLASS_PAD: f32 = theme::SHADOW_PAD + theme::SHADOW_DROP;

/// Extra room around an icon's box.
pub const ICON_PAD: f32 = 4.0;

fn source(cr: &cairo::Context, c: Color) {
    cr.set_source_rgba(f64::from(c.r), f64::from(c.g), f64::from(c.b), f64::from(c.a));
}

fn rrect_path(cr: &cairo::Context, r: Rect, radius: f32) {
    let (x, y, w, h) = (f64::from(r.x), f64::from(r.y), f64::from(r.w), f64::from(r.h));
    let rad = f64::from(radius).clamp(0.0, w.min(h) / 2.0);
    cr.new_sub_path();
    cr.arc(x + w - rad, y + rad, rad, -PI / 2.0, 0.0);
    cr.arc(x + w - rad, y + h - rad, rad, 0.0, PI / 2.0);
    cr.arc(x + rad, y + h - rad, rad, PI / 2.0, PI);
    cr.arc(x + rad, y + rad, rad, PI, 1.5 * PI);
    cr.close_path();
}

fn fill_rrect(cr: &cairo::Context, r: Rect, radius: f32, c: Color) {
    rrect_path(cr, r, radius);
    source(cr, c);
    let _ = cr.fill();
}

/// Border drawn inside `r`.
fn stroke_rrect(cr: &cairo::Context, r: Rect, radius: f32, width: f32, c: Color) {
    rrect_path(cr, r.inflate(-width / 2.0, -width / 2.0), (radius - width / 2.0).max(0.0));
    cr.set_line_width(f64::from(width));
    source(cr, c);
    let _ = cr.stroke();
}

fn vertical_gradient(r: Rect, colors: [Color; 4]) -> cairo::LinearGradient {
    let g = cairo::LinearGradient::new(0.0, f64::from(r.y), 0.0, f64::from(r.bottom()));
    for (stop, c) in [0.0, 0.24, 0.68, 1.0].into_iter().zip(colors) {
        g.add_color_stop_rgba(stop, f64::from(c.r), f64::from(c.g), f64::from(c.b), f64::from(c.a));
    }
    g
}

fn texture_from(surface: cairo::ImageSurface) -> gdk::Texture {
    let (w, h, stride) = (surface.width(), surface.height(), surface.stride());
    let data = surface.take_data().expect("the surface has one owner");
    let bytes = glib::Bytes::from(&data[..]);
    gdk::MemoryTexture::new(w, h, gdk::MemoryFormat::B8g8r8a8Premultiplied, &bytes, stride as usize).upcast()
}

fn surface(w: f32, h: f32, scale: i32) -> (cairo::ImageSurface, cairo::Context) {
    let s = cairo::ImageSurface::create(cairo::Format::ARgb32, (w * scale as f32).ceil() as i32, (h * scale as f32).ceil() as i32)
        .expect("image surface");
    let cr = cairo::Context::new(&s).expect("cairo context");
    cr.scale(f64::from(scale), f64::from(scale));
    (s, cr)
}

/// A glass panel of `w` x `h` with its shadow: `GLASS_PAD` of room on every side. The shadow is a
/// stack of offset silhouettes (ambient and contact), then the smoke tint, the light wash, a dark
/// inner line and the rim whose brightness falls from the top edge to the bottom.
pub fn glass(w: f32, h: f32, radius: f32, tint: Color, scale: i32) -> gdk::Texture {
    let (s, cr) = surface(w + 2.0 * GLASS_PAD, h + 2.0 * GLASS_PAD, scale);
    let body = Rect::new(GLASS_PAD, GLASS_PAD, w, h);
    let spread = theme::SHADOW_PAD - theme::SHADOW_DROP;
    for i in (0..12).rev() {
        let t = (i as f32 + 0.5) / 12.0;
        let d = t * spread;
        let mut shadow = body.inflate(d, d);
        shadow.y += theme::SHADOW_DROP;
        fill_rrect(&cr, shadow, radius + d, Color::black(0.058 * (1.0 - t).powi(2)));
    }
    fill_rrect(&cr, body, radius, tint);
    rrect_path(&cr, body, radius);
    let _ = cr.set_source(vertical_gradient(body, theme::GLASS_LIGHT));
    let _ = cr.fill();
    stroke_rrect(&cr, body.inflate(-1.0, -1.0), radius - 1.0, 1.0, Color::black(0.15));
    let rim = (1.0 / scale as f32).max(0.75);
    rrect_path(&cr, body.inflate(-rim / 2.0, -rim / 2.0), (radius - rim / 2.0).max(0.0));
    cr.set_line_width(f64::from(rim));
    let _ = cr.set_source(vertical_gradient(body, theme::RIM));
    let _ = cr.stroke();
    drop(cr);
    texture_from(s)
}

/// The round medallion behind the play button: a light disc with the rim of the glass.
pub fn medallion(d: f32, fill: Color, scale: i32) -> gdk::Texture {
    let (s, cr) = surface(d, d, scale);
    let body = Rect::new(0.0, 0.0, d, d);
    fill_rrect(&cr, body, d / 2.0, fill);
    let rim = (1.0 / scale as f32).max(0.75);
    rrect_path(&cr, body.inflate(-rim / 2.0, -rim / 2.0), d / 2.0 - rim / 2.0);
    cr.set_line_width(f64::from(rim));
    let _ = cr.set_source(vertical_gradient(body, theme::RIM));
    let _ = cr.stroke();
    drop(cr);
    texture_from(s)
}

/// Stroke width of the outline icons, relative to the icon size.
const LINE: f64 = 0.085;

struct Pen<'a> {
    cr: &'a cairo::Context,
    cx: f64,
    cy: f64,
    size: f64,
}

impl Pen<'_> {
    fn pt(&self, x: f64, y: f64) -> (f64, f64) {
        (self.cx + x * self.size, self.cy + y * self.size)
    }

    fn polygon_path(&self, pts: &[(f64, f64)]) {
        for (i, (x, y)) in pts.iter().enumerate() {
            let (x, y) = self.pt(*x, *y);
            if i == 0 { self.cr.move_to(x, y) } else { self.cr.line_to(x, y) }
        }
    }

    /// A polygon with softly rounded corners: filled, then stroked with a round join.
    fn rounded_polygon(&self, pts: &[(f64, f64)], round: f64) {
        self.polygon_path(pts);
        self.cr.close_path();
        self.cr.set_line_join(cairo::LineJoin::Round);
        self.cr.set_line_width(round * self.size);
        let _ = self.cr.fill_preserve();
        let _ = self.cr.stroke();
    }

    fn bar(&self, x: f64, y: f64, w: f64, h: f64, radius: f64) {
        let (px, py) = self.pt(x, y);
        rrect_path(
            self.cr,
            Rect::new(px as f32, py as f32, (w * self.size) as f32, (h * self.size) as f32),
            (radius * self.size) as f32,
        );
        let _ = self.cr.fill();
    }

    fn polyline(&self, pts: &[(f64, f64)], width: f64) {
        self.polygon_path(pts);
        self.cr.set_line_cap(cairo::LineCap::Round);
        self.cr.set_line_join(cairo::LineJoin::Round);
        self.cr.set_line_width(width * self.size);
        let _ = self.cr.stroke();
    }

    fn speaker(&self) {
        self.rounded_polygon(
            &[(-0.44, -0.13), (-0.28, -0.13), (-0.04, -0.33), (-0.04, 0.33), (-0.28, 0.13), (-0.44, 0.13)],
            0.06,
        );
    }

    /// One arc of the sound wave, `r` away from the speaker, plus and minus 48 degrees.
    fn wave(&self, r: f64) {
        let (cx, cy) = self.pt(0.04, 0.0);
        let a = 48f64.to_radians();
        self.cr.new_sub_path();
        self.cr.arc(cx, cy, r * self.size, -a, a);
        self.cr.set_line_cap(cairo::LineCap::Round);
        self.cr.set_line_width(LINE * self.size);
        let _ = self.cr.stroke();
    }

    fn corner(&self, vertex: (f64, f64), arm_x: f64, arm_y: f64) {
        self.polyline(&[(vertex.0 + arm_x, vertex.1), vertex, (vertex.0, vertex.1 + arm_y)], LINE);
    }
}

fn draw_icon(pen: &Pen, icon: Icon) {
    match icon {
        Icon::Play => pen.rounded_polygon(&[(-0.25, -0.38), (0.33, 0.0), (-0.25, 0.38)], 0.12),
        Icon::Pause => {
            pen.bar(-0.27, -0.33, 0.19, 0.66, 0.045);
            pen.bar(0.08, -0.33, 0.19, 0.66, 0.045);
        }
        Icon::Previous => {
            pen.bar(-0.40, -0.33, 0.11, 0.66, 0.035);
            pen.rounded_polygon(&[(-0.19, 0.0), (0.35, -0.30), (0.35, 0.30)], 0.06);
        }
        Icon::Next => {
            pen.bar(0.29, -0.33, 0.11, 0.66, 0.035);
            pen.rounded_polygon(&[(0.19, 0.0), (-0.35, -0.30), (-0.35, 0.30)], 0.06);
        }
        Icon::VolumeHigh | Icon::VolumeMid | Icon::VolumeLow => {
            pen.speaker();
            let waves = match icon {
                Icon::VolumeLow => 1,
                Icon::VolumeMid => 2,
                _ => 3,
            };
            for i in 0..waves {
                pen.wave(0.22 + 0.15 * f64::from(i));
            }
        }
        Icon::Mute => {
            pen.speaker();
            pen.polyline(&[(0.10, -0.17), (0.40, 0.17)], LINE);
            pen.polyline(&[(0.10, 0.17), (0.40, -0.17)], LINE);
        }
        Icon::Subtitles => {
            let (x, y) = pen.pt(-0.44, -0.33);
            rrect_path(
                pen.cr,
                Rect::new(x as f32, y as f32, (0.88 * pen.size) as f32, (0.66 * pen.size) as f32).inflate(-(LINE * pen.size / 2.0) as f32, -(LINE * pen.size / 2.0) as f32),
                (0.12 * pen.size) as f32,
            );
            pen.cr.set_line_width(LINE * pen.size);
            let _ = pen.cr.stroke();
            pen.polyline(&[(-0.28, -0.04), (-0.04, -0.04)], 0.075);
            pen.polyline(&[(0.08, -0.04), (0.28, -0.04)], 0.075);
            pen.polyline(&[(-0.28, 0.14), (-0.10, 0.14)], 0.075);
            pen.polyline(&[(0.02, 0.14), (0.28, 0.14)], 0.075);
        }
        Icon::Fullscreen => {
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                pen.corner((0.42 * sx, 0.42 * sy), -0.26 * sx, -0.26 * sy);
            }
        }
        Icon::Windowed => {
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                pen.corner((0.16 * sx, 0.16 * sy), 0.28 * sx, 0.28 * sy);
            }
        }
    }
}

/// An icon `size` wide, centred in a square texture of `size + 2 * ICON_PAD`. The shapes follow
/// the Segoe Fluent Icons glyphs of Windows (rounded triangle for play, two bars for pause, a
/// speaker with one to three waves, ...). Drawn opaque as one group, then painted at the colour's
/// alpha, so overlapping fills and strokes do not show.
pub fn icon(icon: Icon, size: f32, color: Color, scale: i32) -> gdk::Texture {
    let ext = size + 2.0 * ICON_PAD;
    let (s, cr) = surface(ext, ext, scale);
    cr.push_group();
    source(&cr, color.with_alpha(1.0));
    let pen = Pen { cr: &cr, cx: f64::from(ext) / 2.0, cy: f64::from(ext) / 2.0, size: f64::from(size) };
    draw_icon(&pen, icon);
    let _ = cr.pop_group_to_source();
    let _ = cr.paint_with_alpha(f64::from(color.a));
    drop(cr);
    texture_from(s)
}
