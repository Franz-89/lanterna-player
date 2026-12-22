use super::cube::{self, Dimension};
use super::curves::{LogProfile, apple};
use super::gamut::{Gamut, apply};
use super::rec709::{compress_gamut, display_signal, oetf, tone, tone_scalar};
use super::shader::SourceRange;
use super::*;

fn code(profile: LogProfile, light: f64) -> f64 {
    profile.encode(light) * 1023.0
}

#[test]
fn slog3_matches_the_published_code_values() {
    // Sony: 0 % reflectance is code 95, 18 % grey 420, 90 % white 598.
    let p = LogProfile::SLog3;
    assert_eq!(LogProfile::SLog3Cine.encode(0.18), p.encode(0.18));
    assert!((code(p, 0.0) - 95.0).abs() < 1e-9);
    assert!((code(p, 0.18) - 420.0).abs() < 1e-9);
    assert!((code(p, 0.90) - 598.0).abs() < 0.2);
    assert!((p.decode(420.0 / 1023.0) - 0.18).abs() < 1e-9);
    assert!(p.decode(95.0 / 1023.0).abs() < 1e-9);
    // The top of the scale: 1.0 is about 38 times the grey card.
    assert!((p.decode(1.0) - 38.42).abs() < 0.05);
}

#[test]
fn vlog_matches_the_published_code_values() {
    // Panasonic: 0 % is 128, 18 % is 433, 90 % is 602 (10 bit).
    let p = LogProfile::VLog;
    assert_eq!(code(p, 0.0).round(), 128.0);
    assert_eq!(code(p, 0.18).round(), 433.0);
    assert_eq!(code(p, 0.90).round(), 602.0);
}

#[test]
fn dlog_matches_the_published_code_values() {
    // DJI: 0 % is 95, 18 % is 408, 90 % is 586 (10 bit).
    let p = LogProfile::DLog;
    assert_eq!(code(p, 0.0).round(), 95.0);
    assert_eq!(code(p, 0.18).round(), 408.0);
    assert_eq!(code(p, 0.90).round(), 586.0);
}

#[test]
fn apple_log_matches_the_published_grey() {
    let p = LogProfile::AppleLog;
    assert!((p.encode(0.18) - 0.488_272_458_526_867_6).abs() < 1e-9);
    assert!((p.decode(0.488_272_458_526_867_6) - 0.18).abs() < 1e-9);
    // The two parts of the curve join.
    let below = apple::C * (apple::RT - apple::R0).powi(2);
    let above = apple::GAMMA * (apple::RT + apple::BETA).log2() + apple::DELTA;
    assert!((below - above).abs() < 1e-6, "{below} vs {above}");
}

#[test]
fn every_curve_round_trips_and_rises() {
    for p in LogProfile::ALL {
        let mut last = f64::NEG_INFINITY;
        for i in 0..=2000 {
            // Scene light from deep shadow to far above white, spaced like stops.
            let light = 0.001 * 2f64.powf(f64::from(i) / 2000.0 * 15.0);
            let s = p.encode(light);
            assert!(s > last, "{p:?} is not rising at {light}");
            last = s;
            let back = p.decode(s);
            assert!(
                (back - light).abs() <= light * 1e-9 + 1e-12,
                "{p:?}: {light} came back as {back}"
            );
        }
    }
}

#[test]
fn curves_are_continuous_at_their_joins() {
    for (p, at) in [
        (LogProfile::SLog3, 0.011_25),
        (LogProfile::SLog3Cine, 0.011_25),
        (LogProfile::VLog, 0.01),
        (LogProfile::DLog, 0.0078),
        (LogProfile::AppleLog, 0.01),
    ] {
        let d = 1e-9;
        let step = (p.encode(at + d) - p.encode(at - d)).abs();
        // The printed D-Log constants are rounded, so its two parts differ by a hair at the join.
        assert!(step < 1e-5, "{p:?} jumps by {step} at {at}");
    }
}

#[test]
fn decoding_survives_signals_outside_the_range() {
    for p in LogProfile::ALL {
        for s in [-1.0, -0.001, 0.0, 1.0, 1.5, f64::MIN_POSITIVE] {
            assert!(p.decode(s).is_finite(), "{p:?} at {s}");
        }
    }
}

#[test]
fn gamut_matrices_keep_neutral_colours_neutral() {
    for g in [
        Gamut::Rec2020,
        Gamut::SGamut3,
        Gamut::SGamut3Cine,
        Gamut::VGamut,
        Gamut::DGamut,
    ] {
        let m = g.to_rec709();
        for row in m {
            assert!((row.iter().sum::<f64>() - 1.0).abs() < 1e-9, "{g:?}");
        }
        let grey = apply(&m, [0.3, 0.3, 0.3]);
        assert!(grey.iter().all(|c| (c - 0.3).abs() < 1e-9), "{g:?}");
    }
}

fn assert_matrix(got: [[f64; 3]; 3], want: [[f64; 3]; 3], tolerance: f64) {
    for r in 0..3 {
        for c in 0..3 {
            assert!(
                (got[r][c] - want[r][c]).abs() < tolerance,
                "[{r}][{c}]: {} vs {}",
                got[r][c],
                want[r][c]
            );
        }
    }
}

#[test]
fn d_gamut_to_rec709_matches_the_dji_matrix() {
    // The matrix printed in the D-Log and D-Gamut white paper.
    assert_matrix(
        Gamut::DGamut.to_rec709(),
        [
            [1.6746, -0.5797, -0.0949],
            [-0.0981, 1.3340, -0.2359],
            [-0.0410, -0.2430, 1.2840],
        ],
        2e-3,
    );
}

#[test]
fn rec2020_to_rec709_matches_the_standard_matrix() {
    // ITU-R BT.2087.
    assert_matrix(
        Gamut::Rec2020.to_rec709(),
        [
            [1.6605, -0.5876, -0.0728],
            [-0.1246, 1.1329, -0.0083],
            [-0.0182, -0.1006, 1.1187],
        ],
        2e-4,
    );
}

#[test]
fn the_wider_sony_gamut_keeps_the_rec709_primaries_inside() {
    // A pure Rec.709 red, written in each gamut, must come back as itself.
    for g in [Gamut::SGamut3, Gamut::SGamut3Cine] {
        let to709 = g.to_rec709();
        let back = super::gamut::invert(&to709);
        let red = apply(&to709, apply(&back, [1.0, 0.0, 0.0]));
        assert!((red[0] - 1.0).abs() < 1e-9 && red[1].abs() < 1e-9 && red[2].abs() < 1e-9);
    }
}

#[test]
fn the_tone_curve_has_a_long_smooth_shoulder_and_a_slight_toe() {
    assert_eq!(tone_scalar(-0.3), 0.0);
    assert_eq!(tone_scalar(0.0), 0.0);
    // Grey card and diffuse white at their signals.
    assert!((oetf(tone_scalar(0.18)) - 0.43).abs() < 0.015);
    assert!((oetf(tone_scalar(0.9)) - 0.80).abs() < 0.015);
    // Monotonic and below 1 over the whole range of the cameras' curves, with no kink: the slope
    // changes slowly (second difference small relative to the step).
    let mut last = 0.0;
    let mut last_slope = f64::MAX;
    let mut x = 0.0005;
    while x < 60.0 {
        let y = tone_scalar(x);
        assert!(y > last && y < 1.0, "{x} -> {y}");
        let slope = (y - last) / (x * 0.01).max(0.0005);
        assert!(slope <= last_slope * 1.2 + 1e-9 || x < 0.05, "kink at {x}");
        if x >= 0.05 {
            last_slope = slope;
        }
        last = y;
        x *= 1.01;
    }
    // Highlights far above white still differ: 2, 4 and 8 times a diffuser.
    let (a, b, c) = (tone_scalar(1.8), tone_scalar(3.6), tone_scalar(7.2));
    assert!(b - a > 0.02 && c - b > 0.02);
    // Blacks sit below the Rec.709 straight line: a toe.
    assert!(oetf(tone_scalar(0.01)) < oetf(0.01));
}

#[test]
fn a_bright_colour_keeps_its_hue_and_only_loses_saturation_near_the_clip() {
    // Bright skin, scene light 1.7 / 1.1 / 0.8: the order and a good part of the ratios survive.
    let out = tone([1.7, 1.1, 0.8]);
    assert!(
        out[0] > out[1] && out[1] > out[2] && out[2] > 0.3,
        "{out:?}"
    );
    assert!(out[0] < 0.95);
    // The ratio of red to blue is kept better than by tone-mapping each channel alone.
    let per = [tone_scalar(1.7), tone_scalar(1.1), tone_scalar(0.8)];
    assert!(out[0] / out[2] > per[0] / per[2]);
    // A neutral colour stays neutral and grey stays grey.
    let n = tone([5.0, 5.0, 5.0]);
    assert!((n[0] - n[1]).abs() < 1e-12 && (n[1] - n[2]).abs() < 1e-12);
    // Near the clip a colour is much closer to grey than a bright mid-tone is.
    let sat = |c: [f64; 3]| (c[0] - c[2]) / c[0];
    assert!(sat(tone([38.0, 20.0, 10.0])) < 0.75 * sat(tone([2.0, 1.05, 0.53])));
}

#[test]
fn rec709_oetf_has_the_standard_points() {
    assert!((oetf(0.18) - 0.409_007).abs() < 1e-5);
    assert!((oetf(1.0) - 1.0).abs() < 1e-12);
    assert!((oetf(0.01) - 0.045).abs() < 1e-12);
    for v in [0.0, 0.03, 0.08, 0.5, 0.9, 1.0] {
        assert!((super::rec709::oetf(super::rec709::inverse_oetf(v)) - v).abs() < 1e-9);
    }
}

#[test]
fn colours_outside_rec709_keep_their_brightness_and_hue_order() {
    let out = compress_gamut([0.4, 0.1, -0.05]);
    assert!(out.iter().all(|c| *c >= -1e-12));
    let y = |c: [f64; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    assert!((y(out) - y([0.4, 0.1, -0.05])).abs() < 1e-12);
    assert!(out[0] > out[1] && out[1] > out[2]);
    assert_eq!(compress_gamut([0.2, 0.3, 0.4]), [0.2, 0.3, 0.4]);
    assert_eq!(compress_gamut([-0.1, -0.1, -0.1]), [0.0; 3]);
}

#[test]
fn a_log_grey_card_comes_out_as_a_rec709_grey_card() {
    // 18 % grey in each format is the same Rec.709 signal (0.41 to 0.44), and it is neutral.
    let want = 0.43;
    for (p, code10) in [
        (LogProfile::SLog3, 420.0),
        (LogProfile::SLog3Cine, 420.0),
        (LogProfile::VLog, 433.0),
        (LogProfile::DLog, 408.0),
        (LogProfile::AppleLog, 0.488_272_458_5 * 1023.0),
    ] {
        let out = convert(p, [code10 / 1023.0; 3]);
        for c in out {
            assert!((c - want).abs() < 0.015, "{p:?}: {c} vs {want}");
        }
        assert!((out[0] - out[1]).abs() < 1e-9 && (out[1] - out[2]).abs() < 1e-9);
    }
}

#[test]
fn conversion_never_clips_hard_and_keeps_order() {
    for p in LogProfile::ALL {
        let mut last = -1.0;
        let mut top = 0.0;
        for i in 0..=1023 {
            let out = convert(p, [f64::from(i) / 1023.0; 3])[1];
            assert!((0.0..=1.0).contains(&out), "{p:?} {i}: {out}");
            assert!(out >= last - 1e-12, "{p:?} falls at {i}");
            last = out;
            top = out;
        }
        // The brightest signal stays below pure white and the last steps still differ.
        assert!(top <= 1.0);
        let near = convert(p, [1000.0 / 1023.0; 3])[1];
        assert!(top - near > 0.0 || top >= 0.9999);
        // 90 % white sits near 0.8, with the whole shoulder above it for brighter things.
        let white = convert(p, [p.encode(0.9); 3])[1];
        assert!(white < 0.82 && white > 0.78, "{p:?}: {white}");
    }
}

#[test]
fn a_saturated_log_colour_stays_in_range() {
    for p in LogProfile::ALL {
        for rgb in [
            [0.9, 0.1, 0.1],
            [0.1, 0.9, 0.1],
            [0.05, 0.05, 0.95],
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 1.0],
        ] {
            let out = convert(p, rgb);
            assert!(
                out.iter().all(|c| c.is_finite() && (0.0..=1.0).contains(c)),
                "{p:?} {rgb:?} -> {out:?}"
            );
        }
    }
    let _ = display_signal([1e9, 0.0, -1e9]);
}

#[test]
fn the_two_sony_gamuts_differ_only_in_colour() {
    let (a, b) = (LogProfile::SLog3, LogProfile::SLog3Cine);
    let grey = [0.5; 3];
    for (x, y) in convert(a, grey).into_iter().zip(convert(b, grey)) {
        assert!((x - y).abs() < 1e-12);
    }
    let green = [0.3, 0.6, 0.3];
    let (x, y) = (convert(a, green), convert(b, green));
    assert!((x[1] - y[1]).abs() > 0.01, "{x:?} {y:?}");
}

#[test]
fn profile_ids_round_trip() {
    for p in LogProfile::ALL {
        assert_eq!(LogProfile::from_id(p.id()), Some(p));
    }
    for choice in [
        LogColors::Off,
        LogColors::Profile(LogProfile::SLog3),
        LogColors::Profile(LogProfile::AppleLog),
        LogColors::Lut(PathBuf::from("C:\\Users\\a b\\look: 1.cube")),
    ] {
        assert_eq!(LogColors::from_id(&choice.id()), Some(choice));
    }
    assert_eq!(LogColors::from_id("nonsense"), None);
    assert_eq!(LogColors::from_id("lut:"), None);
    assert_eq!(LogColors::from_id(""), None);
}

// --- .cube files ----------------------------------------------------------------------------------

fn identity_3d(n: usize) -> String {
    let mut s = format!("# made by a test\nTITLE \"identity\"\nLUT_3D_SIZE {n}\n");
    for b in 0..n {
        for g in 0..n {
            for r in 0..n {
                let d = (n - 1) as f64;
                s.push_str(&format!(
                    "{} {} {}\n",
                    r as f64 / d,
                    g as f64 / d,
                    b as f64 / d
                ));
            }
        }
    }
    s
}

#[test]
fn a_3d_table_is_read_in_file_order() {
    let c = cube::parse(identity_3d(3).as_bytes()).unwrap();
    assert_eq!(
        (c.dimension, c.size, c.data.len()),
        (Dimension::Three, 3, 27)
    );
    assert_eq!(c.data[1], [0.5, 0.0, 0.0], "red varies fastest");
    assert_eq!(c.data[3], [0.0, 0.5, 0.0]);
    assert_eq!(c.data[9], [0.0, 0.0, 0.5]);
    assert_eq!((c.domain_min, c.domain_max), ([0.0; 3], [1.0; 3]));
}

#[test]
fn a_1d_table_with_a_domain_and_crlf_and_bom_is_read() {
    let text = "\u{feff}TITLE x\r\n  # c\r\nDOMAIN_MIN -0.1 0 0\r\nDOMAIN_MAX 1.5 2 2\r\n\r\nLUT_1D_SIZE 2\r\n0 0 0\r\n1 1 1\r\n";
    let c = cube::parse(text.as_bytes()).unwrap();
    assert_eq!((c.dimension, c.size), (Dimension::One, 2));
    assert_eq!(c.domain_min, [-0.1, 0.0, 0.0]);
    assert_eq!(c.domain_max, [1.5, 2.0, 2.0]);
}

#[test]
fn resolve_input_range_lines_set_the_domain() {
    let text = "LUT_3D_INPUT_RANGE 0.0 0.5\nLUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";
    let c = cube::parse(text.as_bytes()).unwrap();
    assert_eq!(c.domain_max, [0.5; 3]);
}

fn rejects(text: &str, reason: &str) {
    match cube::parse(text.as_bytes()) {
        Ok(_) => panic!("accepted: {text:?}"),
        Err(e) => assert!(
            e.0.contains(reason),
            "{:?} gave {:?}, wanted {reason:?}",
            text,
            e.0
        ),
    }
}

#[test]
fn bad_tables_are_refused_with_a_reason() {
    rejects("", "no LUT_1D_SIZE");
    rejects("# only a comment\n", "no LUT_1D_SIZE");
    rejects("0 0 0\n", "data before the table size");
    rejects("LUT_3D_SIZE 2\n0 0 0\n", "1 entries");
    rejects("LUT_1D_SIZE 2\n0 0 0\n1 1 1\n2 2 2\n", "more data");
    rejects("LUT_1D_SIZE 2\nLUT_3D_SIZE 2\n", "more than one");
    rejects("LUT_1D_SIZE 1\n0 0 0\n", "outside");
    rejects("LUT_3D_SIZE 66\n", "outside");
    rejects("LUT_3D_SIZE 0\n", "outside");
    rejects("LUT_1D_SIZE 16385\n", "outside");
    rejects("LUT_3D_SIZE 99999999999999999999999\n", "whole number");
    rejects("LUT_3D_SIZE -3\n", "whole number");
    rejects("LUT_3D_SIZE\n", "whole number");
    rejects("LUT_3D_SIZE 2 2\n", "whole number");
    rejects("LUT_1D_SIZE 2\n0 0\n1 1 1\n", "three finite");
    rejects("LUT_1D_SIZE 2\n0 0 0 0\n1 1 1\n", "three finite");
    rejects("LUT_1D_SIZE 2\n0 NaN 0\n1 1 1\n", "three finite");
    rejects("LUT_1D_SIZE 2\n0 inf 0\n1 1 1\n", "three finite");
    rejects("LUT_1D_SIZE 2\n0 abc 0\n1 1 1\n", "three finite");
    rejects("LUT_1D_SIZE 2\nnan nan nan\n1 1 1\n", "unknown keyword");
    rejects(
        "LUT_1D_SIZE 2\n0 0 0\n1 1 1\nDOMAIN_MAX 1 1\n",
        "three numbers",
    );
    rejects(
        "DOMAIN_MIN 1 1 1\nDOMAIN_MAX 0 0 0\nLUT_1D_SIZE 2\n0 0 0\n1 1 1\n",
        "below",
    );
    rejects(
        "DOMAIN_MIN 0 0 0\nDOMAIN_MAX 0 1 1\nLUT_1D_SIZE 2\n0 0 0\n1 1 1\n",
        "below",
    );
    rejects("LUT_1D_SIZE 2\n0 0 0\nLUT_1D_SIZE 2\n", "more than one");
    rejects("LUT_1D_SIZE 2\n0 0 0\nLUT_3D_SIZE 2\n", "more than one");
    rejects("PLAY_MUSIC 1\n", "unknown keyword");
}

#[test]
fn a_size_after_data_is_refused() {
    rejects("0 0 0\nLUT_1D_SIZE 2\n", "data before");
}

#[test]
fn hostile_input_is_refused_without_panicking() {
    assert!(cube::parse(&[0xff, 0xfe, 0x00, 0x01]).is_err());
    assert!(cube::parse(b"\x00\x00\x00").is_err());
    // A very long line, a lot of lines, a lot of whitespace.
    assert!(
        cube::parse(format!("LUT_1D_SIZE 2\n{}\n", "1 ".repeat(1_000_000)).as_bytes()).is_err()
    );
    assert!(cube::parse("\n".repeat(2_000_000).as_bytes()).is_err());
    let many = format!("LUT_3D_SIZE 2\n{}", "0 0 0\n".repeat(100_000));
    assert!(cube::parse(many.as_bytes()).is_err());
    assert!(
        cube::parse(&vec![b'#'; 40 * 1024 * 1024]).is_err(),
        "over the size limit"
    );
    // Pseudo-random bytes and mangled real tables never panic.
    let mut x = 0x2545_f491_4f6c_dd1du64;
    let real = identity_3d(2).into_bytes();
    for round in 0..300 {
        let mut bytes = real.clone();
        for _ in 0..(1 + round % 7) {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let at = (x as usize) % bytes.len();
            bytes[at] = (x >> 40) as u8;
        }
        let _ = cube::parse(&bytes);
        let _ = cube::parse(&bytes[..(x as usize) % bytes.len()]);
    }
}

#[test]
fn reading_a_file_checks_the_size_and_kind() {
    let dir = tempfile::tempdir().unwrap();
    let ok = dir.path().join("look.cube");
    std::fs::write(&ok, identity_3d(2)).unwrap();
    assert!(cube::read_file(&ok).is_ok());
    assert!(cube::read_file(&dir.path().join("missing.cube")).is_err());
    assert!(
        cube::read_file(dir.path()).is_err(),
        "a folder is not a table"
    );
    // A missing file has no text of the system's: the apps say it in the user's language.
    let gone = cube::read_file(&dir.path().join("gone.cube")).unwrap_err();
    assert_eq!(gone.0, cube::MISSING);
    assert!(gone.0.is_empty());
    let big = dir.path().join("big.cube");
    std::fs::write(&big, vec![b' '; (cube::MAX_FILE_BYTES + 1) as usize]).unwrap();
    assert!(cube::read_file(&big).unwrap_err().0.contains("larger"));
}

// --- generated hooks ------------------------------------------------------------------------------

#[test]
fn a_built_in_hook_names_its_curve_and_its_constants() {
    for p in LogProfile::ALL {
        for limited in [false, true] {
            let s = shader::builtin(p, SourceRange { limited, bits: 10 });
            assert!(s.starts_with("//!HOOK MAIN\n//!BIND HOOKED\n"));
            assert!(s.contains("vec4 hook()") && s.contains("float decode("));
            assert_eq!(s.contains("p = ("), limited);
            assert!(!s.contains("NaN") && !s.contains("inf"));
        }
    }
    let s = shader::builtin(
        LogProfile::SLog3,
        SourceRange {
            limited: false,
            bits: 10,
        },
    );
    assert!(s.contains("2.615000000000000e2"), "the S-Log3 step");
    assert!(
        s.contains("1.711e2") || s.contains("1.712102946929"),
        "the toe"
    );
}

#[test]
fn the_limited_range_formula_follows_the_sample_depth() {
    let text = |bits| {
        shader::builtin(
            LogProfile::VLog,
            SourceRange {
                limited: true,
                bits,
            },
        )
    };
    // 8 bits: (16 + 219 p) / 255. 10 bits: (64 + 876 p) / 1023.
    let eight = text(8);
    assert!(
        eight
            .contains("p = (1.600000000000000e1 + 2.190000000000000e2 * p) / 2.550000000000000e2;")
    );
    let ten = text(10);
    assert!(
        ten.contains("p = (6.400000000000000e1 + 8.760000000000000e2 * p) / 1.023000000000000e3;")
    );
}

#[test]
fn the_sample_depth_comes_from_the_pixel_format_name() {
    for (name, bits) in [
        ("yuv420p", 8),
        ("nv12", 8),
        ("yuvj420p", 8),
        ("yuv422p10", 10),
        ("yuv422p10le", 10),
        ("p010", 10),
        ("p010le", 10),
        ("yuv444p12", 12),
        ("gbrp10", 10),
        ("p016", 16),
        ("rgb24", 8),
    ] {
        assert_eq!(shader::bits_of_pixel_format(name), Some(bits), "{name}");
    }
    assert_eq!(shader::bits_of_pixel_format(""), None);
}

#[test]
fn a_table_hook_carries_every_entry_as_four_16_bit_channels() {
    let c = cube::parse(identity_3d(3).as_bytes()).unwrap();
    let s = shader::lut(&c);
    assert!(s.contains("//!SIZE 3 3 3\n//!FORMAT rgba16"));
    let hex = s.lines().find(|l| l.len() > 100).unwrap();
    assert_eq!(hex.len(), 27 * 4 * 2 * 2);
    // Entry 1 is red 0.5 (0x8000, little endian), then 0, 0 and opaque.
    assert_eq!(&hex[16..32], "008000000000ffff");
    let one = cube::parse(b"LUT_1D_SIZE 2\n0 0 0\n1 1 1\n").unwrap();
    let s = shader::lut(&one);
    assert!(s.contains("//!SIZE 2 1\n"));
    // A table takes the picture as mpv delivers it: no range conversion.
    assert!(!s.contains("p = ("));
}

#[test]
fn a_table_with_values_outside_0_to_1_keeps_them_through_an_affine_map() {
    // A 1D table from -0.5 to 0.5: the texels are 0 and 1, the shader maps them back.
    let c = cube::parse(b"LUT_1D_SIZE 2\n-0.5 -0.5 -0.5\n0.5 0.5 0.5\n").unwrap();
    let s = shader::lut(&c);
    let hex = s
        .lines()
        .find(|l| l.len() > 30 && !l.contains(' '))
        .unwrap();
    assert_eq!(&hex[..16], "000000000000ffff");
    assert_eq!(&hex[16..32], "ffffffffffffffff");
    assert!(s.contains("const float LO = -5.000000000000000e-1;"));
    assert!(s.contains("const float SPAN = 1.000000000000000e0;"));
}

#[test]
fn a_domain_that_single_precision_cannot_normalise_is_refused() {
    for domain in [
        "DOMAIN_MIN 0 0 0\nDOMAIN_MAX 1e-9 1 1\n",
        "DOMAIN_MIN -3e38 0 0\nDOMAIN_MAX 3e38 1 1\n",
    ] {
        let text = format!("LUT_1D_SIZE 2\n{domain}0 0 0\n1 1 1\n");
        assert!(
            cube::parse(text.as_bytes())
                .unwrap_err()
                .0
                .contains("domain"),
            "{domain}"
        );
    }
}

#[test]
fn a_line_of_a_million_words_is_refused_without_collecting_them() {
    let mut text = String::from("LUT_1D_SIZE 2\n");
    text.push_str(&"1 ".repeat(1_000_000));
    text.push('\n');
    assert!(cube::parse(text.as_bytes()).is_err());
    let mut text = String::from("TITLE ");
    text.push_str(&"x ".repeat(1_000_000));
    text.push_str("\nLUT_1D_SIZE 2\n0 0 0\n1 1 1\n");
    assert!(cube::parse(text.as_bytes()).is_ok());
}

#[cfg(unix)]
#[test]
fn a_named_pipe_is_not_read() {
    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join("table.cube");
    rustix::fs::mknodat(
        rustix::fs::CWD,
        &fifo,
        rustix::fs::FileType::Fifo,
        rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR,
        0,
    )
    .unwrap();
    assert!(cube::read_file(&fifo).unwrap_err().0.contains("not a file"));
}

#[test]
fn hooks_are_stored_once_by_content_and_old_ones_are_pruned() {
    let dir = tempfile::tempdir().unwrap();
    let a = cache::store(dir.path(), "//!HOOK MAIN\nA\n", &[]).unwrap();
    let again = cache::store(dir.path(), "//!HOOK MAIN\nA\n", &[]).unwrap();
    assert_eq!(a, again);
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "//!HOOK MAIN\nA\n");
    // A damaged copy is replaced.
    std::fs::write(&a, "x").unwrap();
    cache::store(dir.path(), "//!HOOK MAIN\nA\n", &[]).unwrap();
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "//!HOOK MAIN\nA\n");
    for i in 0..(cache::KEEP + 5) {
        cache::store(dir.path(), &format!("//!HOOK MAIN\n{i}\n"), &[]).unwrap();
    }
    let n = std::fs::read_dir(dir.path().join(cache::FOLDER))
        .unwrap()
        .count();
    assert!(n <= cache::KEEP, "{n} files");
    assert!(
        std::fs::read_dir(dir.path().join(cache::FOLDER))
            .unwrap()
            .all(|e| e.unwrap().path().extension().is_some_and(|x| x == "glsl")),
        "no temporary files stay"
    );
}

#[test]
fn an_active_hook_is_never_pruned_and_old_temporary_files_are_swept() {
    let dir = tempfile::tempdir().unwrap();
    let active = cache::store(dir.path(), "//!HOOK MAIN\nactive\n", &[]).unwrap();
    // Make it the oldest of all.
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(86_400);
    std::fs::File::options()
        .write(true)
        .open(&active)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let folder = dir.path().join(cache::FOLDER);
    let leftover = folder.join("0000000000000000.glsl.999-1.tmp");
    std::fs::write(&leftover, "half").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&leftover)
        .unwrap()
        .set_modified(old)
        .unwrap();
    for i in 0..(cache::KEEP + 5) {
        cache::store(dir.path(), &format!("//!HOOK MAIN\n{i}\n"), &[&active]).unwrap();
    }
    assert!(active.exists(), "the hook mpv uses stays");
    assert!(!leftover.exists(), "a leftover of a dead write goes");
}
