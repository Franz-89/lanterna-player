use super::*;
use crate::video360::projection::ProjectionOverride;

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
    // ...even for a projection that carries a level, once it is not a dual fisheye.
    let lenses =
        DualFisheye::nominal(190.0).with_level(Some("Insta360 X5"), (1, 1), [-0.5, 0.5, 0.5]);
    let mut q = crate::video360::projection::Projection::dual_fisheye(lenses);
    q.kind = crate::video360::projection::ProjectionKind::Equirectangular;
    assert_eq!(lv(&shader_opts(&v, &q, true)), IDENTITY_ROWS);
    // ...and the equirectangular path of the shader never reads it.
    let mode0 = SHADER_SOURCE.split("vec4 hook() {").nth(1).expect("hook");
    assert!(!mode0.contains("level(") && !mode0.contains("eq_lv_"));
    let level_calls: Vec<_> = SHADER_SOURCE.match_indices("level(").collect();
    assert!(
        level_calls.len() >= 3,
        "definition and the dual-fisheye calls"
    );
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
