//! The colour chain: the one definition of the order and the formulas of every colour adjustment.
//! `apply` is the exact reference, `render` (render.rs) the fast version on tables, and `glsl`
//! (glsl.rs) the same stages for the previews, with the same names and in the same order.
//!
//! Order: white and exposure in linear light, then in the encoding of the file: contrast,
//! highlights and shadows, saturation, a clamp to 0..1 (always), levels (exact), curves (a table), effect, vignette.

use super::adjustments::{Adjustments, EffectParams};
use super::colour::{ColorSpace, Transfer};
use super::curve::Spline;
use super::geometry::Geometry;
use super::power::power;
use super::white;

/// Samples per channel in the curve table.
pub const CURVE_TABLE_SIZE: usize = 1024;
/// The sRGB curve is linear up to this encoded value.
const SRGB_KNEE: f32 = 0.04045;
/// And up to this light.
const SRGB_LIGHT_KNEE: f32 = 0.003_130_8;
/// Rec. 709 weights of red, green and blue.
pub(super) const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];
/// Distance from the centre, as a fraction of the way to the corner, where the vignette starts.
pub(super) const VIGNETTE_START: f32 = 0.35;

/// One number the preview shader needs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Uniform {
    pub name: &'static str,
    pub value: f32,
    pub doc: &'static str,
}

/// Which stages do something: a stage that does nothing is skipped, so no rounding creeps in.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stages {
    pub white: bool,
    pub tone: bool,
    pub saturation: bool,
    pub levels: bool,
    pub curves: bool,
    pub effect: bool,
    pub vignette: bool,
}

impl Stages {
    pub(super) fn any(&self) -> bool {
        self.white
            || self.tone
            || self.saturation
            || self.levels
            || self.curves
            || self.effect
            || self.vignette
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn luma(e: [f32; 3]) -> f32 {
    e[0] * LUMA[0] + e[1] * LUMA[1] + e[2] * LUMA[2]
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The adjustments of one picture, ready to be applied.
#[derive(Clone, Debug)]
pub struct Chain {
    pub(super) geometry: Geometry,
    pub(super) transfer: Transfer,
    pub(super) stages: Stages,
    gain: [f32; 3],
    /// The gains as they act on encoded values: `gain ^ (1 / exponent of the transfer curve)`.
    root: [f32; 3],
    /// The encoded value above which the gained light is on the power part of the sRGB curve.
    knee: [f32; 3],
    contrast: f32,
    highlights: f32,
    shadows: f32,
    saturation: f32,
    black: f32,
    white: f32,
    inv_gamma: f32,
    /// Red, green and blue tables one after the other, each [`CURVE_TABLE_SIZE`] long.
    curves: Vec<f32>,
    effect: EffectParams,
    effect_amount: f32,
    vignette: f32,
    aspect: f32,
}

impl Chain {
    /// The chain for `adjustments` on a picture of `source` pixels (width, height) in `space`.
    pub fn new(adjustments: &Adjustments, space: &ColorSpace, source: (u32, u32)) -> Self {
        let a = adjustments.clamped();
        let transfer = space.transfer();
        let geometry = Geometry::new(&a, source.0, source.1);
        let gain = white::gains(a.temperature, a.tint, a.exposure);
        let exponent = match transfer {
            Transfer::Srgb => 2.4,
            Transfer::Gamma(g) => g,
        };
        let (width, height) = geometry.size();
        let master = Spline::new(&a.master);
        let channels = [&a.red, &a.green, &a.blue].map(Spline::new);
        let n = CURVE_TABLE_SIZE;
        let mut curves = vec![0.0; 3 * n];
        for i in 0..n {
            let through_master = master.eval(i as f32 / (n - 1) as f32);
            for (c, spline) in channels.iter().enumerate() {
                curves[c * n + i] = spline.eval(through_master);
            }
        }
        Self {
            stages: Stages {
                white: a.has_white(),
                tone: a.has_tone(),
                saturation: a.has_saturation(),
                levels: a.has_levels(),
                curves: a.has_curves(),
                effect: a.has_effect(),
                vignette: a.has_vignette(),
            },
            gain,
            root: gain.map(|g| g.powf(1.0 / exponent)),
            knee: gain.map(|g| transfer.encode(SRGB_LIGHT_KNEE / g)),
            contrast: a.contrast.exp2(),
            highlights: a.highlights,
            shadows: a.shadows,
            saturation: 1.0 + a.saturation,
            black: a.levels.black,
            white: a.levels.white,
            inv_gamma: 1.0 / a.levels.gamma,
            curves,
            effect: a.effect.params(),
            effect_amount: a.effect_amount,
            vignette: a.vignette,
            aspect: width as f32 / height as f32,
            geometry,
            transfer,
        }
    }

    /// Width and height of the edited picture.
    pub fn output_size(&self) -> (u32, u32) {
        self.geometry.size()
    }

    /// Whether any colour stage does something.
    pub(crate) fn changes_colours(&self) -> bool {
        self.stages.any()
    }

    /// The exact result for one pixel: `rgb` encoded in the file's colour space (0 to 1) and
    /// `position` in the edited picture (0 to 1 across and down). Returns encoded values, 0 to 1.
    pub fn apply(&self, rgb: [f32; 3], position: [f32; 2]) -> [f32; 3] {
        let mut lanes = rgb.map(|v| [v]);
        let [r, g, b] = &mut lanes;
        self.run(&mut [r, g, b], &[position[0]], position[1]);
        lanes.map(|v| v[0])
    }

    /// Runs the stages over a row: `e` holds red, green and blue of `x.len()` pixels, `x` their
    /// horizontal positions in the edited picture and `y` the vertical one of the row. A stage
    /// goes over the whole row before the next starts, which the compiler turns into SIMD.
    pub(super) fn run(&self, e: &mut Lanes, x: &[f32], y: f32) {
        let s = &self.stages;
        if s.white {
            for (c, lane) in e.iter_mut().enumerate() {
                for v in lane.iter_mut() {
                    *v = self.white(c, *v);
                }
            }
        }
        if s.tone {
            each(e, |_, p| self.tone(p));
        }
        if s.saturation {
            each(e, |_, p| self.saturate(p));
        }
        // Always: what a skipped neutral stage would have clamped is clamped here.
        each(e, |_, p| self.range(p));
        if s.levels {
            each(e, |_, p| self.levels(p));
        }
        if s.curves {
            each(e, |_, p| self.curves(p));
        }
        if s.effect {
            each(e, |_, p| self.effect(p));
        }
        if s.vignette {
            each(e, |i, p| self.vignette(p, [x[i], y]));
        }
        each(e, |_, p| self.range(p));
    }

    /// Decoding to linear light, the gain and encoding again, in one go: a power of a power is a
    /// product, so only a pixel that crosses the knee of the sRGB curve needs a power.
    fn white(&self, c: usize, x: f32) -> f32 {
        let (gain, root) = (self.gain[c], self.root[c]);
        let Transfer::Srgb = self.transfer else {
            return x.max(0.0) * root;
        };
        let (low_in, low_out) = (x <= SRGB_KNEE, x <= self.knee[c]);
        let same = if low_in {
            (x * gain).max(0.0)
        } else {
            (x + 0.055) * root - 0.055
        };
        let (arg, exponent) = if low_in {
            (x / 12.92 * gain, 1.0 / 2.4)
        } else {
            ((x + 0.055) / 1.055, 2.4)
        };
        let r = power(arg, exponent);
        let crossing = if low_in {
            1.055 * r - 0.055
        } else {
            12.92 * gain * r
        };
        if low_in == low_out { same } else { crossing }
    }

    fn tone(&self, e: [f32; 3]) -> [f32; 3] {
        let e = e.map(|v| (v - 0.5) * self.contrast + 0.5);
        let y = luma(e).clamp(0.0, 1.0);
        let d = (self.shadows * (1.0 - y) * (1.0 - y) + self.highlights * y * y) * 0.5;
        e.map(|v| v + d)
    }

    fn saturate(&self, e: [f32; 3]) -> [f32; 3] {
        let y = luma(e);
        e.map(|v| y + (v - y) * self.saturation)
    }

    fn range(&self, e: [f32; 3]) -> [f32; 3] {
        e.map(|v| v.clamp(0.0, 1.0))
    }

    fn levels(&self, e: [f32; 3]) -> [f32; 3] {
        e.map(|v| {
            let t = ((v - self.black) / (self.white - self.black)).clamp(0.0, 1.0);
            power(t, self.inv_gamma)
        })
    }

    fn curves(&self, e: [f32; 3]) -> [f32; 3] {
        let last = (CURVE_TABLE_SIZE - 1) as f32;
        std::array::from_fn(|c| {
            let f = e[c].clamp(0.0, 1.0) * last;
            let i = (f as usize).min(CURVE_TABLE_SIZE - 2);
            let table = &self.curves[c * CURVE_TABLE_SIZE..];
            lerp(table[i], table[i + 1], f - i as f32)
        })
    }

    fn effect(&self, e: [f32; 3]) -> [f32; 3] {
        let y = luma(e);
        let p = &self.effect;
        std::array::from_fn(|c| {
            let target = p.lift + (y + (e[c] - y) * p.saturation) * p.multiply[c];
            e[c] + (target - e[c]) * self.effect_amount
        })
    }

    fn vignette(&self, e: [f32; 3], position: [f32; 2]) -> [f32; 3] {
        let (x, y) = ((position[0] - 0.5) * self.aspect, position[1] - 0.5);
        let corner = 0.5 * (self.aspect * self.aspect + 1.0).sqrt();
        let d = (x * x + y * y).sqrt() / corner;
        let v = 1.0 - self.vignette * smoothstep(VIGNETTE_START, 1.0, d);
        e.map(|c| c * v)
    }

    /// The curves as a texture: [`CURVE_TABLE_SIZE`] pixels of red, green, blue and alpha (always
    /// full), 16 bits each.
    pub fn curve_table(&self) -> Vec<u16> {
        let n = CURVE_TABLE_SIZE;
        let mut table = Vec::with_capacity(n * 4);
        for i in 0..n {
            for c in 0..3 {
                table.push((self.curves[c * n + i].clamp(0.0, 1.0) * 65_535.0).round() as u16);
            }
            table.push(u16::MAX);
        }
        table
    }

    /// The numbers of the preview shader, in the order of the GLSL declarations.
    pub fn uniforms(&self) -> Vec<Uniform> {
        let u = |name, value, doc| Uniform { name, value, doc };
        vec![
            u(
                "edit_transfer_gamma",
                self.transfer.gamma_uniform(),
                "Exponent of the file's transfer curve; 0 for the sRGB curve.",
            ),
            u(
                "edit_gain_r",
                self.gain[0],
                "Gain of red in linear light: white balance and exposure.",
            ),
            u(
                "edit_gain_g",
                self.gain[1],
                "Gain of green in linear light.",
            ),
            u("edit_gain_b", self.gain[2], "Gain of blue in linear light."),
            u(
                "edit_contrast",
                self.contrast,
                "Factor on the distance from mid grey (2 to the contrast).",
            ),
            u("edit_highlights", self.highlights, "Highlights, -1 to 1."),
            u("edit_shadows", self.shadows, "Shadows, -1 to 1."),
            u(
                "edit_saturation",
                self.saturation,
                "Factor on the distance from the luma (1 plus the saturation).",
            ),
            u("edit_black_point", self.black, "Black point of the levels."),
            u("edit_white_point", self.white, "White point of the levels."),
            u(
                "edit_inv_gamma",
                self.inv_gamma,
                "One over the gamma of the levels.",
            ),
            u(
                "edit_effect_amount",
                self.effect_amount,
                "How much of the effect, 0 to 1.",
            ),
            u(
                "edit_effect_saturation",
                self.effect.saturation,
                "Saturation factor of the effect.",
            ),
            u(
                "edit_effect_mul_r",
                self.effect.multiply[0],
                "Red factor of the effect.",
            ),
            u(
                "edit_effect_mul_g",
                self.effect.multiply[1],
                "Green factor of the effect.",
            ),
            u(
                "edit_effect_mul_b",
                self.effect.multiply[2],
                "Blue factor of the effect.",
            ),
            u(
                "edit_effect_lift",
                self.effect.lift,
                "Light added by the effect.",
            ),
            u(
                "edit_vignette_amount",
                self.vignette,
                "Darkening of the corners, 0 to 1.",
            ),
            u(
                "edit_aspect",
                self.aspect,
                "Width over height of the edited picture.",
            ),
        ]
    }

    /// The GLSL of the colour function, see [`super::glsl::glsl`].
    pub fn glsl() -> String {
        super::glsl::glsl()
    }
}

#[cfg(test)]
impl Chain {
    /// The same chain with every stage run, neutral or not (what the shader does).
    pub(super) fn with_every_stage(mut self) -> Self {
        self.stages = Stages {
            white: true,
            tone: true,
            saturation: true,
            levels: true,
            curves: true,
            effect: true,
            vignette: true,
        };
        self
    }
}

/// Red, green and blue of a row of pixels.
pub(super) type Lanes<'a> = [&'a mut [f32]; 3];

/// `f(index, pixel)` for every pixel of the row, stored back.
fn each(e: &mut Lanes, f: impl Fn(usize, [f32; 3]) -> [f32; 3]) {
    let [r, g, b] = e;
    for (i, ((r, g), b)) in r.iter_mut().zip(g.iter_mut()).zip(b.iter_mut()).enumerate() {
        [*r, *g, *b] = f(i, [*r, *g, *b]);
    }
}
