//! Inputs for checking the passes on a real GL context: the edit data of a synthetic picture,
//! made by the code the player uses for a real session.

use std::sync::Arc;

use crate::image::edit::preview::{Decoded, Frame, View, uniforms};
use crate::image::edit::{Adjustments, ColorSpace, Crop, Curve, EditPass};
use crate::video360::gopro::EacLayout;
use crate::video360::projection::{
    DualFisheye, Projection, ProjectionKind, ProjectionOverride, StereoLayout,
};
use crate::video360::view360::ViewState;

/// What the preview pass needs to show a picture of `picture` pixels edited by `adjustments` over a
/// surface of `surface` pixels that the edited picture fills: sRGB, nothing turned, the crop tool
/// closed.
pub fn edit_pass_for_checks(
    picture: (u32, u32),
    adjustments: &Adjustments,
    surface: (u32, u32),
) -> EditPass {
    let space = ColorSpace::srgb();
    let frame = Frame {
        adjustments,
        space: &space,
        source: picture,
        decoded: Decoded {
            size: picture,
            orientation: 1,
            turned: 0,
            converted: false,
        },
        base_turns: 0,
        whole: false,
        compare: false,
        alpha: false,
    };
    let surface = (f64::from(surface.0), f64::from(surface.1));
    let view = View {
        picture: [0.0, 0.0, surface.0, surface.1],
        surface,
    };
    EditPass {
        picture: frame.pass_picture(),
        uniforms: uniforms(frame.pass_numbers(&view)),
        curves: Arc::new(frame.curve_table()),
        revision: 0,
    }
}

/// One view of one projection a pass is checked on.
#[derive(Debug, Clone)]
pub struct SphereCheck {
    pub name: &'static str,
    pub projection: Projection,
    pub view: ViewState,
    /// The target's first row is the top one.
    pub flip: bool,
}

/// The views the sphere pass is checked on: every kind of picture, a stereo one, a cropped one, a
/// levelled one, a turned and zoomed view and a flipped target. The pictures carry their own
/// levelling, so the checks run with the levelling on.
pub fn sphere_checks() -> Vec<SphereCheck> {
    let equirectangular = |stereo| ProjectionOverride::Equirectangular { stereo }.to_projection();
    let mono = equirectangular(StereoLayout::Mono);
    let ahead = ViewState {
        yaw: 20.0,
        pitch: 25.0,
        roll: 0.0,
        fov: 90.0,
    };
    let view = |yaw, pitch, roll, fov| ViewState {
        yaw,
        pitch,
        roll,
        fov,
    };
    let mut cropped = ProjectionOverride::Equirectangular180 {
        stereo: StereoLayout::Mono,
    }
    .to_projection();
    cropped.center_h = 30.0;
    cropped.center_v = -10.0;
    let mut levelled = mono;
    let (s, c) = 20f64.to_radians().sin_cos();
    levelled.level = Some([[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]]);
    let dual = |polynomial: bool| {
        let mut lenses = DualFisheye::nominal(190.0);
        if polynomial {
            lenses.lenses[0].k = [0.068, -0.0138, 0.0118, -0.0073, 0.001];
            lenses.lenses[1].k = [0.0644, -0.0089, 0.0085, -0.0064, 0.00096];
        }
        let mut p = Projection::flat();
        p.kind = ProjectionKind::DualFisheye;
        p.lenses = Some(lenses);
        p
    };
    let mut cubemap = Projection::flat();
    cubemap.kind = ProjectionKind::Eac;
    cubemap.eac = Some(EacLayout::max_5k());
    let check = |name, projection, view, flip| SphereCheck {
        name,
        projection,
        view,
        flip,
    };
    vec![
        check("equirect", mono, ahead, false),
        check("equirect-flip", mono, ahead, true),
        check(
            "equirect-turned",
            mono,
            view(-70.0, -35.0, 12.0, 60.0),
            false,
        ),
        check(
            "equirect-top-bottom",
            equirectangular(StereoLayout::TopBottom),
            ahead,
            false,
        ),
        check(
            "equirect-left-right",
            equirectangular(StereoLayout::LeftRight),
            ahead,
            false,
        ),
        check(
            "equirect-cropped",
            cropped,
            view(35.0, -5.0, 0.0, 80.0),
            false,
        ),
        check("equirect-levelled", levelled, ahead, false),
        check(
            "dual-fisheye",
            dual(false),
            view(10.0, 5.0, 0.0, 100.0),
            false,
        ),
        check(
            "dual-fisheye-polynomial",
            dual(true),
            view(170.0, 5.0, 0.0, 100.0),
            true,
        ),
        check("cubemap", cubemap, view(30.0, 10.0, 0.0, 90.0), false),
    ]
}

/// The edits the preview pass is checked on: nothing, colours, curves and a crop.
pub fn edit_checks() -> Vec<(&'static str, Adjustments)> {
    vec![
        ("neutral", Adjustments::default()),
        (
            "colours",
            Adjustments {
                contrast: 0.3,
                saturation: -0.6,
                exposure: 0.5,
                vignette: 0.4,
                ..Adjustments::default()
            },
        ),
        (
            "curves",
            Adjustments {
                master: Curve::new(&[(0.0, 1.0), (1.0, 0.0)]),
                red: Curve::new(&[(0.0, 0.0), (0.4, 0.7), (1.0, 1.0)]),
                ..Adjustments::default()
            },
        ),
        (
            "crop",
            Adjustments {
                crop: Crop {
                    x: 0.5,
                    y: 0.0,
                    width: 0.5,
                    height: 1.0,
                },
                ..Adjustments::default()
            },
        ),
    ]
}

/// The colours of the synthetic picture the checks of both passes draw: four columns, two rows, the
/// top row first. The picture is painted as mpv draws it: its first row is the top of the picture.
pub const CHECK_CELLS: [[[u8; 3]; 4]; 2] = [
    [[230, 40, 40], [40, 200, 60], [40, 70, 230], [235, 220, 40]],
    [
        [40, 210, 220],
        [210, 60, 200],
        [245, 245, 245],
        [120, 120, 120],
    ],
];
