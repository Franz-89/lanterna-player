//! The preview of an edited picture on the graphics card: where its pixels come from and the shader
//! that colours them, from the same [`Geometry`] and [`Chain`] as the saved file.
//!
//! - Where mpv draws with user hooks (gpu-next) there are two: [`geometry_hook`] on the picture and
//!   [`colour_hook`] on the screen. Every number is a dynamic parameter ([`Frame::hook_numbers`]), only
//!   the curves are in the text of the hook. A picture that is only turned is mpv's to turn and to
//!   scale (`video-rotate`). For the rest (mirror, straighten, crop) mpv stretches the picture over
//!   the window (`keepaspect=no`) and the geometry hook gives it a picture of the size of the window,
//!   in which it has put every pixel, zoom and pan included.
//! - Where the host draws mpv's picture itself (the render API, whose renderer has no such
//!   parameters) one fragment shader does everything: [`edit_pass_glsl`] with an [`EditPass`].
//!
//! mpv's zoom, pan and `video-crop` are not used with the geometry hook: they cut the picture before the
//! hooks, so a mirrored or straightened picture would miss the pixels it needs from outside the cut.

use std::fmt::Write;
use std::sync::Arc;

use super::adjustments::{Adjustments, Crop};
use super::chain::{CURVE_TABLE_SIZE, Chain};
use super::colour::{ColorSpace, Transfer};
use super::geometry::{Affine, Geometry, IDENTITY, compose};
use super::glsl::glsl;

/// A position in a turned picture (0 to 1) to the one before the clockwise turn of `quarters`.
fn unturn(quarters: u32) -> Affine {
    match quarters % 4 {
        1 => [0.0, 1.0, 0.0, -1.0, 0.0, 1.0],
        2 => [-1.0, 0.0, 1.0, 0.0, -1.0, 1.0],
        3 => [0.0, -1.0, 1.0, 1.0, 0.0, 0.0],
        _ => IDENTITY,
    }
}

/// A position in the upright picture (0 to 1) to the one in the pixels as they are stored, for the
/// EXIF `orientation`.
fn to_stored(orientation: u8) -> Affine {
    match orientation {
        2 => [-1.0, 0.0, 1.0, 0.0, 1.0, 0.0],
        3 => unturn(2),
        4 => [1.0, 0.0, 0.0, 0.0, -1.0, 1.0],
        5 => [0.0, 1.0, 0.0, 1.0, 0.0, 0.0],
        6 => unturn(1),
        7 => [0.0, -1.0, 1.0, -1.0, 0.0, 1.0],
        8 => unturn(3),
        _ => IDENTITY,
    }
}

/// The EXIF orientation of a clockwise turn of `quarters`.
pub(crate) const fn orientation_of_turn(quarters: u32) -> u8 {
    match quarters % 4 {
        1 => 6,
        2 => 3,
        3 => 8,
        _ => 1,
    }
}

const fn swapped((w, h): (u32, u32), swap: bool) -> (u32, u32) {
    if swap { (h, w) } else { (w, h) }
}

/// The picture mpv holds, as it was decoded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Decoded {
    /// Its pixels, before any rotation.
    pub(crate) size: (u32, u32),
    /// How the stored pixels become the upright picture of the file (EXIF, 1 to 8).
    pub(crate) orientation: u8,
    /// The quarter turns clockwise mpv makes when `video-rotate` is 0.
    pub(crate) turned: u32,
    /// mpv knows other primaries than those of the screen from the picture's own tags. The renderer
    /// for hosts makes them the screen's only then: it does not read an embedded profile.
    pub(crate) converted: bool,
}

impl Decoded {
    /// The size of the upright picture.
    pub(crate) fn upright(&self) -> (u32, u32) {
        swapped(self.size, self.orientation >= 5)
    }
}

/// One picture of the preview.
#[derive(Clone, Debug)]
pub(crate) struct Frame<'a> {
    pub(crate) adjustments: &'a Adjustments,
    pub(crate) space: &'a ColorSpace,
    /// Width and height of the picture of the file, upright.
    pub(crate) source: (u32, u32),
    pub(crate) decoded: Decoded,
    /// `video-rotate` in quarter turns for a session that turned nothing yet.
    pub(crate) base_turns: u32,
    /// The crop tool is open: the whole picture is shown.
    pub(crate) whole: bool,
    /// The colours as they were (the button that compares is held).
    pub(crate) compare: bool,
    /// The picture has an alpha channel, so the corners straightening leaves are transparent.
    pub(crate) alpha: bool,
}

/// How mpv is to place the picture for a [`Frame`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Place {
    /// `video-rotate` in quarter turns.
    pub(crate) turns: u32,
    /// The geometry hook places the picture: mpv only stretches it over the window.
    pub(crate) moved: bool,
}

/// Where the edited picture lies on the surface, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct View {
    /// Left, top, width and height; parts of it may be outside.
    pub(crate) picture: [f64; 4],
    pub(crate) surface: (f64, f64),
}

/// Start and length along each axis: a position `p` becomes `start + length * p`.
type Span = [f64; 4];

type Numbers = Vec<(&'static str, f64)>;

const MAP: [&str; 6] = [
    "edit_map_a",
    "edit_map_b",
    "edit_map_c",
    "edit_map_d",
    "edit_map_e",
    "edit_map_f",
];
const INTO_FILE: [&str; 9] = [
    "edit_in_00",
    "edit_in_01",
    "edit_in_02",
    "edit_in_10",
    "edit_in_11",
    "edit_in_12",
    "edit_in_20",
    "edit_in_21",
    "edit_in_22",
];
const OUT_OF_FILE: [&str; 9] = [
    "edit_out_00",
    "edit_out_01",
    "edit_out_02",
    "edit_out_10",
    "edit_out_11",
    "edit_out_12",
    "edit_out_20",
    "edit_out_21",
    "edit_out_22",
];
/// From a position on the surface to the one in the shown picture, both 0 to 1.
const VIEW: [&str; 6] = [
    "edit_view_a",
    "edit_view_b",
    "edit_view_c",
    "edit_view_d",
    "edit_view_e",
    "edit_view_f",
];
/// How the pixels are taken.
const SAMPLING: [&str; 3] = ["edit_exact", "edit_empty", "edit_shrink"];
const HOOK_ONLY: [&str; 3] = ["edit_move", "edit_width", "edit_height"];
/// From a position in what the colour hook sees to the one in the shown picture.
const SEEN: [&str; 4] = ["edit_see_x", "edit_see_y", "edit_see_w", "edit_see_h"];
/// From a position in the shown picture to the one in the edited picture.
const POSITION: [&str; 4] = ["edit_at_x", "edit_at_y", "edit_at_w", "edit_at_h"];
const TEXTURE: [&str; 2] = ["edit_texture_w", "edit_texture_h"];

fn near(a: &Affine, b: &Affine) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9)
}

/// Whether the colours are sRGB up to the rounding of a profile.
fn is_srgb(space: &ColorSpace) -> bool {
    let one = |(r, row): (usize, &[f32; 3])| {
        let off = |(c, v): (usize, &f32)| (v - f32::from(u8::from(r == c))).abs();
        row.iter().enumerate().map(off).all(|d| d < 0.002)
    };
    space.transfer() == Transfer::Srgb && space.to_srgb().iter().enumerate().all(one)
}

impl View {
    /// From a position on the surface to the one in the picture, both 0 to 1.
    fn into_picture(self) -> Affine {
        let [x, y, w, h] = self.picture;
        let (sw, sh) = self.surface;
        [sw / w, 0.0, -x / w, 0.0, sh / h, -y / h]
    }

    /// The part of the picture that is on the surface.
    fn visible(&self) -> Span {
        let axis = |start: f64, length: f64, surface: f64| {
            let (from, to) = (start.max(0.0), (start + length).min(surface));
            if to > from {
                ((from - start) / length, (to - from) / length)
            } else {
                (0.0, 1.0)
            }
        };
        let [x, y, w, h] = self.picture;
        let (left, width) = axis(x, w, self.surface.0);
        let (top, height) = axis(y, h, self.surface.1);
        [left, top, width, height]
    }
}

impl Frame<'_> {
    fn shown_adjustments(&self) -> Adjustments {
        let mut a = self.adjustments.clamped();
        if self.whole {
            a.crop = Crop::FULL;
        }
        a
    }

    fn geometry(&self) -> Geometry {
        Geometry::new(&self.shown_adjustments(), self.source.0, self.source.1)
    }

    /// The size of the picture shown, in pixels of the file, upright.
    pub(crate) fn size(&self) -> (u32, u32) {
        self.geometry().size()
    }

    fn turns(&self) -> u32 {
        (self.base_turns + u32::from(self.adjustments.clamped().turns)) % 4
    }

    /// One pixel of the picture mpv holds is one of the file.
    fn same_pixels(&self) -> bool {
        self.decoded.upright() == self.source
    }

    pub(crate) fn place(&self) -> Place {
        // What the screen shows when mpv only turns the picture.
        let upright = unturn(4 - (self.decoded.turned + self.turns()) % 4);
        let map = compose(
            &to_stored(self.decoded.orientation),
            &compose(&self.geometry().normalised(), &upright),
        );
        Place {
            turns: self.turns(),
            moved: !near(&map, &IDENTITY),
        }
    }

    /// [`SAMPLING`] for a picture whose pixels are `texels` for each of the file.
    fn sampling(&self, geometry: &Geometry, view: &View, texels: f64) -> [f64; 3] {
        let across = f64::from(geometry.size().0) * texels;
        let on_screen = view.picture[2].max(1.0);
        let one_to_one = (across - on_screen).abs() < 0.5;
        let exact = geometry.is_lossless() && self.same_pixels() && one_to_one;
        // Only there the corners a straightened picture leaves are seen.
        let empty = !geometry.is_lossless() && (self.whole || self.alpha);
        [
            f64::from(u8::from(exact)),
            f64::from(u8::from(empty)),
            across / on_screen,
        ]
    }

    /// Where in the edited picture (0 to 1; the vignette is centred on it) the shown picture lies.
    fn position_of_shown(&self) -> Span {
        let c = if self.whole {
            self.adjustments.clamped().crop
        } else {
            Crop::FULL
        };
        let (w, h) = (f64::from(c.width), f64::from(c.height));
        [-f64::from(c.x) / w, -f64::from(c.y) / h, 1.0 / w, 1.0 / h]
    }

    fn colour_numbers(&self, on_screen: bool, numbers: &mut Numbers) {
        let chain = Chain::new(self.adjustments, self.space, self.source);
        let on = !self.compare && chain.changes_colours();
        numbers.push(("edit_on", f64::from(u8::from(on))));
        numbers.extend(
            chain
                .uniforms()
                .iter()
                .map(|u| (u.name, f64::from(u.value))),
        );
        let (to, from) = (self.space.to_srgb(), self.space.from_srgb());
        let wide = on_screen && !is_srgb(self.space);
        numbers.push(("edit_wide", f64::from(u8::from(wide))));
        for (names, matrix) in [(INTO_FILE, from), (OUT_OF_FILE, to)] {
            let values = matrix.iter().flatten().map(|v| f64::from(*v));
            numbers.extend(names.into_iter().zip(values));
        }
        numbers.extend(POSITION.into_iter().zip(self.position_of_shown()));
    }

    /// The parameters of both hooks.
    pub(crate) fn hook_numbers(&self, view: &View) -> Numbers {
        let geometry = self.geometry();
        let place = self.place();
        let quarters = (self.decoded.turned + place.turns) % 4;
        // The hook's picture is the window before mpv turns it.
        let shown = compose(&view.into_picture(), &unturn(4 - quarters));
        let map = compose(
            &compose(&to_stored(self.decoded.orientation), &geometry.normalised()),
            &shown,
        );
        let (width, height) = if quarters % 2 == 1 {
            (view.surface.1, view.surface.0)
        } else {
            view.surface
        };
        let moved = f64::from(u8::from(place.moved));
        let mut numbers: Numbers = HOOK_ONLY.into_iter().zip([moved, width, height]).collect();
        let texels = f64::from(self.decoded.upright().0) / f64::from(self.source.0);
        numbers.extend(
            SAMPLING
                .into_iter()
                .zip(self.sampling(&geometry, view, texels)),
        );
        numbers.extend(MAP.into_iter().zip(map));
        numbers.extend(VIEW.into_iter().zip(shown));
        // The colour hook sees the part of mpv's picture that is on screen, already scaled and
        // transposed but not yet flipped: a turn leaves its axes running backwards.
        let [x, y, w, h] = if place.moved {
            let [w, _, x, _, h, y] = view.into_picture();
            [x, y, w, h]
        } else {
            view.visible()
        };
        let (x, w) = if matches!(quarters, 1 | 2) {
            (x + w, -w)
        } else {
            (x, w)
        };
        let (y, h) = if matches!(quarters, 2 | 3) {
            (y + h, -h)
        } else {
            (y, h)
        };
        numbers.extend(SEEN.into_iter().zip([x, y, w, h]));
        self.colour_numbers(true, &mut numbers);
        numbers
    }

    /// The curves as [`Chain::curve_table`] gives them.
    pub(crate) fn curve_table(&self) -> Vec<u16> {
        Chain::new(self.adjustments, self.space, self.source).curve_table()
    }

    /// The size of the picture mpv draws for the host's pass: upright, before any adjustment.
    pub(crate) fn pass_picture(&self) -> (u32, u32) {
        let quarters = self.decoded.turned + self.base_turns;
        swapped(self.decoded.size, quarters % 2 == 1)
    }

    /// The numbers of the host's pass.
    pub(crate) fn pass_numbers(&self, view: &View) -> Numbers {
        let geometry = self.geometry();
        // What mpv draws is the decoded picture with the turns it makes.
        let drawn = unturn(4 - (self.decoded.turned + self.base_turns) % 4);
        let shown = view.into_picture();
        let map = compose(
            &compose(&drawn, &to_stored(self.decoded.orientation)),
            &compose(&geometry.normalised(), &shown),
        );
        let (tw, th) = self.pass_picture();
        let texels = f64::from(tw.max(th)) / f64::from(self.source.0.max(self.source.1));
        let mut numbers: Numbers = TEXTURE
            .into_iter()
            .zip([f64::from(tw), f64::from(th)])
            .collect();
        numbers.extend(
            SAMPLING
                .into_iter()
                .zip(self.sampling(&geometry, view, texels)),
        );
        numbers.extend(MAP.into_iter().zip(map));
        numbers.extend(VIEW.into_iter().zip(shown));
        self.colour_numbers(self.decoded.converted, &mut numbers);
        numbers
    }
}

/// The numbers as the value of mpv's `glsl-shader-opts`.
pub(crate) fn hook_options(numbers: &[(&'static str, f64)]) -> String {
    let mut text = String::with_capacity(numbers.len() * 24);
    for (name, value) in numbers {
        let comma = if text.is_empty() { "" } else { "," };
        let _ = write!(text, "{comma}{name}={value:.9}");
    }
    text
}

fn colour_names() -> Vec<&'static str> {
    let chain = Chain::new(&Adjustments::default(), &ColorSpace::srgb(), (1, 1));
    let mut names = vec!["edit_on", "edit_wide"];
    names.extend(chain.uniforms().iter().map(|u| u.name));
    names.extend(INTO_FILE);
    names.extend(OUT_OF_FILE);
    names.extend(POSITION);
    names
}

fn parameters(names: &[&str]) -> String {
    names.iter().fold(String::new(), |mut text, name| {
        let _ = write!(
            text,
            "//!PARAM {name}\n//!TYPE DYNAMIC float\n//!MINIMUM -1000000\n//!MAXIMUM 1000000\n1.0\n\n"
        );
        text
    })
}

const SAMPLE: &str = include_str!("../../../shaders/edit-sample.glsl");
const SCREEN: &str = include_str!("../../../shaders/edit-screen.glsl");
const HOST_MAIN: &str = include_str!("../../../shaders/edit-host-main.glsl");

/// The mpv user shader that moves the pixels.
pub(crate) fn geometry_hook() -> String {
    let names: Vec<&str> = HOOK_ONLY
        .into_iter()
        .chain(SAMPLING)
        .chain(MAP)
        .chain(VIEW)
        .collect();
    format!(
        "{}//!HOOK MAIN\n//!BIND HOOKED\n//!WHEN edit_move 0.5 >\n//!WIDTH edit_width\n\
         //!HEIGHT edit_height\n//!DESC photo editor: geometry\n\
         #define edit_size HOOKED_size\n#define edit_texture(uv) HOOKED_tex(uv)\n{SAMPLE}\n\
         vec4 hook() {{\n    \
         return edit_drawn(HOOKED_pos, 1.0 / vec2(edit_width, edit_height));\n}}\n",
        parameters(&names)
    )
}

/// The mpv user shader that colours the picture on screen, with `curves` ([`Frame::curve_table`]).
pub(crate) fn colour_hook(curves: &[u16]) -> String {
    let names: Vec<&str> = SEEN.into_iter().chain(colour_names()).collect();
    let mut table = String::with_capacity(curves.len() * 4);
    for byte in curves.iter().flat_map(|v| v.to_le_bytes()) {
        let _ = write!(table, "{byte:02x}");
    }
    format!(
        "{}//!TEXTURE EDIT_CURVES\n//!SIZE {CURVE_TABLE_SIZE} 1\n//!FORMAT rgba16\n\
         //!FILTER LINEAR\n//!BORDER CLAMP\n{table}\n\n\
         //!HOOK OUTPUT\n//!BIND HOOKED\n//!BIND EDIT_CURVES\n//!DESC photo editor: colours\n\
         vec3 edit_curve_fetch(vec3 at) {{\n    \
         return vec3(EDIT_CURVES_tex(vec2(at.r, 0.5)).r, EDIT_CURVES_tex(vec2(at.g, 0.5)).g,\n        \
         EDIT_CURVES_tex(vec2(at.b, 0.5)).b);\n}}\n\n{}{SCREEN}\n\
         vec4 hook() {{\n    vec4 c = HOOKED_texOff(0);\n    \
         return vec4(edit_on_screen(c.rgb, vec2(edit_see_x, edit_see_y) + vec2(edit_see_w, edit_see_h) \
         * HOOKED_pos), c.a);\n}}\n",
        parameters(&names),
        glsl()
    )
}

/// What a host that draws mpv's picture itself needs for one picture of the photo editor
/// ([`crate::Player::edit_pass`]).
///
/// mpv draws the picture into a texture of `picture` pixels ([`crate::Player::render_frame`] with
/// `flip_y` false, so its first row is the top one). The program of [`edit_pass_glsl`] then draws one
/// triangle over the surface with: `uTex` that texture, `uCurves` a texture of [`CURVE_TABLE_SIZE`] x 1 pixels made of `curves` (RGBA,
/// 16 bits each, linear filter, clamped edges), `uTarget` the size of the surface in pixels, `uFlip`
/// 1 when the first row of the surface is the top one, and each of `uniforms` by its name.
#[derive(Clone, Debug)]
pub struct EditPass {
    pub picture: (u32, u32),
    pub uniforms: Vec<(&'static str, f32)>,
    pub curves: Arc<Vec<u16>>,
    /// Changes with `curves`: the texture is made again only then.
    pub curves_revision: u64,
    /// Changes with every change of the adjustments.
    pub revision: u64,
}

/// The fragment shader of the pass: desktop GL from 3.2 core up, or GLES 3.0 with `es`.
pub fn edit_pass_glsl(es: bool) -> String {
    let version = if es {
        "#version 300 es\nprecision highp float;\nprecision highp int;\nprecision highp sampler2D;\n"
    } else {
        "#version 150\n"
    };
    let mut names: Vec<&str> = TEXTURE
        .into_iter()
        .chain(SAMPLING)
        .chain(MAP)
        .chain(VIEW)
        .collect();
    names.extend(colour_names());
    let uniforms = names.iter().fold(String::new(), |mut text, name| {
        let _ = writeln!(text, "uniform float {name};");
        text
    });
    format!(
        "{version}uniform sampler2D uTex;\nuniform sampler2D uCurves;\nuniform vec2 uTarget;\n\
         uniform float uFlip;\n{uniforms}out vec4 fragColor;\n\n\
         #define edit_size vec2(edit_texture_w, edit_texture_h)\n\
         #define edit_texture(uv) texture(uTex, uv)\n{SAMPLE}\n\
         vec3 edit_curve_fetch(vec3 at) {{\n    \
         return vec3(texture(uCurves, vec2(at.r, 0.5)).r, texture(uCurves, vec2(at.g, 0.5)).g,\n        \
         texture(uCurves, vec2(at.b, 0.5)).b);\n}}\n\n{}{SCREEN}{HOST_MAIN}",
        glsl()
    )
}

/// `numbers` as the uniforms of an [`EditPass`].
pub(crate) fn uniforms(numbers: Numbers) -> Vec<(&'static str, f32)> {
    numbers
        .into_iter()
        .map(|(name, value)| (name, value as f32))
        .collect()
}
