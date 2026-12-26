//! Drawing helpers over `GtkSnapshot`: the glass panels, rims, gradients, focus ring and text of
//! the controls. They are the GTK counterpart of `Canvas` in windows/kit/src/draw/gfx.rs; everything is
//! static geometry and gradients (no blur of the video behind).

use std::cell::RefCell;
use std::collections::HashMap;

use gtk::prelude::*;
use gtk::{gdk, graphene, gsk, pango};

use super::raster;
use crate::controls::layout::Rect;
use crate::draw::icons::Icon;
use crate::theme::{self, Color};

pub fn rgba(c: Color) -> gdk::RGBA {
    gdk::RGBA::new(c.r, c.g, c.b, c.a)
}

/// Straight line from `a` to `b` with flat ends, as Direct2D draws it on Windows.
pub fn line(p: &Painter, a: (f32, f32), b: (f32, f32), width: f32, c: Color) {
    let path = gsk::PathBuilder::new();
    path.move_to(a.0, a.1);
    path.line_to(b.0, b.1);
    p.snap
        .append_stroke(&path.to_path(), &gsk::Stroke::new(width), &rgba(c));
}

pub fn graphene_rect(r: Rect) -> graphene::Rect {
    graphene::Rect::new(r.x, r.y, r.w, r.h)
}

fn rounded(r: Rect, radius: f32) -> gsk::RoundedRect {
    gsk::RoundedRect::from_rect(graphene_rect(r), radius.clamp(0.0, r.w.min(r.h) / 2.0))
}

/// Horizontal alignment of a text inside its rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Font of a text: size in logical pixels and weight.
#[derive(Debug, Clone, Copy)]
pub struct Font {
    pub size: f32,
    pub weight: pango::Weight,
}

impl Font {
    pub const BODY: Font = Font {
        size: theme::FONT_BODY,
        weight: pango::Weight::Normal,
    };
    pub const OSD: Font = Font {
        size: theme::FONT_OSD,
        weight: pango::Weight::Semibold,
    };
    /// The two times of the bar and the time of the seek preview.
    pub const TIME: Font = Font {
        size: theme::FONT_BODY,
        weight: pango::Weight::Medium,
    };
    pub const BUTTON: Font = Font {
        size: theme::FONT_BODY,
        weight: pango::Weight::Semibold,
    };
    pub const TITLE: Font = Font {
        size: theme::FONT_TITLE,
        weight: pango::Weight::Semibold,
    };
    pub const NOTE: Font = Font {
        size: theme::FONT_SMALL,
        weight: pango::Weight::Normal,
    };
    pub const EMPTY_NAME: Font = Font {
        size: theme::FONT_EMPTY_NAME,
        weight: pango::Weight::Light,
    };
    pub const EMPTY_HINT: Font = Font {
        size: theme::FONT_BODY + 1.0,
        weight: pango::Weight::Normal,
    };
}

/// What a cached texture is for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Key {
    Glass {
        w: u32,
        h: u32,
        radius: u32,
        tint: u32,
        scale: i32,
    },
    Icon {
        icon: Icon,
        size: u32,
        color: u32,
        scale: i32,
    },
    Lantern {
        scale: i32,
    },
    Face {
        w: u32,
        h: u32,
        scale: i32,
    },
}

pub type Cache = HashMap<Key, gdk::Texture>;

/// The colour as bits, to key a cache with it.
fn bits(c: Color) -> u32 {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    q(c.r) << 24 | q(c.g) << 16 | q(c.b) << 8 | q(c.a)
}

/// Width of the stretched middle of a glass pill in its cached texture.
const MIDDLE: f32 = 4.0;

pub struct Painter<'a> {
    pub snap: &'a gtk::Snapshot,
    pub widget: &'a gtk::Widget,
    cache: &'a RefCell<Cache>,
    /// One physical pixel in logical pixels: the width of a crisp hairline.
    pub hairline: f32,
}

impl<'a> Painter<'a> {
    pub fn new(
        snap: &'a gtk::Snapshot,
        widget: &'a gtk::Widget,
        cache: &'a RefCell<Cache>,
    ) -> Painter<'a> {
        let hairline = 1.0 / widget.scale_factor().max(1) as f32;
        Painter {
            snap,
            widget,
            cache,
            hairline,
        }
    }

    pub fn fill_rrect(&self, r: Rect, radius: f32, c: Color) {
        if r.w <= 0.0 || r.h <= 0.0 || c.a <= 0.0 {
            return;
        }
        let rect = graphene_rect(r);
        if radius <= 0.0 {
            self.snap.append_color(&rgba(c), &rect);
            return;
        }
        self.snap.push_rounded_clip(&rounded(r, radius));
        self.snap.append_color(&rgba(c), &rect);
        self.snap.pop();
    }

    pub fn fill_circle(&self, cx: f32, cy: f32, radius: f32, c: Color) {
        self.fill_rrect(
            Rect::new(cx - radius, cy - radius, 2.0 * radius, 2.0 * radius),
            radius,
            c,
        );
    }

    /// Border drawn inside `r`.
    pub fn stroke_rrect(&self, r: Rect, radius: f32, width: f32, c: Color) {
        if r.w <= 0.0 || r.h <= 0.0 || c.a <= 0.0 {
            return;
        }
        let rgba = rgba(c);
        self.snap
            .append_border(&rounded(r, radius), &[width; 4], &[rgba, rgba, rgba, rgba]);
    }

    /// Vertical four-stop wash (positions 0, .24, .68, 1 as on Windows) clipped to a rounded rect.
    pub fn wash(&self, r: Rect, radius: f32, colors: [Color; 4]) {
        let stops: Vec<gsk::ColorStop> = [0.0, 0.24, 0.68, 1.0]
            .iter()
            .zip(colors)
            .map(|(p, c)| gsk::ColorStop::new(*p, rgba(c)))
            .collect();
        let rect = graphene_rect(r);
        let clip = radius > 0.0;
        if clip {
            self.snap.push_rounded_clip(&rounded(r, radius));
        }
        self.snap.append_linear_gradient(
            &rect,
            &graphene::Point::new(r.x, r.y),
            &graphene::Point::new(r.x, r.bottom()),
            &stops,
        );
        if clip {
            self.snap.pop();
        }
    }

    /// A glass panel with its shadow, drawn once (see `raster`) and cached. A pill is cached at
    /// its minimum width and stretched in the middle (three slices), so resizing the window never
    /// draws a new texture.
    pub fn glass(&self, r: Rect, radius: f32, tint: Color) {
        let scale = self.widget.scale_factor().max(1);
        let pad = raster::GLASS_PAD;
        let radius = radius.clamp(0.0, r.w.min(r.h) / 2.0);
        let narrow = 2.0 * radius + MIDDLE;
        let tex = |w: f32| {
            let key = Key::Glass {
                w: w.to_bits(),
                h: r.h.to_bits(),
                radius: radius.to_bits(),
                tint: bits(tint),
                scale,
            };
            self.cached(key, || raster::glass(w, r.h, radius, tint, scale))
        };
        let (top, height) = (r.y - pad, r.h + 2.0 * pad);
        if r.w < narrow + 1.0 || radius <= 0.0 {
            let w = r.w.round().max(1.0);
            self.snap.append_texture(
                &tex(w),
                &graphene_rect(Rect::new(r.x - pad, top, w + 2.0 * pad, height)),
            );
            return;
        }
        let texture = tex(narrow);
        let tw = narrow + 2.0 * pad;
        let cap = pad + radius;
        let left = Rect::new(r.x - pad, top, cap, height);
        let right = Rect::new(r.x + r.w - radius, top, cap, height);
        let mid_w = r.w - 2.0 * radius;
        let full = |x: f32| graphene_rect(Rect::new(x, top, tw, height));
        self.snap.save();
        self.push_clip(left);
        self.snap.append_texture(&texture, &full(r.x - pad));
        self.pop();
        self.push_clip(right);
        self.snap
            .append_texture(&texture, &full(r.x + r.w + pad - tw));
        self.pop();
        // The middle columns are all alike: stretch a few of them across the gap.
        self.push_clip(Rect::new(r.x + radius, top, mid_w, height));
        let k = mid_w / MIDDLE;
        self.translate(r.x + radius - cap * k, top);
        self.snap.scale(k, 1.0);
        self.snap
            .append_texture(&texture, &graphene_rect(Rect::new(0.0, 0.0, tw, height)));
        self.pop();
        self.snap.restore();
    }

    /// An icon centred at (`cx`, `cy`), `size` wide; cached by shape, size and colour.
    pub fn icon(&self, icon: Icon, cx: f32, cy: f32, size: f32, c: Color) {
        self.icon_rotated(icon, cx, cy, size, c, 0.0);
    }

    /// Like [`Painter::icon`], turned clockwise by `degrees` around its centre.
    pub fn icon_rotated(&self, icon: Icon, cx: f32, cy: f32, size: f32, c: Color, degrees: f32) {
        if c.a <= 0.0 {
            return;
        }
        let scale = self.widget.scale_factor().max(1);
        let key = Key::Icon {
            icon,
            size: size.to_bits(),
            color: bits(c),
            scale,
        };
        let texture = self.cached(key, || raster::icon(icon, size, c, scale));
        let ext = size + 2.0 * raster::ICON_PAD;
        let at = Rect::new(-ext / 2.0, -ext / 2.0, ext, ext);
        if degrees == 0.0 {
            self.snap.append_texture(
                &texture,
                &graphene_rect(Rect::new(cx + at.x, cy + at.y, ext, ext)),
            );
            return;
        }
        self.snap.save();
        self.translate(cx, cy);
        self.snap.rotate(degrees);
        self.snap.append_texture(&texture, &graphene_rect(at));
        self.snap.restore();
    }

    fn cached(&self, key: Key, make: impl FnOnce() -> gdk::Texture) -> gdk::Texture {
        let mut cache = self.cache.borrow_mut();
        if let Some(t) = cache.get(&key) {
            return t.clone();
        }
        // Widths change while the window is resized: do not keep every size.
        if cache.len() > 48 {
            cache.clear();
        }
        let t = make();
        cache.insert(key, t.clone());
        t
    }

    /// The lantern picture of the empty state, `theme::LANTERN_SIZE` square, at `r`.
    pub fn lantern(&self, r: Rect) {
        let scale = self.widget.scale_factor().max(1);
        let t = self.cached(Key::Lantern { scale }, || raster::lantern(scale));
        self.snap.append_texture(&t, &graphene_rect(r));
    }

    /// The lantern of the empty state drawn so that its anchor (the middle of the lens, 90 px down
    /// the picture) is at `(cx, cy)`, `scale` times its natural size.
    pub fn lantern_at(&self, cx: f32, cy: f32, scale: f32) {
        let g = theme::LANTERN_SIZE;
        self.snap.save();
        self.translate(cx, cy);
        self.snap.scale(scale, scale);
        self.translate(-g / 2.0, -90.0);
        self.lantern(Rect::new(0.0, 0.0, g, g));
        self.snap.restore();
    }

    /// The square cover of an audio file in `r` (rounded, with a hairline border); the lantern on
    /// glass when there is none.
    pub fn audio_cover(&self, r: Rect, art: Option<&gdk::Texture>) {
        let radius = theme::AUDIO_COVER_RADIUS.min(r.w / 2.0);
        if let Some(art) = art {
            self.image(art, r, radius);
        } else {
            self.fill_rrect(r, radius, theme::FLOATING_GLASS);
            self.wash(r, radius, theme::GLASS_LIGHT);
            let (x, y) = r.center();
            self.push_clip(r.inflate(-2.0, -2.0));
            self.lantern_at(x, y, (r.w / 180.0).min(1.7));
            self.pop();
        }
        self.stroke_rrect(r, radius, self.hairline, theme::BUTTON_BORDER);
    }

    /// The amber face of a text button.
    pub fn face(&self, r: Rect) {
        let scale = self.widget.scale_factor().max(1);
        let key = Key::Face {
            w: r.w.to_bits(),
            h: r.h.to_bits(),
            scale,
        };
        let t = self.cached(key, || raster::face(r.w, r.h, scale));
        self.snap.append_texture(&t, &graphene_rect(r));
    }

    /// Hairline rim of a raised shape: bright at the top edge, fading towards the bottom.
    pub fn rim(&self, r: Rect, radius: f32) {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let [top, side, bottom, _] = theme::RIM;
        let (top, side, bottom) = (rgba(top), rgba(side), rgba(bottom));
        self.snap.append_border(
            &rounded(r, radius),
            &[self.hairline; 4],
            &[top, side, bottom, side],
        );
    }

    pub fn focus(&self, r: Rect, radius: f32) {
        self.stroke_rrect(r.inflate(3.0, 3.0), radius + 3.0, 3.0, Color::black(0.65));
        self.stroke_rrect(r.inflate(3.0, 3.0), radius + 3.0, 2.0, theme::FOCUS_RING);
    }

    /// A picture scaled to `r` with rounded corners.
    pub fn image(&self, texture: &gdk::Texture, r: Rect, radius: f32) {
        self.image_in(texture, r, r, radius);
    }

    /// A picture scaled to `r`, shown only inside `frame` with rounded corners.
    pub fn image_in(&self, texture: &gdk::Texture, r: Rect, frame: Rect, radius: f32) {
        self.snap.push_rounded_clip(&rounded(frame, radius));
        self.snap.append_texture(texture, &graphene_rect(r));
        self.snap.pop();
    }

    pub fn push_clip(&self, r: Rect) {
        self.snap.push_clip(&graphene_rect(r));
    }

    pub fn pop(&self) {
        self.snap.pop();
    }

    pub fn translate(&self, x: f32, y: f32) {
        self.snap.translate(&graphene::Point::new(x, y));
    }

    /// The arc of the "working" indicator around the origin: a bit more than a quarter turn of a
    /// circle of `radius`, 2 px thick with round ends (the shape Windows draws).
    pub fn spinner_arc(&self, radius: f32, c: Color) {
        const START: f32 = 4.4;
        const SWEEP: f32 = 1.75;
        let at = |angle: f32| (radius * angle.cos(), radius * angle.sin());
        let (x0, y0) = at(START);
        let (x1, y1) = at(START + SWEEP);
        let builder = gsk::PathBuilder::new();
        builder.move_to(x0, y0);
        builder.svg_arc_to(radius, radius, 0.0, false, true, x1, y1);
        let stroke = gsk::Stroke::new(2.0);
        stroke.set_line_cap(gsk::LineCap::Round);
        self.snap
            .append_stroke(&builder.to_path(), &stroke, &rgba(c));
    }

    fn layout(&self, text: &str, font: Font) -> pango::Layout {
        make_layout(self.widget, text, font)
    }

    /// Width of `text` in logical pixels.
    pub fn measure(&self, text: &str, font: Font) -> f32 {
        let (w, _) = self.layout(text, font).pixel_size();
        w as f32
    }

    /// Text that wraps inside the width of `r` and starts at its top; the lines past `r` are clipped.
    pub fn text_wrapped(&self, text: &str, r: Rect, font: Font, c: Color) {
        if text.is_empty() || c.a <= 0.0 {
            return;
        }
        let layout = wrapped_layout(self.widget, text, font, r.w);
        self.snap.save();
        self.snap.push_clip(&graphene_rect(r));
        self.translate(r.x, r.y);
        self.snap.append_layout(&layout, &rgba(c));
        self.snap.pop();
        self.snap.restore();
    }

    /// Number of lines `text` takes when wrapped to `width`, at most `max`.
    pub fn line_count(&self, text: &str, font: Font, width: f32, max: usize) -> usize {
        let layout = wrapped_layout(self.widget, text, font, width);
        (layout.line_count().max(1) as usize).min(max)
    }

    /// Text that wraps inside the width of `r` onto at most `max_lines` lines, the last ending in an
    /// ellipsis when the text is longer; the block is vertically centred in `r`.
    pub fn text_block(
        &self,
        text: &str,
        r: Rect,
        align: Align,
        font: Font,
        c: Color,
        max_lines: usize,
    ) {
        if text.is_empty() || c.a <= 0.0 {
            return;
        }
        let layout = wrapped_layout(self.widget, text, font, r.w);
        layout.set_ellipsize(pango::EllipsizeMode::End);
        // A negative height is a number of lines, not a size.
        layout.set_height(-(max_lines.max(1) as i32));
        layout.set_alignment(match align {
            Align::Left => pango::Alignment::Left,
            Align::Center => pango::Alignment::Center,
            Align::Right => pango::Alignment::Right,
        });
        let (_, h) = layout.pixel_size();
        self.snap.save();
        self.translate(r.x, (r.y + (r.h - h as f32) / 2.0).round());
        self.snap.append_layout(&layout, &rgba(c));
        self.snap.restore();
    }

    /// One line of text, vertically centred in `r`; clipped to `r` and ellipsized when too wide.
    pub fn text(&self, text: &str, r: Rect, align: Align, font: Font, c: Color) {
        if text.is_empty() || c.a <= 0.0 {
            return;
        }
        let layout = self.layout(text, font);
        layout.set_ellipsize(pango::EllipsizeMode::End);
        layout.set_width((r.w * pango::SCALE as f32) as i32);
        layout.set_alignment(match align {
            Align::Left => pango::Alignment::Left,
            Align::Center => pango::Alignment::Center,
            Align::Right => pango::Alignment::Right,
        });
        let (_, h) = layout.pixel_size();
        self.snap.save();
        self.translate(r.x, (r.y + (r.h - h as f32) / 2.0).round());
        self.snap.append_layout(&layout, &rgba(c));
        self.snap.restore();
    }
}

fn make_layout(widget: &gtk::Widget, text: &str, font: Font) -> pango::Layout {
    let layout = widget.create_pango_layout(Some(text));
    let mut desc = pango::FontDescription::new();
    desc.set_absolute_size(f64::from(font.size) * f64::from(pango::SCALE));
    desc.set_weight(font.weight);
    layout.set_font_description(Some(&desc));
    layout
}

fn wrapped_layout(widget: &gtk::Widget, text: &str, font: Font, width: f32) -> pango::Layout {
    let layout = make_layout(widget, text, font);
    layout.set_wrap(pango::WrapMode::WordChar);
    layout.set_width((width * pango::SCALE as f32) as i32);
    layout
}

/// Width of `text` in logical pixels, measured on `widget` (the layout is made for its screen).
pub fn text_width(widget: &gtk::Widget, text: &str, font: Font) -> f32 {
    let (w, _) = make_layout(widget, text, font).pixel_size();
    w as f32
}

/// Height in logical pixels of `text` wrapped to `width`.
pub fn wrapped_height(widget: &gtk::Widget, text: &str, font: Font, width: f32) -> f32 {
    let (_, h) = wrapped_layout(widget, text, font, width).pixel_size();
    h as f32
}
