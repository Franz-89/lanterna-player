//! The sliders: what each one sets, its range in the unit it shows, and how its value is written.

use super::PartId;
use crate::common::messages::Word;
use crate::image::edit::{Adjustments, MAX_STRAIGHTEN, MIN_LEVELS_SPAN};
use crate::input::Texts;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Slider {
    Straighten,
    Exposure,
    Contrast,
    Highlights,
    Shadows,
    Temperature,
    Tint,
    Saturation,
    Black,
    Midtones,
    White,
    EffectAmount,
    Vignette,
}

/// How a slider moves.
pub(super) struct Scale {
    pub(super) min: f64,
    pub(super) max: f64,
    /// The value that changes nothing.
    pub(super) neutral: f64,
    pub(super) step: f64,
    pub(super) page: f64,
    decimals: usize,
    /// Positive values carry their sign.
    signed: bool,
    unit: &'static str,
    /// The filled part starts here; the neutral value of most.
    filled_from: f64,
    /// Equal ways are equal factors.
    log: bool,
}

/// -100 to 100 around 0.
const PERCENT: Scale = Scale {
    min: -100.0,
    max: 100.0,
    neutral: 0.0,
    step: 1.0,
    page: 10.0,
    decimals: 0,
    signed: true,
    unit: "",
    filled_from: 0.0,
    log: false,
};

const AMOUNT: Scale = Scale {
    min: 0.0,
    signed: false,
    ..PERCENT
};

/// The levels, as the 256 values of the histogram.
const LEVEL: Scale = Scale {
    max: 255.0,
    ..AMOUNT
};

impl Slider {
    pub(super) const fn of(part: PartId) -> Option<Self> {
        Some(match part {
            PartId::Straighten => Self::Straighten,
            PartId::Exposure => Self::Exposure,
            PartId::Contrast => Self::Contrast,
            PartId::Highlights => Self::Highlights,
            PartId::Shadows => Self::Shadows,
            PartId::Temperature => Self::Temperature,
            PartId::Tint => Self::Tint,
            PartId::Saturation => Self::Saturation,
            PartId::Black => Self::Black,
            PartId::Midtones => Self::Midtones,
            PartId::White => Self::White,
            PartId::EffectAmount => Self::EffectAmount,
            PartId::Vignette => Self::Vignette,
            _ => return None,
        })
    }

    pub(super) const fn scale(self) -> Scale {
        match self {
            Self::Straighten => Scale {
                min: -MAX_STRAIGHTEN as f64,
                max: MAX_STRAIGHTEN as f64,
                step: 0.1,
                page: 1.0,
                decimals: 1,
                unit: "°",
                ..PERCENT
            },
            Self::Exposure => Scale {
                min: -3.0,
                max: 3.0,
                step: 0.05,
                page: 0.5,
                decimals: 2,
                ..PERCENT
            },
            Self::Contrast
            | Self::Highlights
            | Self::Shadows
            | Self::Temperature
            | Self::Tint
            | Self::Saturation => PERCENT,
            Self::Black => LEVEL,
            Self::White => Scale {
                neutral: 255.0,
                filled_from: 255.0,
                ..LEVEL
            },
            Self::Midtones => Scale {
                min: 0.1,
                max: 10.0,
                neutral: 1.0,
                step: 0.01,
                page: 0.1,
                decimals: 2,
                filled_from: 1.0,
                log: true,
                ..AMOUNT
            },
            Self::EffectAmount => Scale {
                neutral: 100.0,
                ..AMOUNT
            },
            Self::Vignette => AMOUNT,
        }
    }

    pub(super) fn get(self, a: &Adjustments) -> f64 {
        let value = match self {
            Self::Straighten => a.straighten,
            Self::Exposure => a.exposure,
            Self::Contrast => a.contrast * 100.0,
            Self::Highlights => a.highlights * 100.0,
            Self::Shadows => a.shadows * 100.0,
            Self::Temperature => a.temperature * 100.0,
            Self::Tint => a.tint * 100.0,
            Self::Saturation => a.saturation * 100.0,
            Self::Black => a.levels.black * 255.0,
            Self::Midtones => a.levels.gamma,
            Self::White => a.levels.white * 255.0,
            Self::EffectAmount => a.effect_amount * 100.0,
            Self::Vignette => a.vignette * 100.0,
        };
        f64::from(value)
    }

    /// Sets a value in the unit of the slider; the range is enforced. The black and the white point stop at each
    /// other: the one that moves never pushes the other.
    pub(super) fn set(self, a: &mut Adjustments, value: f64) {
        let scale = self.scale();
        if !value.is_finite() {
            return;
        }
        let value = value.clamp(scale.min, scale.max);
        let part = |whole: f64| (value / whole) as f32;
        match self {
            Self::Straighten => a.straighten = value as f32,
            Self::Exposure => a.exposure = value as f32,
            Self::Contrast => a.contrast = part(100.0),
            Self::Highlights => a.highlights = part(100.0),
            Self::Shadows => a.shadows = part(100.0),
            Self::Temperature => a.temperature = part(100.0),
            Self::Tint => a.tint = part(100.0),
            Self::Saturation => a.saturation = part(100.0),
            Self::Black => a.levels.black = part(255.0).min(a.levels.white - MIN_LEVELS_SPAN),
            Self::Midtones => a.levels.gamma = value as f32,
            Self::White => a.levels.white = part(255.0).max(a.levels.black + MIN_LEVELS_SPAN),
            Self::EffectAmount => a.effect_amount = part(100.0),
            Self::Vignette => a.vignette = part(100.0),
        }
    }

    /// The value in words.
    pub(super) fn text(self, value: f64, text: Texts) -> String {
        let scale = self.scale();
        let digits = format!("{:.*}", scale.decimals, value.abs());
        let zero = digits.bytes().all(|b| matches!(b, b'0' | b'.'));
        let sign = match value {
            _ if zero => "",
            v if v < 0.0 => "\u{2212}",
            _ if scale.signed => "+",
            _ => "",
        };
        let digits = digits.replace('.', text(Word::DecimalSeparator.id()));
        format!("{sign}{digits}{}", scale.unit)
    }
}

impl Scale {
    /// Where `value` is, 0 to 1.
    pub(super) fn fraction(&self, value: f64) -> f64 {
        let way = |v: f64| if self.log { v.ln() } else { v };
        let (min, max) = (way(self.min), way(self.max));
        ((way(value.max(self.min)) - min) / (max - min)).clamp(0.0, 1.0)
    }

    /// The value at `fraction`, on a whole step.
    pub(super) fn value_at(&self, fraction: f64) -> f64 {
        let fraction = fraction.clamp(0.0, 1.0);
        let value = if self.log {
            (self.min.ln() + (self.max.ln() - self.min.ln()) * fraction).exp()
        } else {
            self.min + (self.max - self.min) * fraction
        };
        self.on_step(value)
    }

    /// `value` moved by `steps`, on a whole step.
    pub(super) fn moved(&self, value: f64, by: f64) -> f64 {
        self.on_step(value + by).clamp(self.min, self.max)
    }

    /// Where the filled part starts, 0 to 1.
    pub(super) fn origin(&self) -> f64 {
        self.fraction(self.filled_from)
    }

    fn on_step(&self, value: f64) -> f64 {
        (value / self.step).round() * self.step
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Slider; 13] = [
        Slider::Straighten,
        Slider::Exposure,
        Slider::Contrast,
        Slider::Highlights,
        Slider::Shadows,
        Slider::Temperature,
        Slider::Tint,
        Slider::Saturation,
        Slider::Black,
        Slider::Midtones,
        Slider::White,
        Slider::EffectAmount,
        Slider::Vignette,
    ];

    fn words(id: &'static str) -> &'static str {
        assert_eq!(id, "decimal_separator");
        ","
    }

    #[test]
    fn the_neutral_value_of_every_slider_changes_nothing() {
        let neutral = Adjustments::default();
        for slider in ALL {
            let scale = slider.scale();
            assert!(
                (slider.get(&neutral) - scale.neutral).abs() < 1e-6,
                "{slider:?}"
            );
            let mut a = neutral.clone();
            slider.set(&mut a, scale.neutral);
            assert_eq!(a, neutral, "{slider:?}");
        }
    }

    #[test]
    fn both_ends_of_every_slider_are_within_the_limits_of_the_adjustments() {
        for slider in ALL {
            let scale = slider.scale();
            for fraction in [0.0, 0.3, 1.0, 7.0, -7.0] {
                let mut a = Adjustments::default();
                slider.set(&mut a, scale.value_at(fraction));
                assert_eq!(a.clamped(), a, "{slider:?} at {fraction}");
                let back = scale.fraction(slider.get(&a));
                let stopped = matches!(slider, Slider::Black | Slider::White);
                assert!(
                    stopped || (back - fraction.clamp(0.0, 1.0)).abs() < 0.03,
                    "{slider:?} {fraction} {back}"
                );
            }
            let mut a = Adjustments::default();
            slider.set(&mut a, f64::NAN);
            assert_eq!(a, Adjustments::default());
        }
    }

    #[test]
    fn black_and_white_stop_at_each_other() {
        let mut a = Adjustments::default();
        Slider::White.set(&mut a, 128.0);
        let white = a.levels.white;
        Slider::Black.set(&mut a, 255.0);
        assert_eq!(a.levels.white, white);
        assert!(a.levels.black < white && a.levels.black > 0.4);
        let black = a.levels.black;
        Slider::White.set(&mut a, 0.0);
        assert_eq!(a.levels.black, black);
    }

    #[test]
    fn the_filled_part_starts_in_the_middle_where_both_ways_mean_something() {
        for slider in ALL {
            let expected = match slider {
                Slider::Black | Slider::EffectAmount | Slider::Vignette => 0.0,
                Slider::White => 1.0,
                _ => 0.5,
            };
            assert!(
                (slider.scale().origin() - expected).abs() < 1e-9,
                "{slider:?}"
            );
        }
    }

    #[test]
    fn values_are_written_with_their_sign_and_the_separator_of_the_language() {
        let text = |slider: Slider, value| slider.text(value, &words);
        assert_eq!(text(Slider::Straighten, -1.5), "\u{2212}1,5°");
        assert_eq!(text(Slider::Straighten, -0.0), "0,0°");
        assert_eq!(text(Slider::Straighten, -0.01), "0,0°");
        assert_eq!(text(Slider::Exposure, 0.5), "+0,50");
        assert_eq!(text(Slider::Contrast, 20.0), "+20");
        assert_eq!(text(Slider::EffectAmount, 100.0), "100");
        assert_eq!(text(Slider::Midtones, 1.0), "1,00");
    }
}
