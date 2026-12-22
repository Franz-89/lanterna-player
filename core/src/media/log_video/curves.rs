//! The log curves of the camera makers, from the formulas in their published documents.
//!
//! A curve maps scene light (1.0 is a perfect diffuser, 0.18 an 18 % grey card) to a signal in 0..1, which
//! cameras store as `signal * 1023` in 10 bits whatever range the file declares. [`LogProfile::decode`] is
//! the way back. Every constant has its source next to it.

use super::gamut::Gamut;

/// A log recording format that the player converts by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LogProfile {
    /// Sony S-Log3 with S-Gamut3.
    SLog3,
    /// Sony S-Log3 with S-Gamut3.Cine, the other gamut Sony cameras offer with the same curve.
    SLog3Cine,
    /// Panasonic V-Log with V-Gamut.
    VLog,
    /// DJI D-Log with D-Gamut.
    DLog,
    /// Apple Log with Rec.2020 primaries.
    AppleLog,
}

impl LogProfile {
    pub const ALL: [LogProfile; 5] = [
        LogProfile::SLog3,
        LogProfile::SLog3Cine,
        LogProfile::VLog,
        LogProfile::DLog,
        LogProfile::AppleLog,
    ];

    /// Stable text for settings files.
    pub fn id(self) -> &'static str {
        match self {
            LogProfile::SLog3 => "slog3",
            LogProfile::SLog3Cine => "slog3cine",
            LogProfile::VLog => "vlog",
            LogProfile::DLog => "dlog",
            LogProfile::AppleLog => "applelog",
        }
    }

    /// The name in the menu: the makers' own names, the same in every language.
    pub fn label(self) -> &'static str {
        match self {
            LogProfile::SLog3 => "Sony S-Log3 (S-Gamut3)",
            LogProfile::SLog3Cine => "Sony S-Log3 (S-Gamut3.Cine)",
            LogProfile::VLog => "Panasonic V-Log",
            LogProfile::DLog => "DJI D-Log",
            LogProfile::AppleLog => "Apple Log",
        }
    }

    pub fn from_id(id: &str) -> Option<LogProfile> {
        LogProfile::ALL.into_iter().find(|p| p.id() == id)
    }

    /// The gamut the camera records this curve in.
    pub fn gamut(self) -> Gamut {
        match self {
            LogProfile::SLog3 => Gamut::SGamut3,
            LogProfile::SLog3Cine => Gamut::SGamut3Cine,
            LogProfile::VLog => Gamut::VGamut,
            LogProfile::DLog => Gamut::DGamut,
            LogProfile::AppleLog => Gamut::Rec2020,
        }
    }

    /// Scene light for a signal (code value divided by 1023).
    pub fn decode(self, signal: f64) -> f64 {
        match self {
            LogProfile::SLog3 | LogProfile::SLog3Cine => slog3_decode(signal),
            LogProfile::VLog => vlog_decode(signal),
            LogProfile::DLog => dlog_decode(signal),
            LogProfile::AppleLog => apple_decode(signal),
        }
    }

    /// The signal for scene light; the inverse of [`LogProfile::decode`].
    pub fn encode(self, light: f64) -> f64 {
        match self {
            LogProfile::SLog3 | LogProfile::SLog3Cine => slog3_encode(light),
            LogProfile::VLog => vlog_encode(light),
            LogProfile::DLog => dlog_encode(light),
            LogProfile::AppleLog => apple_encode(light),
        }
    }
}

/// Sony, "Technical Summary for S-Gamut3.Cine/S-Gamut3/S-Log3": code values are 10-bit, the toe starts at
/// 171.2102946929, black (0 %) is code 95, 18 % grey 420 and 90 % white 598.
pub mod slog3 {
    pub const TOE_CODE: f64 = 171.210_294_692_9;
    pub const BLACK_CODE: f64 = 95.0;
    pub const GREY_CODE: f64 = 420.0;
    pub const STEP: f64 = 261.5;
    pub const OFFSET: f64 = 0.01;
    pub const GREY: f64 = 0.18;
    pub const TOE_LIGHT: f64 = 0.011_25;
}

fn slog3_decode(signal: f64) -> f64 {
    use slog3::*;
    let code = signal * 1023.0;
    if code >= TOE_CODE {
        10f64.powf((code - GREY_CODE) / STEP) * (GREY + OFFSET) - OFFSET
    } else {
        (code - BLACK_CODE) * TOE_LIGHT / (TOE_CODE - BLACK_CODE)
    }
}

fn slog3_encode(x: f64) -> f64 {
    use slog3::*;
    let code = if x >= TOE_LIGHT {
        ((x + OFFSET) / (GREY + OFFSET)).log10() * STEP + GREY_CODE
    } else {
        x * (TOE_CODE - BLACK_CODE) / TOE_LIGHT + BLACK_CODE
    };
    code / 1023.0
}

/// Panasonic, "VARICAM V-Log/V-Gamut" reference manual: `y = 5.6 x + 0.125` below `cut1`, else
/// `y = c log10(x + b) + d`.
pub mod vlog {
    pub const CUT1: f64 = 0.01;
    pub const CUT2: f64 = 0.181;
    pub const B: f64 = 0.008_73;
    pub const C: f64 = 0.241_514;
    pub const D: f64 = 0.598_206;
}

fn vlog_decode(y: f64) -> f64 {
    use vlog::*;
    if y < CUT2 {
        (y - 0.125) / 5.6
    } else {
        10f64.powf((y - D) / C) - B
    }
}

fn vlog_encode(x: f64) -> f64 {
    use vlog::*;
    if x < CUT1 {
        5.6 * x + 0.125
    } else {
        C * (x + B).log10() + D
    }
}

/// DJI, "D-Log and D-Gamut" white paper: `out = 6.025 in + 0.0929` up to 0.0078, else
/// `out = log10(in 0.9892 + 0.0108) 0.256663 + 0.584555`. Inverse as printed there: linear below 0.14.
pub mod dlog {
    pub const CUT_LIGHT: f64 = 0.0078;
    pub const CUT_SIGNAL: f64 = 0.14;
    pub const SLOPE: f64 = 6.025;
    pub const TOE: f64 = 0.0929;
    pub const SCALE: f64 = 0.9892;
    pub const BIAS: f64 = 0.0108;
    pub const LOG_SCALE: f64 = 0.256_663;
    pub const LOG_OFFSET: f64 = 0.584_555;
}

fn dlog_decode(y: f64) -> f64 {
    use dlog::*;
    if y <= CUT_SIGNAL {
        (y - TOE) / SLOPE
    } else {
        (10f64.powf((y - LOG_OFFSET) / LOG_SCALE) - BIAS) / SCALE
    }
}

fn dlog_encode(x: f64) -> f64 {
    use dlog::*;
    if x <= CUT_LIGHT {
        SLOPE * x + TOE
    } else {
        (x * SCALE + BIAS).log10() * LOG_SCALE + LOG_OFFSET
    }
}

/// Apple, "Apple Log Profile White Paper": `P = c (R - R0)^2` below `Rt`, else `P = gamma log2(R + beta) +
/// delta`.
pub mod apple {
    pub const R0: f64 = -0.056_410_88;
    pub const RT: f64 = 0.01;
    pub const C: f64 = 47.287_112_36;
    pub const BETA: f64 = 0.009_640_52;
    pub const GAMMA: f64 = 0.085_504_79;
    pub const DELTA: f64 = 0.693_369_45;
    /// The signal at `Rt`, where the two parts join.
    pub fn pt() -> f64 {
        C * (RT - R0) * (RT - R0)
    }
}

fn apple_decode(p: f64) -> f64 {
    use apple::*;
    if p >= pt() {
        2f64.powf((p - DELTA) / GAMMA) - BETA
    } else if p >= 0.0 {
        (p / C).sqrt() + R0
    } else {
        R0
    }
}

fn apple_encode(r: f64) -> f64 {
    use apple::*;
    if r >= RT {
        GAMMA * (r + BETA).log2() + DELTA
    } else if r >= R0 {
        C * (r - R0) * (r - R0)
    } else {
        0.0
    }
}
