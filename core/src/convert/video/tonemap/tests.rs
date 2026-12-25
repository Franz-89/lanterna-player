use std::process::Command;

use super::*;
use crate::image::pq::{pq_nits, pq_signal};

/// The signal of a grey of `nits` on a screen, by each curve.
fn grey(curve: Curve, nits: f64) -> [f64; 3] {
    let signal = match curve {
        Curve::Pq => pq_signal(nits),
        Curve::Hlg => {
            // Under the OOTF of a screen of 1000 nits, then the OETF.
            let light = (nits / 1000.0).powf(1.0 / 1.2);
            match light <= 1.0 / 12.0 {
                true => (3.0 * light).sqrt(),
                false => 0.17883277 * (12.0 * light - 0.28466892).ln() + 0.55991073,
            }
        }
    };
    [signal; 3]
}

fn codes(tone: Tone, signal: [f64; 3]) -> [u8; 3] {
    tone.sdr(signal).map(|value| (value * 255.0).round() as u8)
}

#[test]
fn greys_stay_neutral_and_white_is_not_dim() {
    for curve in [Curve::Pq, Curve::Hlg] {
        let tone = Tone::of(curve, Some(1000));
        for (nits, code) in [
            (0.0, 0),
            (18.0, 71),
            (50.0, 113),
            (203.0, 211),
            (1000.0, 255),
        ] {
            let [r, g, b] = codes(tone, grey(curve, nits));
            assert!(r == g && g == b, "{curve:?} {nits}: {r} {g} {b}");
            assert!(r.abs_diff(code) <= 1, "{curve:?} {nits}: {r}, not {code}");
        }
        let ramp: Vec<f64> = (0..=1000)
            .map(|nits| tone.sdr(grey(curve, f64::from(nits)))[1])
            .collect();
        assert!(
            ramp.windows(2).all(|pair| pair[1] >= pair[0] - 1e-9),
            "{curve:?}"
        );
        // The highlights keep their order above reference white.
        assert!(ramp[400] > ramp[203] && ramp[1000] > ramp[400], "{curve:?}");
    }
}

#[test]
fn the_reference_white_of_hlg_is_three_quarters_of_its_signal() {
    let tone = Tone::of(Curve::Hlg, None);
    assert!(codes(tone, [0.75; 3])[0].abs_diff(211) <= 1);
}

#[test]
fn a_saturated_highlight_keeps_its_colour() {
    let tone = Tone::of(Curve::Pq, Some(1000));
    // The primaries of BT.2020, outside BT.709, from shadows to the brightest.
    for nits in [20.0, 100.0, 300.0, 600.0, 1000.0] {
        for channel in 0..3 {
            let mut signal = [0.0; 3];
            signal[channel] = pq_signal(nits);
            let colour = tone.sdr(signal);
            for other in (0..3).filter(|&c| c != channel) {
                assert!(colour[other] < 0.02, "{nits} {channel}: {colour:?}");
            }
            assert!(colour[channel] > 0.2, "{nits} {channel}: {colour:?}");
        }
    }
}

#[test]
fn a_colour_inside_bt709_is_dimmed_as_its_brightest_part() {
    let tone = Tone::of(Curve::Pq, Some(1000));
    // 600 nits of the red of BT.709, in the terms of BT.2020.
    let red = tone.sdr([0.627404, 0.069097, 0.016391].map(|part| pq_signal(600.0 * part)));
    assert!(red[0] > 0.98, "{red:?}");
    assert!(red[1] < 0.03 && red[2] < 0.03, "{red:?}");
}

#[test]
fn the_peak_of_the_file_is_taken_where_it_says_one() {
    let peak = |curve, said| Tone::of(curve, said).peak;
    assert_eq!(peak(Curve::Pq, Some(4000)), 4000);
    // What libmpv says of a PQ file that says none, and what is no peak at all.
    for none in [None, Some(10_000), Some(100)] {
        assert_eq!(peak(Curve::Pq, none), 1000, "{none:?}");
    }
    assert_eq!(peak(Curve::Hlg, Some(4000)), 1000);
    assert!((pq_nits(pq_signal(203.0)) - 203.0).abs() < 1e-6);
}

#[test]
fn a_mastering_peak_under_the_white_of_the_table_is_taken_and_keeps_the_curve() {
    for said in [203, 250, 299, 300] {
        let tone = Tone::of(Curve::Pq, Some(said));
        assert_eq!(u32::from(tone.peak), said);
        let ramp: Vec<f64> = (0..=10_000)
            .map(|nits| tone.sdr(grey(Curve::Pq, f64::from(nits)))[1])
            .collect();
        assert!(ramp.iter().all(|v| (0.0..=1.0).contains(v)), "{said}");
        assert!(
            ramp.windows(2).all(|pair| pair[1] >= pair[0] - 1e-9),
            "{said}"
        );
        // Nothing is bent: reference white is 255 * (203 / 300) ^ (1 / 2.2).
        assert!(codes(tone, grey(Curve::Pq, 203.0))[0].abs_diff(214) <= 1);
    }
    assert_eq!(Tone::of(Curve::Pq, Some(202)).peak, 1000);
}

#[test]
fn the_cube_has_the_red_changing_fastest() {
    let cube = Tone::of(Curve::Pq, None).cube();
    let mut lines = cube.lines();
    assert_eq!(lines.next(), Some("LUT_3D_SIZE 65"));
    assert_eq!(cube.lines().count(), 65 * 65 * 65 + 1);
    let second: Vec<f64> = lines
        .nth(1)
        .unwrap()
        .split(' ')
        .map(|v| v.parse().unwrap())
        .collect();
    assert!(
        second[0] >= second[1] && second[0] >= second[2],
        "{second:?}"
    );
}

#[test]
fn a_path_of_any_letters_is_read_by_the_filter() {
    let ffmpeg = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vendor/libmpv/ffmpeg.exe");
    let ffmpeg = match cfg!(windows) && ffmpeg.is_file() {
        true => ffmpeg,
        false => Path::new("ffmpeg").to_path_buf(),
    };
    if Command::new(&ffmpeg).arg("-version").output().is_err() {
        eprintln!("SKIPPED: ffmpeg is missing");
        return;
    }
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/convert/h264-bframes.avi");
    let dir = tempfile::tempdir().unwrap();
    let odd = dir.path().join("a'b [c],d;e=f {g} h");
    std::fs::create_dir(&odd).unwrap();
    let cube = odd.join("t'o:n.cube".replace(':', if cfg!(windows) { "_" } else { ":" }));
    std::fs::write(&cube, "LUT_3D_SIZE 2\n".to_string() + &"0 0 0\n".repeat(8)).unwrap();
    let done = Command::new(&ffmpeg)
        .args(["-nostdin", "-v", "error", "-y", "-i"])
        .arg(&source)
        .args(["-vf", &format!("format=gbrp16le,{}", lut(&cube))])
        .args(["-frames:v", "1", "-c:v", "png", "-f", "image2pipe"])
        .arg(dir.path().join("out.png"))
        .output()
        .unwrap();
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
}
