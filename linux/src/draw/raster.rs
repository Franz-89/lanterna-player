//! Cairo drawing of the static parts of the controls: the glass panels and the icons.
//!
//! They are drawn once into textures and cached, then drawn as plain texture nodes. That keeps
//! the scene graph made of cheap nodes: path fills and strokes, gradient masks and group effects
//! each cost the GPU an offscreen pass per frame, which the video underneath repeats at its frame
//! rate (and which stalled the virtual GPU of the development VM).

use std::f64::consts::PI;

use gtk::prelude::*;
use gtk::{cairo, gdk, glib};

use crate::controls::layout::Rect;
use crate::draw::icons::{self, Icon};
use crate::theme::{self, Color};

/// Room kept around a glass panel for its shadow.
pub const GLASS_PAD: f32 = theme::SHADOW_PAD + theme::SHADOW_DROP;

/// Extra room around an icon's box.
pub const ICON_PAD: f32 = 4.0;

fn source(cr: &cairo::Context, c: Color) {
    cr.set_source_rgba(
        f64::from(c.r),
        f64::from(c.g),
        f64::from(c.b),
        f64::from(c.a),
    );
}

fn rrect_path(cr: &cairo::Context, r: Rect, radius: f32) {
    let (x, y, w, h) = (
        f64::from(r.x),
        f64::from(r.y),
        f64::from(r.w),
        f64::from(r.h),
    );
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
    rrect_path(
        cr,
        r.inflate(-width / 2.0, -width / 2.0),
        (radius - width / 2.0).max(0.0),
    );
    cr.set_line_width(f64::from(width));
    source(cr, c);
    let _ = cr.stroke();
}

fn vertical_gradient(r: Rect, colors: [Color; 4]) -> cairo::LinearGradient {
    let g = cairo::LinearGradient::new(0.0, f64::from(r.y), 0.0, f64::from(r.bottom()));
    for (stop, c) in [0.0, 0.24, 0.68, 1.0].into_iter().zip(colors) {
        g.add_color_stop_rgba(
            stop,
            f64::from(c.r),
            f64::from(c.g),
            f64::from(c.b),
            f64::from(c.a),
        );
    }
    g
}

fn texture_from(surface: cairo::ImageSurface) -> gdk::Texture {
    let (w, h, stride) = (surface.width(), surface.height(), surface.stride());
    let data = surface.take_data().expect("the surface has one owner");
    let bytes = glib::Bytes::from(&data[..]);
    gdk::MemoryTexture::new(
        w,
        h,
        gdk::MemoryFormat::B8g8r8a8Premultiplied,
        &bytes,
        stride as usize,
    )
    .upcast()
}

fn surface(w: f32, h: f32, scale: i32) -> (cairo::ImageSurface, cairo::Context) {
    let s = cairo::ImageSurface::create(
        cairo::Format::ARgb32,
        (w * scale as f32).ceil() as i32,
        (h * scale as f32).ceil() as i32,
    )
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
        fill_rrect(
            &cr,
            shadow,
            radius + d,
            Color::black(0.058 * (1.0 - t).powi(2)),
        );
    }
    fill_rrect(&cr, body, radius, tint);
    rrect_path(&cr, body, radius);
    let _ = cr.set_source(vertical_gradient(body, theme::GLASS_LIGHT));
    let _ = cr.fill();
    stroke_rrect(
        &cr,
        body.inflate(-1.0, -1.0),
        radius - 1.0,
        1.0,
        Color::black(0.15),
    );
    rim(&cr, body, radius, scale);
    drop(cr);
    texture_from(s)
}

/// An icon `size` wide, centred in a square texture of `size + 2 * ICON_PAD`: the Material path
/// filled with `color`.
pub fn icon(icon: Icon, size: f32, color: Color, scale: i32) -> gdk::Texture {
    let ext = size + 2.0 * ICON_PAD;
    let (s, cr) = surface(ext, ext, scale);
    source(&cr, color);
    icons::append_path(
        &cr,
        icon,
        f64::from(ICON_PAD),
        f64::from(ICON_PAD),
        f64::from(size),
    );
    let _ = cr.fill();
    drop(cr);
    texture_from(s)
}

/// Soft round light: `inner` at the centre fading to nothing at `radius` (same colour, so the
/// fade does not go grey).
fn glow(cr: &cairo::Context, cx: f32, cy: f32, radius: f32, inner: Color) {
    let g = cairo::RadialGradient::new(
        f64::from(cx),
        f64::from(cy),
        0.0,
        f64::from(cx),
        f64::from(cy),
        f64::from(radius),
    );
    g.add_color_stop_rgba(
        0.0,
        f64::from(inner.r),
        f64::from(inner.g),
        f64::from(inner.b),
        f64::from(inner.a),
    );
    g.add_color_stop_rgba(
        1.0,
        f64::from(inner.r),
        f64::from(inner.g),
        f64::from(inner.b),
        0.0,
    );
    let _ = cr.set_source(g);
    cr.arc(
        f64::from(cx),
        f64::from(cy),
        f64::from(radius),
        0.0,
        2.0 * PI,
    );
    let _ = cr.fill();
}

/// Hairline rim of a shape, from the glass gradient.
fn rim(cr: &cairo::Context, r: Rect, radius: f32, scale: i32) {
    let w = (1.0 / scale as f32).max(0.75);
    rrect_path(
        cr,
        r.inflate(-w / 2.0, -w / 2.0),
        (radius - w / 2.0).max(0.0),
    );
    cr.set_line_width(f64::from(w));
    let _ = cr.set_source(vertical_gradient(r, theme::RIM));
    let _ = cr.stroke();
}

/// The amber lantern of the empty state (a `LANTERN_SIZE` square), as on Windows: a glow, the
/// bow, the amber lens with its hot core, and the domed cap and base.
pub fn lantern(scale: i32) -> gdk::Texture {
    use theme::{CREAM, HONEY, WARM};
    let size = theme::LANTERN_SIZE;
    let (s, cr) = surface(size, size, scale);
    let cx = size / 2.0;
    glow(&cr, cx, 111.0, 110.0, theme::WARM_GLOW);
    glow(&cr, cx, 99.0, 50.0, WARM.with_alpha(0.26));
    stroke_rrect(
        &cr,
        Rect::new(cx - 11.0, theme::LANTERN_TOP, 22.0, 26.0),
        11.0,
        2.6,
        WARM,
    );
    let lens = Rect::new(cx - 21.0, 73.0, 42.0, 53.0);
    rrect_path(&cr, lens, 10.0);
    let _ = cr.set_source(vertical_gradient(
        lens,
        [
            HONEY.faded(0.50),
            WARM.faded(0.15),
            WARM.faded(0.40),
            HONEY.faded(0.80),
        ],
    ));
    let _ = cr.fill();
    stroke_rrect(&cr, lens, 10.0, 2.0, WARM);
    fill_rrect(
        &cr,
        Rect::new(cx - 16.0, 82.0, 2.0, 23.0),
        1.0,
        CREAM.faded(0.60),
    );
    glow(&cr, cx, 101.0, 31.0, WARM.faded(0.85));
    fill_rrect(&cr, Rect::new(cx - 5.5, 87.0, 11.0, 25.0), 5.5, CREAM);
    fill_rrect(&cr, Rect::new(cx - 2.5, 92.0, 5.0, 18.0), 2.5, theme::TEXT);
    for y in [67.0, theme::LANTERN_BASE - 9.0] {
        let cap = Rect::new(cx - 25.0, y, 50.0, 9.0);
        rrect_path(&cr, cap, 4.5);
        let _ = cr.set_source(vertical_gradient(cap, [CREAM, WARM, WARM, HONEY]));
        let _ = cr.fill();
        rim(&cr, cap, 4.5, scale);
    }
    drop(cr);
    texture_from(s)
}

/// The amber face of the "open file" button: a `w` x `h` pill with its rim.
pub fn face(w: f32, h: f32, scale: i32) -> gdk::Texture {
    use theme::{CREAM, HONEY, WARM};
    let (s, cr) = surface(w, h, scale);
    let body = Rect::new(0.0, 0.0, w, h);
    rrect_path(&cr, body, h / 2.0);
    let _ = cr.set_source(vertical_gradient(body, [CREAM, WARM, WARM, HONEY]));
    let _ = cr.fill();
    rim(&cr, body, h / 2.0, scale);
    drop(cr);
    texture_from(s)
}
