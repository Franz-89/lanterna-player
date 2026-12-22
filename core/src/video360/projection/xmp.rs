//! XMP packets: the value lookup both spherical formats share, and the panorama properties of
//! Google's photo format (`GPano`) that tell a picture is a sphere, how much of it and how it was held.

use super::*;

/// The namespace the `GPano` properties belong to; the prefix bound to it is read from the packet.
const GPANO_NS: &str = "http://ns.google.com/photos/1.0/panorama/";

/// Longest side-to-side difference from 2:1, as a fraction of 2, that still counts as an
/// equirectangular shape.
const SHAPE_SLACK: f64 = 0.02;

/// Value of an XMP property written either as `<name>value</name>` or `name="value"` (single
/// quotes and spaces around the `=` are fine).
pub(super) fn value<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    if let Some(i) = xml.find(&open) {
        let rest = &xml[i + open.len()..];
        return Some(rest[..rest.find('<')?].trim());
    }
    xml.match_indices(name).find_map(|(i, _)| {
        let rest = xml[i + name.len()..].trim_start().strip_prefix('=')?;
        let rest = rest.trim_start();
        let quote = rest.chars().next().filter(|q| matches!(q, '"' | '\''))?;
        let rest = &rest[1..];
        Some(rest[..rest.find(quote)?].trim())
    })
}

/// A finite number out of a property.
fn number(xml: &str, name: &str) -> Option<f64> {
    value(xml, name)?
        .parse()
        .ok()
        .filter(|v: &f64| v.is_finite())
}

/// The prefix the packet binds to the panorama namespace (`GPano` by convention).
fn gpano_prefix(xml: &str) -> &str {
    let mut rest = xml;
    while let Some(i) = rest.find("xmlns:") {
        let after = &rest[i + "xmlns:".len()..];
        if let Some((name, tail)) = after.split_once('=') {
            let tail = tail.trim_start();
            let named = !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
            if named && tail.starts_with(['"', '\'']) && tail[1..].starts_with(GPANO_NS) {
                return name;
            }
        }
        rest = after;
    }
    "GPano"
}

/// How much of the sphere a picture shows and where its middle is, degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Placement {
    coverage: (f64, f64),
    center: (f64, f64),
}

const FULL_SPHERE: Placement = Placement {
    coverage: (360.0, 180.0),
    center: (0.0, 0.0),
};

/// Reads the pixel sizes of the full panorama and of the cropped area. Missing sizes mean the full
/// sphere; sizes that cannot be (zero, negative, a crop larger than the whole) are nonsense:
/// the full sphere when the picture is 2:1 or its size is unknown, else no panorama at all.
fn placement(
    prop: &impl Fn(&str) -> Option<f64>,
    picture: Option<(u32, u32)>,
) -> Option<Placement> {
    let sizes = [
        "FullPanoWidthPixels",
        "FullPanoHeightPixels",
        "CroppedAreaImageWidthPixels",
        "CroppedAreaImageHeightPixels",
    ]
    .map(prop);
    let [Some(fw), Some(fh), Some(cw), Some(ch)] = sizes else {
        return Some(FULL_SPHERE);
    };
    // A crop of unknown position is taken to be centred.
    let left = prop("CroppedAreaLeftPixels").unwrap_or((fw - cw) / 2.0);
    let top = prop("CroppedAreaTopPixels").unwrap_or((fh - ch) / 2.0);
    // One pixel of slack: the sizes are rounded.
    let fits = |at: f64, size: f64, full: f64| at >= 0.0 && at + size <= full + 1.0;
    let valid =
        fw > 0.0 && fh > 0.0 && cw > 0.0 && ch > 0.0 && fits(left, cw, fw) && fits(top, ch, fh);
    let placed = valid
        .then(|| Placement {
            coverage: (360.0 * cw / fw, 180.0 * ch / fh),
            center: (
                ((left + cw / 2.0) / fw - 0.5) * 360.0,
                (0.5 - (top + ch / 2.0) / fh) * 180.0,
            ),
        })
        .filter(|p| p.coverage.0 >= MIN_COVERAGE && p.coverage.1 >= MIN_COVERAGE);
    placed.or_else(|| {
        picture
            .is_none_or(|(w, h)| {
                h > 0 && (f64::from(w) / f64::from(h) - 2.0).abs() <= 2.0 * SHAPE_SLACK
            })
            .then_some(FULL_SPHERE)
    })
}

/// The turn from the levelled world to a camera pitched up by `pitch` and rolled by `roll`
/// (degrees, the poses of the format), `camera = level * world` in the frame of the 360 view: the
/// pitch first, then the roll about the camera's own axis. `None` for a camera held level.
///
/// A camera pitched up by `p` sees the horizon straight ahead `p` below the middle of its
/// picture; as the roll increases the horizon turns counterclockwise in the picture.
fn pose_level(pitch: f64, roll: f64) -> Option<Rotation> {
    let (pitch, roll) = (pitch.clamp(-90.0, 90.0), roll.clamp(-180.0, 180.0));
    if pitch.abs() < 1e-9 && roll.abs() < 1e-9 {
        return None;
    }
    let (sp, cp) = pitch.to_radians().sin_cos();
    let (sr, cr) = roll.to_radians().sin_cos();
    Some([
        [cr, -sr * cp, sr * sp],
        [sr, cr * cp, -cr * sp],
        [0.0, sp, cp],
    ])
}

/// The equirectangular picture a packet describes, `None` when it describes something else (or
/// nothing). `picture` is the size of the picture in pixels when known: it settles the cases where
/// the pixel sizes in the packet make no sense.
pub(crate) fn parse_gpano(xml: &str, picture: Option<(u32, u32)>) -> Option<Projection> {
    let prefix = gpano_prefix(xml);
    let prop = |name: &str| number(xml, &format!("{prefix}:{name}"));
    let text = |name: &str| value(xml, &format!("{prefix}:{name}"));
    if !text("ProjectionType")?.eq_ignore_ascii_case("equirectangular")
        || text("UsePanoramaViewer").is_some_and(|v| v.eq_ignore_ascii_case("false"))
    {
        return None;
    }
    let Placement { coverage, center } = placement(&prop, picture)?;
    // The first view: the initial heading is relative to the pose heading (the compass direction of
    // the middle of the full panorama); without them it looks at the middle of the picture.
    let yaw = prop("InitialViewHeadingDegrees").map_or(center.0, |heading| {
        heading - prop("PoseHeadingDegrees").unwrap_or(0.0)
    });
    let pitch = prop("InitialViewPitchDegrees").unwrap_or(center.1);
    let roll = prop("InitialViewRollDegrees").unwrap_or(0.0);
    Some(Projection {
        center_h: center.0.clamp(-180.0, 180.0),
        center_v: center.1.clamp(-90.0, 90.0),
        level: pose_level(
            prop("PosePitchDegrees").unwrap_or(0.0),
            prop("PoseRollDegrees").unwrap_or(0.0),
        ),
        ..finish(
            ProjectionKind::Equirectangular,
            StereoLayout::Mono,
            (yaw, pitch, roll),
            coverage,
        )?
    })
}
