use super::*;
use crate::video360::projection::{DualFisheye, ProjectionOverride, StereoLayout};

#[test]
fn yaw_wraps_into_half_open_range() {
    assert_eq!(wrap_yaw(0.0), 0.0);
    assert_eq!(wrap_yaw(180.0), 180.0);
    assert_eq!(wrap_yaw(-180.0), 180.0);
    assert_eq!(wrap_yaw(190.0), -170.0);
    assert_eq!(wrap_yaw(-190.0), 170.0);
    assert_eq!(wrap_yaw(720.0 + 10.0), 10.0);
    assert!((wrap_yaw(-1e6) - wrap_yaw(-1e6 + 360.0)).abs() < 1e-6);
}

#[test]
fn clamping_limits_every_field() {
    let v = ViewState {
        yaw: 400.0,
        pitch: 120.0,
        roll: -300.0,
        fov: 5.0,
    }
    .clamped();
    assert_eq!(
        (v.yaw, v.pitch, v.roll, v.fov),
        (40.0, 90.0, -180.0, FOV_MIN)
    );
    assert_eq!(
        ViewState {
            fov: 500.0,
            ..ViewState::default()
        }
        .clamped()
        .fov,
        FOV_MAX
    );
}

#[test]
fn initial_view_follows_metadata() {
    let mut p = ProjectionOverride::Equirectangular {
        stereo: StereoLayout::Mono,
    }
    .to_projection();
    p.yaw = 270.0;
    p.pitch = -100.0;
    let v = ViewState::initial(&p);
    assert_eq!((v.yaw, v.pitch, v.fov), (-90.0, -90.0, FOV_DEFAULT));
}

#[test]
fn shader_opts_lists_every_parameter_of_the_shader() {
    let p = ProjectionOverride::Equirectangular180 {
        stereo: StereoLayout::TopBottom,
    }
    .to_projection();
    let o = shader_opts(
        &ViewState {
            yaw: 12.5,
            ..ViewState::default()
        },
        &p,
        true,
    );
    assert!(
        o.contains("eq_yaw=12.5000")
            && o.contains("eq_stereo=1")
            && o.contains("eq_cov_h=180.0000")
    );
    // every PARAM declared by the shader is set (names must stay in step)
    for line in SHADER_SOURCE
        .lines()
        .filter_map(|l| l.strip_prefix("//!PARAM "))
    {
        assert!(o.contains(&format!("{}=", line.trim())), "missing {line}");
    }
    assert!(o.contains("eq_mode=0"));
}

#[test]
fn shader_opts_of_a_cubemap_select_mode_2_and_keep_the_view_forward() {
    let p =
        crate::video360::projection::Projection::eac(crate::video360::gopro::EacLayout::max_5k());
    assert_eq!(p.eac, Some(crate::video360::gopro::EacLayout::max_5k()));
    assert!(p.is_360() && !p.is_unsupported() && !p.can_level());
    let v = ViewState::initial(&p);
    assert_eq!(
        (v.yaw, v.pitch, v.roll, v.fov),
        (0.0, 0.0, 0.0, FOV_DEFAULT)
    );
    let o = shader_opts(&v, &p, true);
    assert!(o.contains("eq_mode=2"), "{o}");
    // The levelling stays the identity: the camera's motion data is not used.
    assert!(
        o.contains("eq_lv_00=1.000000") && o.contains("eq_lv_01=0.000000"),
        "{o}"
    );
    for line in SHADER_SOURCE
        .lines()
        .filter_map(|l| l.strip_prefix("//!PARAM "))
    {
        assert!(o.contains(&format!("{}=", line.trim())), "missing {line}");
    }
}

#[test]
fn shader_opts_of_a_dual_fisheye_lists_every_parameter_and_the_lenses() {
    let mut lenses = DualFisheye::nominal(190.0);
    lenses.lenses[1].roll = -12.5;
    let p = crate::video360::projection::Projection::dual_fisheye(lenses);
    let o = shader_opts(&ViewState::initial(&p), &p, true);
    assert!(
        o.contains("eq_mode=1") && o.contains("eq_yaw=0.0000"),
        "{o}"
    );
    assert!(
        o.contains("eq_l1_u=0.250000")
            && o.contains("eq_l2_u=0.750000")
            && o.contains("eq_l2_yaw=180.0000"),
        "{o}"
    );
    assert!(
        o.contains("eq_l1_hfov=95.0000") && o.contains("eq_l2_roll=-12.5000"),
        "{o}"
    );
    // Lenses without a polynomial are equidistant.
    assert!(
        o.contains("eq_l1_k1=0.0000000000") && o.contains("eq_l2_k5=0.0000000000"),
        "{o}"
    );
    for line in SHADER_SOURCE
        .lines()
        .filter_map(|l| l.strip_prefix("//!PARAM "))
    {
        assert!(o.contains(&format!("{}=", line.trim())), "missing {line}");
    }
    // Every value lies inside the range the shader declares (mpv rejects the whole option otherwise).
    let decl: Vec<&str> = SHADER_SOURCE.lines().collect();
    for (i, line) in decl.iter().enumerate() {
        let Some(name) = line.strip_prefix("//!PARAM ") else {
            continue;
        };
        let bound = |key: &str| -> f64 {
            decl[i..]
                .iter()
                .find_map(|l| l.strip_prefix(key))
                .expect("bound")
                .trim()
                .parse()
                .expect("number")
        };
        let value: f64 = o
            .split(',')
            .find_map(|kv| kv.strip_prefix(&format!("{}=", name.trim())))
            .expect("value")
            .parse()
            .expect("number");
        assert!(
            value >= bound("//!MINIMUM ") && value <= bound("//!MAXIMUM "),
            "{name}={value}"
        );
    }
}

fn lv(o: &str) -> Vec<f64> {
    (0..3)
        .flat_map(|i| (0..3).map(move |j| (i, j)))
        .map(|(i, j)| {
            o.split(',')
                .find_map(|kv| kv.strip_prefix(&format!("eq_lv_{i}{j}=")))
                .expect("param")
                .parse()
                .expect("number")
        })
        .collect()
}

const IDENTITY_ROWS: [f64; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

#[test]
fn a_levelled_dual_fisheye_sends_its_rotation_only_while_levelling_is_on() {
    let lenses = DualFisheye::nominal(190.0).with_level(
        Some("Insta360 X5"),
        (10752, 5376),
        [-0.93, 0.17, 0.32],
    );
    let rot = lenses.level.expect("level");
    let p = crate::video360::projection::Projection::dual_fisheye(lenses);
    let v = ViewState::initial(&p);
    let on = lv(&shader_opts(&v, &p, true));
    assert!(
        on.iter()
            .zip(rot.iter().flatten())
            .all(|(a, b)| (a - b).abs() < 1e-6),
        "{on:?}"
    );
    assert_ne!(on, IDENTITY_ROWS);
    assert_eq!(lv(&shader_opts(&v, &p, false)), IDENTITY_ROWS);
    // Without motion data the rotation stays the identity.
    let plain = crate::video360::projection::Projection::dual_fisheye(DualFisheye::nominal(190.0));
    assert_eq!(lv(&shader_opts(&v, &plain, true)), IDENTITY_ROWS);
}

#[test]
fn equirectangular_videos_are_untouched_by_the_levelling() {
    // The options are the same with levelling on or off, the rotation the identity...
    let p = ProjectionOverride::Equirectangular {
        stereo: StereoLayout::Mono,
    }
    .to_projection();
    let v = ViewState {
        yaw: 30.0,
        pitch: -10.0,
        ..ViewState::default()
    };
    assert_eq!(shader_opts(&v, &p, true), shader_opts(&v, &p, false));
    assert_eq!(lv(&shader_opts(&v, &p, true)), IDENTITY_ROWS);
    // ...even for a projection that carries the camera's level of a dual fisheye, once it is not one.
    let lenses =
        DualFisheye::nominal(190.0).with_level(Some("Insta360 X5"), (1, 1), [-0.5, 0.5, 0.5]);
    let mut q = crate::video360::projection::Projection::dual_fisheye(lenses);
    q.kind = crate::video360::projection::ProjectionKind::Equirectangular;
    assert_eq!(lv(&shader_opts(&v, &q, true)), IDENTITY_ROWS);
}

#[test]
fn the_pose_of_a_panorama_picture_levels_it_only_while_levelling_is_on() {
    let rot = [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
    let p = Projection {
        level: Some(rot),
        ..ProjectionOverride::Equirectangular {
            stereo: StereoLayout::Mono,
        }
        .to_projection()
    };
    assert!(p.can_level());
    let v = ViewState::initial(&p);
    let on = lv(&shader_opts(&v, &p, true));
    assert_eq!(on, rot.iter().flatten().copied().collect::<Vec<_>>());
    assert_eq!(lv(&shader_opts(&v, &p, false)), IDENTITY_ROWS);
    assert_eq!(level_rotation(&p, true), Some(rot));
    assert_eq!(level_rotation(&p, false), None);
    // Another kind of picture ignores it.
    let q = Projection {
        kind: ProjectionKind::Eac,
        ..p
    };
    assert_eq!(level_rotation(&q, true), None);
    assert!(!q.can_level());
}

#[test]
fn the_picture_is_placed_on_the_sphere_for_equirectangular_pictures_only() {
    let off = |o: &str| {
        let get = |name: &str| -> f64 {
            o.split(',')
                .find_map(|kv| kv.strip_prefix(&format!("{name}=")))
                .expect(name)
                .parse()
                .expect("number")
        };
        (get("eq_off_h"), get("eq_off_v"))
    };
    let crop = Projection {
        center_h: 45.0,
        center_v: -20.5,
        coverage_h: 90.0,
        coverage_v: 60.0,
        ..ProjectionOverride::Equirectangular {
            stereo: StereoLayout::Mono,
        }
        .to_projection()
    };
    let v = ViewState::default();
    assert_eq!(off(&shader_opts(&v, &crop, true)), (45.0, -20.5));
    // Out of range values are held in range, and every other picture is at the middle.
    let wild = Projection {
        center_h: 700.0,
        center_v: f64::NAN,
        ..crop
    };
    assert_eq!(off(&shader_opts(&v, &wild, true)), (180.0, 0.0));
    for kind in [
        ProjectionKind::DualFisheye,
        ProjectionKind::Eac,
        ProjectionKind::Flat,
    ] {
        let p = Projection { kind, ..crop };
        assert_eq!(off(&shader_opts(&v, &p, true)), (0.0, 0.0), "{kind:?}");
    }
    assert_eq!(off(&shader_opts(&v, &Projection::flat(), true)), (0.0, 0.0));
}

/// The part of the shader that draws an equirectangular picture, in the form the ports copy.
fn shader_source_of(name: &str) -> &'static str {
    let start = SHADER_SOURCE.find(name).expect(name);
    &SHADER_SOURCE[start..start + 600.min(SHADER_SOURCE.len() - start)]
}

#[test]
fn the_shader_places_the_picture_and_levels_it_in_mode_0() {
    // The longitude is measured from the middle of the picture and wrapped to (-pi, pi], the
    // latitude too, before the coverage division.
    let to_uv = shader_source_of("vec3 to_uv(vec3 d) {");
    assert!(
        to_uv.contains("float lon = atan(d.x, d.z) - radians(uOffH);"),
        "{to_uv}"
    );
    assert!(
        to_uv.contains("lon -= 2.0 * PI * ceil((lon - PI) / (2.0 * PI));"),
        "{to_uv}"
    );
    assert!(
        to_uv.contains("float lat = asin(clamp(d.y, -1.0, 1.0)) - radians(uOffV);"),
        "{to_uv}"
    );
    assert!(
        to_uv.contains("0.5 + lon / radians(uCovH)")
            && to_uv.contains("0.5 - lat / radians(uCovV)")
    );
    // A picture that wraps all round keeps its seam whatever its place.
    assert!(
        SHADER_SOURCE.contains("uv.x = (uCovH >= 359.9) ? fract(uv.x) : clamp(uv.x, 0.0, 1.0);")
    );
    // Both parameters exist, within the ranges the options keep them in.
    for (name, limit) in [("eq_off_h", "180"), ("eq_off_v", "90")] {
        let at = SHADER_SOURCE.find(&format!("//!PARAM {name}")).expect(name);
        let decl = &SHADER_SOURCE[at..at + 180];
        assert!(
            decl.contains(&format!("//!MINIMUM -{limit}"))
                && decl.contains(&format!("//!MAXIMUM {limit}")),
            "{decl}"
        );
    }
    // The pose turns every ray into the picture's frame before it is looked up, also when the
    // output pixel covers several source pixels.
    let mode0 = SHADER_SOURCE
        .split("vec4 sphere_pixel(")
        .nth(1)
        .expect("hook");
    assert!(mode0.contains("vec3 d0 = level(r0);"));
    assert!(mode0.contains("to_uv(level(ray(pos + o * px, aspect)))"));
}

#[test]
fn an_unwritable_shader_folder_does_not_stop_the_player_starting() {
    let dir = std::env::temp_dir().join(format!("lanterna-shader-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // A plain file where the `shaders` folder should go: the write fails on every platform.
    std::fs::write(dir.join("shaders"), b"x").unwrap();
    assert!(install_shader(&dir).is_err());
    let path = install_shader_or_path(&dir);
    assert!(path.ends_with("/shaders/equirect.glsl"), "{path}");
    let _ = std::fs::remove_dir_all(&dir);
}
