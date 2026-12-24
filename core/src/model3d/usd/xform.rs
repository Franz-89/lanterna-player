//! Transforms: the matrices of USD are row-major with points as rows (`p * M`, the translation in
//! the last row), which is the memory layout of the column-major `Mat4` of the scene as well.

use super::layer::Value;
use super::stage::Stage;

pub(super) type M4 = [f64; 16];

pub(super) const ID: M4 = [
    1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.,
];

/// `a` applied first, then `b` (`p * a * b`).
pub(super) fn mul(a: &M4, b: &M4) -> M4 {
    let mut r = [0.0; 16];
    for i in 0..4 {
        for j in 0..4 {
            r[i * 4 + j] = (0..4).map(|k| a[i * 4 + k] * b[k * 4 + j]).sum();
        }
    }
    r
}

pub(super) fn point(m: &M4, p: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|j| p[0] * m[j] + p[1] * m[4 + j] + p[2] * m[8 + j] + m[12 + j])
}

pub(super) fn invert(m: &M4) -> Option<M4> {
    let mut a = *m;
    let mut r = ID;
    for c in 0..4 {
        let p = (c..4).max_by(|&i, &j| a[i * 4 + c].abs().total_cmp(&a[j * 4 + c].abs()))?;
        if a[p * 4 + c].abs() < 1e-30 || !a[p * 4 + c].is_finite() {
            return None;
        }
        for k in 0..4 {
            a.swap(c * 4 + k, p * 4 + k);
            r.swap(c * 4 + k, p * 4 + k);
        }
        let d = a[c * 4 + c];
        for k in 0..4 {
            a[c * 4 + k] /= d;
            r[c * 4 + k] /= d;
        }
        for i in 0..4 {
            if i != c {
                let f = a[i * 4 + c];
                for k in 0..4 {
                    a[i * 4 + k] -= f * a[c * 4 + k];
                    r[i * 4 + k] -= f * r[c * 4 + k];
                }
            }
        }
    }
    r.iter().all(|v| v.is_finite()).then_some(r)
}

pub(super) fn translation(t: [f64; 3]) -> M4 {
    let mut m = ID;
    m[12..15].copy_from_slice(&t);
    m
}

pub(super) fn scale(s: [f64; 3]) -> M4 {
    let mut m = ID;
    m[0] = s[0];
    m[5] = s[1];
    m[10] = s[2];
    m
}

fn rotation(axis: usize, degrees: f64) -> M4 {
    let (s, c) = degrees.to_radians().sin_cos();
    let mut m = ID;
    match axis {
        0 => (m[5], m[6], m[9], m[10]) = (c, s, -s, c),
        1 => (m[0], m[2], m[8], m[10]) = (c, -s, s, c),
        _ => (m[0], m[1], m[4], m[5]) = (c, s, -s, c),
    }
    m
}

/// The rotation of a quaternion `w x y z`.
pub(super) fn quaternion(q: [f64; 4]) -> M4 {
    let n = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    if n == 0.0 || !n.is_finite() {
        return ID;
    }
    let [w, x, y, z] = q.map(|v| v / n);
    let c = [
        [
            1. - 2. * (y * y + z * z),
            2. * (x * y - z * w),
            2. * (x * z + y * w),
        ],
        [
            2. * (x * y + z * w),
            1. - 2. * (x * x + z * z),
            2. * (y * z - x * w),
        ],
        [
            2. * (x * z - y * w),
            2. * (y * z + x * w),
            1. - 2. * (x * x + y * y),
        ],
    ];
    let mut m = ID;
    for i in 0..3 {
        for j in 0..3 {
            m[i * 4 + j] = c[j][i];
        }
    }
    m
}

pub(super) fn to_f32(m: &M4) -> [f32; 16] {
    std::array::from_fn(|i| m[i] as f32)
}

/// Sixteen floats as a matrix.
pub(super) fn from_f32(v: &[f32; 16]) -> M4 {
    std::array::from_fn(|i| f64::from(v[i]))
}

/// `rotateXYZ` and the five other orders of the three axes, and nothing else.
fn is_euler_order(name: &str) -> bool {
    matches!(
        name.strip_prefix("rotate"),
        Some("XYZ" | "XZY" | "YXZ" | "YZX" | "ZXY" | "ZYX")
    )
}

fn op_matrix(kind: &str, v: &Value) -> Option<M4> {
    let f = |n: usize| v.vec(n).map(|s| s.to_vec());
    let ok = |m: M4| m.iter().all(|x| x.is_finite()).then_some(m);
    ok(match kind {
        "translate" => translation(f(3)?.try_into().ok()?),
        "scale" => scale(f(3)?.try_into().ok()?),
        "rotateX" => rotation(0, v.as_f64()?),
        "rotateY" => rotation(1, v.as_f64()?),
        "rotateZ" => rotation(2, v.as_f64()?),
        "orient" => quaternion(f(4)?.try_into().ok()?),
        "transform" => f(16)?.try_into().ok()?,
        order if is_euler_order(order) => {
            let a = f(3)?;
            // `rotateXYZ` turns about X first, then Y, then Z.
            let mut m = ID;
            for c in order[6..].bytes() {
                let axis = usize::from(c - b'X');
                m = mul(&m, &rotation(axis, a[axis]));
            }
            m
        }
        _ => return None,
    })
}

/// The local matrix of a prim from its transform ops, and whether it resets the stack (ignores
/// the parent's transform).
pub(super) fn local(stage: &Stage, prim: u32) -> (M4, bool) {
    let Some(order) = stage.attr(prim, "xformOpOrder") else {
        return (ID, false);
    };
    let Value::Ss(ops) = order.value else {
        return (ID, false);
    };
    let (mut m, mut reset) = (ID, false);
    for op in ops.iter().take(64) {
        if op == "!resetXformStack!" {
            m = ID;
            reset = true;
            continue;
        }
        let (name, invert_it) = match op.strip_prefix("!invert!") {
            Some(n) => (n, true),
            None => (op.as_str(), false),
        };
        let Some(kind) = name
            .strip_prefix("xformOp:")
            .and_then(|k| k.split(':').next())
        else {
            continue;
        };
        let Some(value) = stage.attr(prim, name) else {
            continue;
        };
        let Some(mut op_m) = op_matrix(kind, &value.value) else {
            continue;
        };
        if invert_it {
            match invert(&op_m) {
                Some(i) => op_m = i,
                None => continue,
            }
        }
        m = mul(&op_m, &m);
    }
    (m, reset)
}
