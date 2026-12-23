use super::common::random;
use crate::image::edit::{ColorSpace, ProfileError, Transfer};

// Shared with the tests on a real graphics card.
#[path = "../../../../tests/common/icc.rs"]
mod files;
use files::*;

fn close(a: [[f32; 3]; 3], b: [[f32; 3]; 3], tolerance: f32) {
    for r in 0..3 {
        for c in 0..3 {
            assert!((a[r][c] - b[r][c]).abs() < tolerance, "{a:?} vs {b:?}");
        }
    }
}

#[test]
fn a_display_p3_profile_gives_the_display_p3_space() {
    let space = ColorSpace::from_icc(&matrix_profile(P3, &srgb_parametric())).unwrap();
    assert_eq!(space.transfer(), Transfer::Srgb);
    close(space.to_srgb(), ColorSpace::display_p3().to_srgb(), 2e-3);
    close(
        space.from_srgb(),
        ColorSpace::display_p3().from_srgb(),
        2e-3,
    );
    // A table of the sRGB curve is the same thing.
    let table = table_curve(|x| f64::from(Transfer::Srgb.decode(x as f32)));
    let space = ColorSpace::from_icc(&matrix_profile(P3, &table)).unwrap();
    assert_eq!(space.transfer(), Transfer::Srgb);
}

#[test]
fn an_adobe_rgb_profile_gives_a_pure_power() {
    let space = ColorSpace::from_icc(&matrix_profile(ADOBE, &gamma_curve(2.199_218_75))).unwrap();
    let Transfer::Gamma(g) = space.transfer() else {
        panic!("{:?}", space.transfer())
    };
    assert!((g - 2.199).abs() < 0.002);
    close(space.to_srgb(), ColorSpace::adobe_rgb().to_srgb(), 3e-3);
    // The matrix takes white to white.
    let m = space.to_srgb();
    for row in m {
        assert!((row.iter().sum::<f32>() - 1.0).abs() < 2e-3);
    }
}

#[test]
fn profiles_that_cannot_be_followed_are_errors() {
    let tables = profile(b"RGB ", &[(b"A2B0", vec![0; 64]), (b"desc", vec![0; 8])]);
    assert_eq!(ColorSpace::from_icc(&tables), Err(ProfileError::TableBased));
    let none = profile(b"RGB ", &[(b"desc", vec![0; 8])]);
    assert_eq!(ColorSpace::from_icc(&none), Err(ProfileError::MissingTag));
    let gray = profile(b"GRAY", &[]);
    assert_eq!(ColorSpace::from_icc(&gray), Err(ProfileError::NotRgb));
    let steps = table_curve(|x| if x < 0.5 { 0.0 } else { 1.0 });
    assert_eq!(
        ColorSpace::from_icc(&matrix_profile(P3, &steps)),
        Err(ProfileError::UnsupportedCurve)
    );
    let mut not_icc = matrix_profile(P3, &srgb_parametric());
    not_icc[36] = b'x';
    assert_eq!(
        ColorSpace::from_icc(&not_icc),
        Err(ProfileError::NotAProfile)
    );
    // Colorants that are not primaries.
    let odd = matrix_profile(
        [[3.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, 3.0]],
        &gamma_curve(2.2),
    );
    assert!(ColorSpace::from_icc(&odd).is_err());
}

#[test]
fn a_truncated_profile_is_an_error_at_every_length() {
    let full = matrix_profile(P3, &srgb_parametric());
    for len in 0..full.len() {
        assert!(ColorSpace::from_icc(&full[..len]).is_err(), "length {len}");
    }
    assert!(ColorSpace::from_icc(&full).is_ok());
}

#[test]
fn lying_sizes_are_errors_not_panics() {
    let full = matrix_profile(P3, &gamma_curve(2.2));
    let lie = |at: usize, value: u32| {
        let mut p = full.clone();
        p[at..at + 4].copy_from_slice(&value.to_be_bytes());
        ColorSpace::from_icc(&p)
    };
    assert!(lie(0, u32::MAX).is_err(), "size of the profile");
    assert!(lie(0, 100).is_err());
    assert!(lie(128, u32::MAX).is_err(), "tag count");
    assert!(lie(128, 5000).is_err());
    for tag in 0..6 {
        let entry = 132 + tag * 12;
        assert!(lie(entry + 4, u32::MAX).is_err(), "offset of tag {tag}");
        assert!(lie(entry + 8, u32::MAX).is_err(), "size of tag {tag}");
        assert!(lie(entry + 4, u32::MAX - 3).is_err());
    }
    // A curve that claims more entries than it holds.
    let mut table = table_curve(|x| x);
    table[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(ColorSpace::from_icc(&matrix_profile(P3, &table)).is_err());
    table[8..12].copy_from_slice(&5000u32.to_be_bytes());
    assert!(ColorSpace::from_icc(&matrix_profile(P3, &table)).is_err());
}

#[test]
fn damaged_profiles_never_panic() {
    let full = matrix_profile(P3, &srgb_parametric());
    let mut next = random(77);
    for _ in 0..5000 {
        let mut p = full.clone();
        for _ in 0..1 + next() % 6 {
            let at = next() as usize % p.len();
            p[at] = next() as u8;
        }
        if next().is_multiple_of(4) {
            p.truncate(next() as usize % p.len());
        }
        let _ = ColorSpace::from_icc(&p);
    }
}
