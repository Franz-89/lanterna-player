//! The values the user sets: plain numbers, `Default` changes nothing.

use super::curve::Curve;

/// Largest straighten angle in degrees, either way.
pub const MAX_STRAIGHTEN: f32 = 45.0;
/// Smallest side of the crop, as a fraction of the turned picture.
const MIN_CROP: f32 = 0.001;
/// Smallest distance between the black and the white of the levels.
pub(crate) const MIN_LEVELS_SPAN: f32 = 0.05;
/// Values closer to neutral than this count as unchanged.
const NEUTRAL: f32 = 1e-6;

/// A rectangle of the turned picture, each number as a fraction (0..=1) of its width or height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crop {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Crop {
    /// The whole picture.
    pub const FULL: Crop = Crop {
        x: 0.0,
        y: 0.0,
        width: 1.0,
        height: 1.0,
    };

    /// Inside the picture, at least a tiny size; numbers that are not numbers become the whole.
    pub fn clamped(self) -> Self {
        let side = |size: f32| {
            if size.is_finite() {
                size.clamp(MIN_CROP, 1.0)
            } else {
                1.0
            }
        };
        let (width, height) = (side(self.width), side(self.height));
        let start = |at: f32, size: f32| {
            if at.is_finite() {
                at.clamp(0.0, 1.0 - size)
            } else {
                0.0
            }
        };
        Self {
            x: start(self.x, width),
            y: start(self.y, height),
            width,
            height,
        }
    }
}

/// Black point, gamma and white point, applied to the encoded values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Levels {
    pub black: f32,
    pub gamma: f32,
    pub white: f32,
}

impl Default for Levels {
    fn default() -> Self {
        Self {
            black: 0.0,
            gamma: 1.0,
            white: 1.0,
        }
    }
}

/// A look put over the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Effect {
    #[default]
    None,
    BlackWhite,
    Sepia,
    Warm,
    Cool,
    Vintage,
}

/// What an effect does to a colour `e` with luma `y`: `lift + (y + (e - y) * saturation) * multiply`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectParams {
    pub saturation: f32,
    pub multiply: [f32; 3],
    pub lift: f32,
}

impl Effect {
    /// The numbers of the effect (the neutral ones for [`Effect::None`]).
    pub fn params(self) -> EffectParams {
        let (saturation, multiply, lift) = match self {
            Effect::None => (1.0, [1.0, 1.0, 1.0], 0.0),
            Effect::BlackWhite => (0.0, [1.0, 1.0, 1.0], 0.0),
            Effect::Sepia => (0.0, [1.0, 0.8, 0.55], 0.0),
            Effect::Warm => (1.0, [1.0, 0.92, 0.78], 0.0),
            Effect::Cool => (1.0, [0.82, 0.94, 1.0], 0.0),
            Effect::Vintage => (0.65, [0.94, 0.88, 0.78], 0.06),
        };
        EffectParams {
            saturation,
            multiply,
            lift,
        }
    }
}

/// Every adjustment of a photo. Ranges are in the field notes; [`Adjustments::clamped`] enforces them.
#[derive(Clone, Debug, PartialEq)]
pub struct Adjustments {
    /// Quarter turns clockwise, 0..=3.
    pub turns: u8,
    /// Left to right mirror, after the turns.
    pub mirror: bool,
    /// Degrees clockwise, -45..=45, after the mirror.
    pub straighten: f32,
    /// The part kept, of the turned picture.
    pub crop: Crop,
    /// Cooler (-1) to warmer (1).
    pub temperature: f32,
    /// Greener (-1) to more magenta (1).
    pub tint: f32,
    /// Stops of light, -3..=3.
    pub exposure: f32,
    /// -1..=1.
    pub contrast: f32,
    /// Darker (-1) to brighter (1) highlights.
    pub highlights: f32,
    /// Darker (-1) to brighter (1) shadows.
    pub shadows: f32,
    /// -1..=1.
    pub saturation: f32,
    pub levels: Levels,
    pub master: Curve,
    pub red: Curve,
    pub green: Curve,
    pub blue: Curve,
    pub effect: Effect,
    /// How much of the effect, 0..=1.
    pub effect_amount: f32,
    /// Darkening of the corners, 0..=1.
    pub vignette: f32,
}

impl Default for Adjustments {
    fn default() -> Self {
        Self {
            turns: 0,
            mirror: false,
            straighten: 0.0,
            crop: Crop::FULL,
            temperature: 0.0,
            tint: 0.0,
            exposure: 0.0,
            contrast: 0.0,
            highlights: 0.0,
            shadows: 0.0,
            saturation: 0.0,
            levels: Levels::default(),
            master: Curve::default(),
            red: Curve::default(),
            green: Curve::default(),
            blue: Curve::default(),
            effect: Effect::None,
            effect_amount: 1.0,
            vignette: 0.0,
        }
    }
}

/// `v` inside `lo..=hi`; a number that is not a number becomes `fallback`.
fn limit(v: f32, lo: f32, hi: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        fallback
    }
}

impl Adjustments {
    /// The same adjustments with every value inside its range and every number a real one.
    pub fn clamped(&self) -> Self {
        let mut levels = Levels {
            black: limit(self.levels.black, 0.0, 0.95, 0.0),
            gamma: limit(self.levels.gamma, 0.1, 10.0, 1.0),
            white: limit(self.levels.white, 0.05, 1.0, 1.0),
        };
        if levels.white - levels.black < MIN_LEVELS_SPAN {
            levels.black = (levels.white - MIN_LEVELS_SPAN).max(0.0);
            levels.white = levels.black + MIN_LEVELS_SPAN;
        }
        Self {
            turns: self.turns % 4,
            mirror: self.mirror,
            straighten: limit(self.straighten, -MAX_STRAIGHTEN, MAX_STRAIGHTEN, 0.0),
            crop: self.crop.clamped(),
            temperature: limit(self.temperature, -1.0, 1.0, 0.0),
            tint: limit(self.tint, -1.0, 1.0, 0.0),
            exposure: limit(self.exposure, -3.0, 3.0, 0.0),
            contrast: limit(self.contrast, -1.0, 1.0, 0.0),
            highlights: limit(self.highlights, -1.0, 1.0, 0.0),
            shadows: limit(self.shadows, -1.0, 1.0, 0.0),
            saturation: limit(self.saturation, -1.0, 1.0, 0.0),
            levels,
            master: self.master.clamped(),
            red: self.red.clamped(),
            green: self.green.clamped(),
            blue: self.blue.clamped(),
            effect: self.effect,
            effect_amount: limit(self.effect_amount, 0.0, 1.0, 1.0),
            vignette: limit(self.vignette, 0.0, 1.0, 0.0),
        }
    }

    /// Nothing is changed: the picture comes out as it went in.
    pub fn is_identity(&self) -> bool {
        let a = self.clamped();
        !a.moves_pixels() && !a.has_colour()
    }

    /// Turn, mirror, straighten or crop is set.
    pub(crate) fn moves_pixels(&self) -> bool {
        self.turns != 0 || self.mirror || self.straighten.abs() > NEUTRAL || self.crop != Crop::FULL
    }

    /// Any colour stage does something.
    pub(super) fn has_colour(&self) -> bool {
        self.has_white()
            || self.has_tone()
            || self.has_saturation()
            || self.has_levels()
            || self.has_curves()
            || self.has_effect()
            || self.has_vignette()
    }

    pub(super) fn has_white(&self) -> bool {
        [self.temperature, self.tint, self.exposure]
            .iter()
            .any(|v| v.abs() > NEUTRAL)
    }

    pub(super) fn has_tone(&self) -> bool {
        [self.contrast, self.highlights, self.shadows]
            .iter()
            .any(|v| v.abs() > NEUTRAL)
    }

    pub(super) fn has_saturation(&self) -> bool {
        self.saturation.abs() > NEUTRAL
    }

    pub(super) fn has_levels(&self) -> bool {
        let l = self.levels;
        l.black.abs() > NEUTRAL
            || (l.gamma - 1.0).abs() > NEUTRAL
            || (l.white - 1.0).abs() > NEUTRAL
    }

    pub(super) fn has_curves(&self) -> bool {
        [&self.master, &self.red, &self.green, &self.blue]
            .iter()
            .any(|c| !c.is_identity())
    }

    pub(super) fn has_effect(&self) -> bool {
        self.effect != Effect::None && self.effect_amount > NEUTRAL
    }

    pub(super) fn has_vignette(&self) -> bool {
        self.vignette > NEUTRAL
    }
}
