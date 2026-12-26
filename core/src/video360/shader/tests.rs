use super::{GL, GL_WITH_FLIP, GLES_WITH_FLIP, MPV};
use std::path::Path;

/// Runs `glslangValidator` (the Khronos reference GLSL front end) on `source` as a fragment shader.
/// `None` when it is not installed.
fn validate(name: &str, source: &str, dir: &Path) -> Option<Result<(), String>> {
    let file = dir.join(format!("{name}.frag"));
    std::fs::write(&file, source).unwrap();
    match std::process::Command::new("glslangValidator")
        .arg(&file)
        .output()
    {
        Ok(out) if out.status.success() => Some(Ok(())),
        Ok(out) => Some(Err(String::from_utf8_lossy(&out.stdout).into_owned())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => Some(Err(e.to_string())),
    }
}

/// The mpv user shader as libplacebo would hand it to the driver: every `//!PARAM` becomes a
/// uniform and the names of the frame and the target are declared.
fn mpv_as_fragment_shader() -> String {
    let mut out = String::from(
        "#version 150\n\
         uniform sampler2D HOOKED_raw;\n\
         uniform vec2 HOOKED_size;\n\
         uniform vec2 target_size;\n\
         in vec2 HOOKED_pos;\n\
         out vec4 fragColor;\n\
         #define HOOKED_tex(pos) texture(HOOKED_raw, pos)\n",
    );
    let lines: Vec<&str> = MPV.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        if let Some(name) = line.strip_prefix("//!PARAM ") {
            let ty = lines[i..]
                .iter()
                .find_map(|l| l.strip_prefix("//!TYPE DYNAMIC "))
                .expect("a type");
            out.push_str(&format!("uniform {ty} {};\n", name.trim()));
        }
    }
    // The value line after the options of a parameter is its default, not code.
    for line in MPV.lines().filter(|l| l.trim().parse::<f64>().is_err()) {
        out.push_str(line);
        out.push('\n');
    }
    out.push_str("\nvoid main() { fragColor = hook(); }\n");
    out
}

/// Every target's text must compile; a slip in the text otherwise only shows at run time, as a 360
/// video drawn flat. The text is the same on every platform: the macOS and Linux jobs of CI install
/// `glslang` and must run the check; on Windows and locally it is skipped when the tool is absent.
#[test]
fn every_target_is_valid_glsl() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("gl", GL.to_owned()),
        ("gl_flip", GL_WITH_FLIP.to_owned()),
        ("gles_flip", GLES_WITH_FLIP.to_owned()),
        ("mpv", mpv_as_fragment_shader()),
    ] {
        match validate(name, &source, dir.path()) {
            Some(Ok(())) => {}
            Some(Err(e)) => panic!("{name} shader does not compile:\n{e}"),
            None if std::env::var_os("CI").is_some() && !cfg!(windows) => {
                panic!("glslangValidator is not installed (CI must have it)")
            }
            None => {
                eprintln!("glslangValidator not installed: shader check skipped");
                return;
            }
        }
    }
}

/// The projection maths is one text: every target contains it whole, in the same place.
#[test]
fn every_target_carries_the_same_projection_maths() {
    let body = include_str!("../../../shaders/sphere.glsl");
    for (name, source) in [
        ("mpv", MPV),
        ("gl", GL),
        ("gl_flip", GL_WITH_FLIP),
        ("gles_flip", GLES_WITH_FLIP),
    ] {
        assert!(source.contains(body), "{name} lacks the shared text");
    }
}

/// The uniforms the apps upload are exactly these, whatever the target.
#[test]
fn the_host_targets_declare_the_documented_uniforms() {
    let declared = |source: &str| -> Vec<String> {
        source
            .lines()
            .filter_map(|l| l.strip_prefix("uniform "))
            .flat_map(|rest| {
                rest.trim_end_matches(';')
                    .split_once(' ')
                    .map(|(_, names)| names.split(',').map(|n| n.trim().to_owned()).collect())
                    .unwrap_or_else(Vec::new)
            })
            .collect()
    };
    let documented = [
        "uTex", "uSize", "uTarget", "uYaw", "uPitch", "uRoll", "uFov", "uCovH", "uCovV", "uOffH",
        "uOffV", "uStereo", "uMode", "uL1Geo", "uL2Geo", "uL1Rot", "uL2Rot", "uL1Ka", "uL2Ka",
        "uL1K5", "uL2K5", "uLv0", "uLv1", "uLv2", "uEac",
    ];
    assert_eq!(declared(GL), documented);
    let mut with_flip = documented.to_vec();
    with_flip.push("uFlip");
    for source in [GL_WITH_FLIP, GLES_WITH_FLIP] {
        let mut got = declared(source);
        got.sort();
        with_flip.sort();
        assert_eq!(got, with_flip);
    }
}

/// The cubemap layout of the mpv target is the GoPro MAX strip the geometry module describes.
#[test]
fn the_mpv_cubemap_layout_matches_the_gopro_geometry() {
    let l = crate::video360::gopro::geometry::EacLayout::max_5k();
    let expected = format!(
        "#define uEac vec4(HOOKED_size.y - {:.1}, {:.1}, {:.1}, HOOKED_size.y)",
        f64::from(l.margin * 2),
        f64::from(l.margin),
        f64::from(l.overlap)
    );
    assert!(MPV.contains(&expected), "{expected}");
}

mod sphere_uniforms {
    use super::super::SphereUniforms;
    use crate::video360::projection::{
        DualFisheye, IDENTITY, Projection, ProjectionKind, ProjectionOverride, StereoLayout,
    };
    use crate::video360::view360::ViewState;

    fn values(p: &Projection, first_eye_only: bool) -> SphereUniforms {
        SphereUniforms::new(&ViewState::default(), p, IDENTITY, first_eye_only)
    }

    #[test]
    fn the_picture_is_placed_only_when_it_is_equirectangular() {
        let mut p = Projection::flat();
        p.kind = ProjectionKind::Equirectangular;
        p.center_h = -35.5;
        p.center_v = 12.0;
        assert_eq!(values(&p, false).offset, (-35.5, 12.0));
        p.center_h = 200.0;
        p.center_v = f64::NAN;
        assert_eq!(
            values(&p, false).offset,
            (180.0, 0.0),
            "clamped, or dropped"
        );
        for kind in [
            ProjectionKind::DualFisheye,
            ProjectionKind::Eac,
            ProjectionKind::Flat,
        ] {
            p.kind = kind;
            p.center_h = 40.0;
            p.center_v = 10.0;
            assert_eq!(values(&p, false).offset, (0.0, 0.0), "{kind:?}");
        }
    }

    #[test]
    fn the_lenses_are_the_nominal_ones_unless_the_picture_is_a_dual_fisheye() {
        let mut p = Projection::flat();
        p.kind = ProjectionKind::Equirectangular;
        let mut own = DualFisheye::nominal(180.0);
        own.lenses[0].u = 0.3;
        p.lenses = Some(own);
        assert_eq!(values(&p, false).lenses, DualFisheye::nominal(200.0).lenses);
        assert_eq!(values(&p, false).mode, 0);
        p.kind = ProjectionKind::DualFisheye;
        assert_eq!(values(&p, false).lenses, own.lenses);
        assert_eq!(values(&p, false).mode, 1);
        p.kind = ProjectionKind::Eac;
        assert_eq!(values(&p, false).mode, 2);
    }

    #[test]
    fn the_levelling_is_clamped_to_what_a_rotation_can_hold() {
        let p = Projection::flat();
        let level = [[2.0, -3.0, 0.5], [0.0, 1.0, 0.0], [0.0, 0.0, f64::INFINITY]];
        let u = SphereUniforms::new(&ViewState::default(), &p, level, false);
        assert_eq!(
            u.level,
            [[1.0, -1.0, 0.5], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
        );
    }

    #[test]
    fn a_picture_that_is_already_one_eye_has_no_stereo_layout() {
        for (stereo, layout) in [
            (StereoLayout::Mono, 0),
            (StereoLayout::TopBottom, 1),
            (StereoLayout::LeftRight, 2),
        ] {
            let p = ProjectionOverride::Equirectangular { stereo }.to_projection();
            assert_eq!(values(&p, false).stereo, layout);
            assert_eq!(values(&p, true).stereo, 0);
        }
    }

    #[test]
    fn the_cubemap_layout_is_always_set() {
        let p = Projection::flat();
        let eac = values(&p, false).eac;
        assert!(eac.iter().all(|v| *v > 0.0), "{eac:?}");
    }
}
