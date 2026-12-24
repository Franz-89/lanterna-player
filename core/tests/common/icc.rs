//! Small ICC profiles, tag by tag. Used by the unit tests of core and by the integration tests.

/// An `XYZ` tag.
pub fn xyz(v: [f64; 3]) -> Vec<u8> {
    let mut d = b"XYZ \0\0\0\0".to_vec();
    for c in v {
        d.extend_from_slice(&((c * 65_536.0).round() as i32).to_be_bytes());
    }
    d
}

pub fn gamma_curve(gamma: f64) -> Vec<u8> {
    let mut d = b"curv\0\0\0\0".to_vec();
    d.extend_from_slice(&1u32.to_be_bytes());
    d.extend_from_slice(&((gamma * 256.0).round() as u16).to_be_bytes());
    d.extend_from_slice(&[0, 0]);
    d
}

pub fn srgb_parametric() -> Vec<u8> {
    let mut d = b"para\0\0\0\0".to_vec();
    d.extend_from_slice(&3u16.to_be_bytes());
    d.extend_from_slice(&[0, 0]);
    for v in [2.4, 1.0 / 1.055, 0.055 / 1.055, 1.0 / 12.92, 0.04045] {
        d.extend_from_slice(&((v * 65_536.0f64).round() as i32).to_be_bytes());
    }
    d
}

pub fn table_curve(f: impl Fn(f64) -> f64) -> Vec<u8> {
    let mut d = b"curv\0\0\0\0".to_vec();
    d.extend_from_slice(&1024u32.to_be_bytes());
    for i in 0..1024 {
        d.extend_from_slice(&((f(i as f64 / 1023.0) * 65_535.0).round() as u16).to_be_bytes());
    }
    d
}

/// A profile of the given colour space and tags.
pub fn profile(colour_space: &[u8; 4], tags: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![0u8; 128];
    out[8] = 4;
    out[12..16].copy_from_slice(b"mntr");
    out[16..20].copy_from_slice(colour_space);
    out[20..24].copy_from_slice(b"XYZ ");
    out[36..40].copy_from_slice(b"acsp");
    // The light everything is measured under, D50.
    for (i, v) in [0.9642f64, 1.0, 0.8249].into_iter().enumerate() {
        let fixed = ((v * 65_536.0).round() as i32).to_be_bytes();
        out[68 + i * 4..72 + i * 4].copy_from_slice(&fixed);
    }
    out.extend_from_slice(&(tags.len() as u32).to_be_bytes());
    let mut at = 132 + tags.len() * 12;
    let mut data = Vec::new();
    for (name, d) in tags {
        out.extend_from_slice(*name);
        out.extend_from_slice(&(at as u32).to_be_bytes());
        out.extend_from_slice(&(d.len() as u32).to_be_bytes());
        at += d.len();
        data.extend_from_slice(d);
    }
    out.extend_from_slice(&data);
    let len = out.len() as u32;
    out[0..4].copy_from_slice(&len.to_be_bytes());
    out
}

/// The D50 colorants of Display P3 and Adobe RGB (1998), as their profiles carry them.
pub const P3: [[f64; 3]; 3] = [
    [0.51512, 0.24120, -0.00105],
    [0.29198, 0.69225, 0.04189],
    [0.15710, 0.06657, 0.78407],
];
pub const ADOBE: [[f64; 3]; 3] = [
    [0.60974, 0.31111, 0.01947],
    [0.20528, 0.62567, 0.06087],
    [0.14919, 0.06322, 0.74457],
];

pub fn matrix_profile(colorants: [[f64; 3]; 3], trc: &[u8]) -> Vec<u8> {
    profile(
        b"RGB ",
        &[
            (b"rXYZ", xyz(colorants[0])),
            (b"gXYZ", xyz(colorants[1])),
            (b"bXYZ", xyz(colorants[2])),
            (b"rTRC", trc.to_vec()),
            (b"gTRC", trc.to_vec()),
            (b"bTRC", trc.to_vec()),
        ],
    )
}
