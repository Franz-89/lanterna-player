//! The numbers a gain map is applied with, read from where the maker wrote them: the ISO 21496-1
//! block, the Ultra HDR XMP, or Apple's own metadata.

use crate::common::xmp::{numbers, value};

/// The namespace that opens the APP2 segment of ISO 21496-1 metadata.
pub(super) const ISO_NAMESPACE: &[u8] = b"urn:iso:std:iso:ts:21496:-1\0";
/// The type an Apple gain map names itself with, in the XMP of its own picture.
const APPLE_AUX_TYPE: &str = "urn:com:apple:photo:2020:aux:hdrgainmap";
/// Offsets Ultra HDR assumes when its XMP does not give them.
const DEFAULT_OFFSET: f32 = 1.0 / 64.0;
/// Largest log2 value (of a gain or a capacity) believed: 65536 times the picture's light.
const MAX_LOG2: f32 = 16.0;
/// Brightest an Apple headroom may be: 6 stops.
const MAX_APPLE_HEADROOM: f64 = 64.0;

/// How the map turns into a gain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GainForm {
    /// `2^(log boost * weight)` of Ultra HDR and ISO 21496-1.
    Exponent,
    /// Apple's: `1 + (headroom - 1) * g` with `g` the map linearised with the Rec.709 curve.
    Apple,
}

/// The numbers of one gain map, each for red, green and blue (a map of one channel repeats it).
#[derive(Debug, Clone, PartialEq)]
pub struct GainMapParams {
    /// Log2 of the gain a map value of 0 and of 1 stands for.
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// The map is raised to `1 / gamma` before it is used.
    pub gamma: [f32; 3],
    /// Added to the base and the HDR rendering (linear light) before the gain and after it.
    pub offset_sdr: [f32; 3],
    pub offset_hdr: [f32; 3],
    /// Log2 of the headroom the base picture has and the one the map takes it to.
    pub capacity_min: f32,
    pub capacity_max: f32,
    /// The picture itself is the HDR one and the map leads back to the SDR one.
    pub base_is_hdr: bool,
    /// The gain applies in the colour space of the base picture, not the map's own.
    pub use_base_colour_space: bool,
    pub form: GainForm,
}

impl GainMapParams {
    /// Whether the numbers make sense: finite, in ranges a real camera stays within.
    fn is_sane(&self) -> bool {
        let each = |values: &[f32; 3], low: f32, high: f32| {
            values
                .iter()
                .all(|v| v.is_finite() && (low..=high).contains(v))
        };
        each(&self.min, -MAX_LOG2, MAX_LOG2)
            && each(&self.max, -MAX_LOG2, MAX_LOG2)
            && self.min.iter().zip(&self.max).all(|(min, max)| min <= max)
            && each(&self.gamma, 0.01, 100.0)
            && each(&self.offset_sdr, -1.0, 1.0)
            && each(&self.offset_hdr, -1.0, 1.0)
            && (-MAX_LOG2..=MAX_LOG2).contains(&self.capacity_min)
            && (-MAX_LOG2..=MAX_LOG2).contains(&self.capacity_max)
            && self.capacity_min <= self.capacity_max
    }

    fn checked(self) -> Option<Self> {
        self.is_sane().then_some(self)
    }

    /// How far the gain goes for a screen with `headroom` (peak over SDR white): 0 when the
    /// screen has no more than the picture itself, 1 when it has all the map was made for.
    pub fn weight(&self, headroom: f32) -> f32 {
        let stops = headroom.max(f32::MIN_POSITIVE).log2();
        let span = self.capacity_max - self.capacity_min;
        if span <= f32::EPSILON {
            return f32::from(stops >= self.capacity_max);
        }
        ((stops - self.capacity_min) / span).clamp(0.0, 1.0)
    }
}

/// A big endian reader over the block, which gives `None` past its end.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take::<1>().map(|b| b[0])
    }

    fn u16(&mut self) -> Option<u16> {
        self.take().map(u16::from_be_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.take().map(u32::from_be_bytes)
    }

    fn i32(&mut self) -> Option<i32> {
        self.take().map(i32::from_be_bytes)
    }
}

/// `n / d`, none when the denominator is 0.
fn fraction(n: f64, d: u32) -> Option<f32> {
    (d != 0).then(|| (n / f64::from(d)) as f32)
}

/// The metadata of ISO 21496-1 in `block` (what follows the namespace of the APP2 segment). `None`
/// for the short block a base picture holds (the version only), and for one that is damaged.
pub(super) fn from_iso(block: &[u8]) -> Option<GainMapParams> {
    const MULTICHANNEL: u8 = 0x80;
    const BASE_COLOUR_SPACE: u8 = 0x40;
    const COMMON_DENOMINATOR: u8 = 0x08;
    const BACKWARD: u8 = 0x04;
    let mut r = Reader(block);
    if r.u16()? != 0 {
        return None;
    }
    let _writer_version = r.u16()?;
    let flags = r.u8()?;
    let channels = if flags & MULTICHANNEL != 0 { 3 } else { 1 };
    let common = if flags & COMMON_DENOMINATOR != 0 {
        Some(r.u32()?)
    } else {
        None
    };
    // A value written as a numerator and a denominator of its own, or over the common one.
    let signed = |r: &mut Reader| -> Option<f32> {
        let n = f64::from(r.i32()?);
        fraction(n, common.map_or_else(|| r.u32(), Some)?)
    };
    let unsigned = |r: &mut Reader| -> Option<f32> {
        let n = f64::from(r.u32()?);
        fraction(n, common.map_or_else(|| r.u32(), Some)?)
    };
    let capacity_min = unsigned(&mut r)?;
    let capacity_max = unsigned(&mut r)?;
    let mut p = GainMapParams {
        min: [0.0; 3],
        max: [0.0; 3],
        gamma: [1.0; 3],
        offset_sdr: [0.0; 3],
        offset_hdr: [0.0; 3],
        capacity_min,
        capacity_max,
        base_is_hdr: flags & BACKWARD != 0,
        use_base_colour_space: flags & BASE_COLOUR_SPACE != 0,
        form: GainForm::Exponent,
    };
    for c in 0..channels {
        p.min[c] = signed(&mut r)?;
        p.max[c] = signed(&mut r)?;
        p.gamma[c] = unsigned(&mut r)?;
        p.offset_sdr[c] = signed(&mut r)?;
        p.offset_hdr[c] = signed(&mut r)?;
    }
    if channels == 1 {
        for values in [
            &mut p.min,
            &mut p.max,
            &mut p.gamma,
            &mut p.offset_sdr,
            &mut p.offset_hdr,
        ] {
            *values = [values[0]; 3];
        }
    }
    p.checked()
}

/// One value or three of the Ultra HDR property `hdrgm:<name>`, as three; `default` when absent.
fn channels(xmp: &str, name: &str, default: Option<f32>) -> Option<[f32; 3]> {
    let Some(values) = numbers(xmp, &format!("hdrgm:{name}")) else {
        return default.map(|d| [d; 3]);
    };
    match values[..] {
        [v] => Some([v as f32; 3]),
        [r, g, b] => Some([r as f32, g as f32, b as f32]),
        _ => None,
    }
}

/// The Ultra HDR metadata of a gain map's XMP (`hdrgm:` properties of Adobe's gain map format).
pub(super) fn from_hdrgm(xmp: &[String]) -> Option<GainMapParams> {
    let packet = xmp
        .iter()
        .find(|p| p.contains("hdrgm:GainMapMax") && p.contains("hdrgm:HDRCapacityMax"))?;
    let scalar = |name: &str, default: f32| channels(packet, name, Some(default)).map(|v| v[0]);
    let p = GainMapParams {
        min: channels(packet, "GainMapMin", Some(0.0))?,
        max: channels(packet, "GainMapMax", None)?,
        gamma: channels(packet, "Gamma", Some(1.0))?,
        offset_sdr: channels(packet, "OffsetSDR", Some(DEFAULT_OFFSET))?,
        offset_hdr: channels(packet, "OffsetHDR", Some(DEFAULT_OFFSET))?,
        capacity_min: scalar("HDRCapacityMin", 0.0)?,
        capacity_max: scalar("HDRCapacityMax", 0.0)?,
        base_is_hdr: value(packet, "hdrgm:BaseRenditionIsHDR")
            .is_some_and(|v| v.eq_ignore_ascii_case("true")),
        use_base_colour_space: true,
        form: GainForm::Exponent,
    };
    p.checked()
}

/// Whether `xmp` is the XMP of an Apple gain map picture.
pub(super) fn is_apple_gain_map(xmp: &[String]) -> bool {
    xmp.iter().any(|p| p.contains(APPLE_AUX_TYPE))
}

/// The numbers of the gain map whose XMP says it is Apple's: see [`apple_numbers`].
pub(super) fn from_apple(xmp: &[String], maker_headroom: Option<f64>) -> Option<GainMapParams> {
    if !is_apple_gain_map(xmp) {
        return None;
    }
    apple_numbers(xmp, maker_headroom)
}

/// The numbers of an Apple gain map: the headroom the XMP gives, else `maker_headroom` (from the
/// MakerNote of the photo).
pub(super) fn apple_numbers(xmp: &[String], maker_headroom: Option<f64>) -> Option<GainMapParams> {
    let own = xmp.iter().find_map(|p| {
        value(p, "HDRGainMap:HDRGainMapHeadroom")
            .or_else(|| value(p, "HDRGainMapHeadroom"))
            .and_then(|v| v.parse::<f64>().ok())
    });
    let headroom = own.or(maker_headroom)?;
    if !(1.0..=MAX_APPLE_HEADROOM).contains(&headroom) {
        return None;
    }
    let stops = headroom.log2() as f32;
    GainMapParams {
        min: [0.0; 3],
        max: [stops; 3],
        gamma: [1.0; 3],
        offset_sdr: [0.0; 3],
        offset_hdr: [0.0; 3],
        capacity_min: 0.0,
        capacity_max: stops,
        base_is_hdr: false,
        use_base_colour_space: true,
        form: GainForm::Apple,
    }
    .checked()
}
