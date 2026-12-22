//! The little linear algebra the orbit camera and the renderers share.
//!
//! Conventions: right-handed world and view space (the camera looks down -Z), matrices are
//! column-major `[f32; 16]` (`m[column * 4 + row]`), which is what GLSL `mat4` and HLSL
//! `column_major` constant buffers read as is. Points are column vectors: `clip = proj * view * model * p`.
//! A projection is built for one depth range: OpenGL maps view depth to clip z in -1..1,
//! Direct3D and Metal to 0..1. Vector maths is `f64`; only the final matrices are `f32`.

use std::ops::{Add, Mul, Neg, Sub};

/// A 4x4 matrix, column-major.
pub type Mat4 = [f32; 16];
/// A 3x3 matrix, column-major (`m[column * 3 + row]`). Pad each column to 16 bytes for a D3D constant buffer.
pub type Mat3 = [f32; 9];

pub const IDENTITY: Mat4 = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// Clip-space depth range of the graphics API.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepthRange {
    /// OpenGL: the near plane is -1 and the far plane 1.
    MinusOneToOne,
    /// Direct3D, Metal, Vulkan: the near plane is 0 and the far plane 1.
    ZeroToOne,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    pub const ZERO: Vec3 = Vec3::new(0.0, 0.0, 0.0);

    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    pub fn from_f32(v: [f32; 3]) -> Self {
        Self::new(v[0] as f64, v[1] as f64, v[2] as f64)
    }

    pub fn to_f32(self) -> [f32; 3] {
        [self.x as f32, self.y as f32, self.z as f32]
    }

    pub fn dot(self, o: Vec3) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    pub fn cross(self, o: Vec3) -> Vec3 {
        Vec3::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }

    pub fn length(self) -> f64 {
        self.dot(self).sqrt()
    }

    /// Unit vector, or zero for a zero vector.
    pub fn normalized(self) -> Vec3 {
        let l = self.length();
        if l > 0.0 {
            self * (1.0 / l)
        } else {
            Vec3::ZERO
        }
    }
}

impl Add for Vec3 {
    type Output = Vec3;
    fn add(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}

impl Sub for Vec3 {
    type Output = Vec3;
    fn sub(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}

impl Mul<f64> for Vec3 {
    type Output = Vec3;
    fn mul(self, k: f64) -> Vec3 {
        Vec3::new(self.x * k, self.y * k, self.z * k)
    }
}

impl Neg for Vec3 {
    type Output = Vec3;
    fn neg(self) -> Vec3 {
        Vec3::new(-self.x, -self.y, -self.z)
    }
}

/// View matrix of a camera at `eye` looking at `target` (like `gluLookAt`).
pub fn look_at(eye: Vec3, target: Vec3, up: Vec3) -> Mat4 {
    let f = (target - eye).normalized();
    let s = f.cross(up).normalized();
    let u = s.cross(f);
    [
        s.x as f32,
        u.x as f32,
        -f.x as f32,
        0.0,
        s.y as f32,
        u.y as f32,
        -f.y as f32,
        0.0,
        s.z as f32,
        u.z as f32,
        -f.z as f32,
        0.0,
        -s.dot(eye) as f32,
        -u.dot(eye) as f32,
        f.dot(eye) as f32,
        1.0,
    ]
}

/// Perspective projection with a vertical field of view in radians.
pub fn perspective(fov_y: f64, aspect: f64, near: f64, far: f64, depth: DepthRange) -> Mat4 {
    let f = 1.0 / (fov_y / 2.0).tan();
    let (a, b) = match depth {
        DepthRange::MinusOneToOne => ((far + near) / (near - far), 2.0 * far * near / (near - far)),
        DepthRange::ZeroToOne => (far / (near - far), near * far / (near - far)),
    };
    let mut m = [0.0f32; 16];
    m[0] = (f / aspect) as f32;
    m[5] = f as f32;
    m[10] = a as f32;
    m[11] = -1.0;
    m[14] = b as f32;
    m
}

/// `a * b`: `b` is applied first.
pub fn multiply(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [0.0f32; 16];
    for col in 0..4 {
        for row in 0..4 {
            let mut s = 0.0f64;
            for k in 0..4 {
                s += a[k * 4 + row] as f64 * b[col * 4 + k] as f64;
            }
            out[col * 4 + row] = s as f32;
        }
    }
    out
}

/// The inverse, or `None` for a singular matrix. Computed in `f64`.
pub fn inverse(m: &Mat4) -> Option<Mat4> {
    let m: [f64; 16] = std::array::from_fn(|i| m[i] as f64);
    let mut inv = [0.0f64; 16];
    inv[0] = m[5] * m[10] * m[15] - m[5] * m[11] * m[14] - m[9] * m[6] * m[15]
        + m[9] * m[7] * m[14]
        + m[13] * m[6] * m[11]
        - m[13] * m[7] * m[10];
    inv[4] = -m[4] * m[10] * m[15] + m[4] * m[11] * m[14] + m[8] * m[6] * m[15]
        - m[8] * m[7] * m[14]
        - m[12] * m[6] * m[11]
        + m[12] * m[7] * m[10];
    inv[8] = m[4] * m[9] * m[15] - m[4] * m[11] * m[13] - m[8] * m[5] * m[15]
        + m[8] * m[7] * m[13]
        + m[12] * m[5] * m[11]
        - m[12] * m[7] * m[9];
    inv[12] = -m[4] * m[9] * m[14] + m[4] * m[10] * m[13] + m[8] * m[5] * m[14]
        - m[8] * m[6] * m[13]
        - m[12] * m[5] * m[10]
        + m[12] * m[6] * m[9];
    inv[1] = -m[1] * m[10] * m[15] + m[1] * m[11] * m[14] + m[9] * m[2] * m[15]
        - m[9] * m[3] * m[14]
        - m[13] * m[2] * m[11]
        + m[13] * m[3] * m[10];
    inv[5] = m[0] * m[10] * m[15] - m[0] * m[11] * m[14] - m[8] * m[2] * m[15]
        + m[8] * m[3] * m[14]
        + m[12] * m[2] * m[11]
        - m[12] * m[3] * m[10];
    inv[9] = -m[0] * m[9] * m[15] + m[0] * m[11] * m[13] + m[8] * m[1] * m[15]
        - m[8] * m[3] * m[13]
        - m[12] * m[1] * m[11]
        + m[12] * m[3] * m[9];
    inv[13] = m[0] * m[9] * m[14] - m[0] * m[10] * m[13] - m[8] * m[1] * m[14]
        + m[8] * m[2] * m[13]
        + m[12] * m[1] * m[10]
        - m[12] * m[2] * m[9];
    inv[2] = m[1] * m[6] * m[15] - m[1] * m[7] * m[14] - m[5] * m[2] * m[15]
        + m[5] * m[3] * m[14]
        + m[13] * m[2] * m[7]
        - m[13] * m[3] * m[6];
    inv[6] = -m[0] * m[6] * m[15] + m[0] * m[7] * m[14] + m[4] * m[2] * m[15]
        - m[4] * m[3] * m[14]
        - m[12] * m[2] * m[7]
        + m[12] * m[3] * m[6];
    inv[10] = m[0] * m[5] * m[15] - m[0] * m[7] * m[13] - m[4] * m[1] * m[15]
        + m[4] * m[3] * m[13]
        + m[12] * m[1] * m[7]
        - m[12] * m[3] * m[5];
    inv[14] = -m[0] * m[5] * m[14] + m[0] * m[6] * m[13] + m[4] * m[1] * m[14]
        - m[4] * m[2] * m[13]
        - m[12] * m[1] * m[6]
        + m[12] * m[2] * m[5];
    inv[3] = -m[1] * m[6] * m[11] + m[1] * m[7] * m[10] + m[5] * m[2] * m[11]
        - m[5] * m[3] * m[10]
        - m[9] * m[2] * m[7]
        + m[9] * m[3] * m[6];
    inv[7] = m[0] * m[6] * m[11] - m[0] * m[7] * m[10] - m[4] * m[2] * m[11]
        + m[4] * m[3] * m[10]
        + m[8] * m[2] * m[7]
        - m[8] * m[3] * m[6];
    inv[11] = -m[0] * m[5] * m[11] + m[0] * m[7] * m[9] + m[4] * m[1] * m[11]
        - m[4] * m[3] * m[9]
        - m[8] * m[1] * m[7]
        + m[8] * m[3] * m[5];
    inv[15] = m[0] * m[5] * m[10] - m[0] * m[6] * m[9] - m[4] * m[1] * m[10]
        + m[4] * m[2] * m[9]
        + m[8] * m[1] * m[6]
        - m[8] * m[2] * m[5];
    let det = m[0] * inv[0] + m[1] * inv[4] + m[2] * inv[8] + m[3] * inv[12];
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    Some(std::array::from_fn(|i| (inv[i] / det) as f32))
}

/// The matrix that transforms normals for a model-view matrix: the inverse transpose of its upper
/// 3x3 part. `None` when that part is singular.
pub fn normal_matrix(model_view: &Mat4) -> Option<Mat3> {
    let m: [f64; 9] = std::array::from_fn(|i| model_view[(i / 3) * 4 + i % 3] as f64);
    // Columns c0, c1, c2; the rows of the inverse are the cross products of the other columns over
    // the determinant, which are the columns of the inverse transpose.
    let c = |i: usize| Vec3::new(m[i * 3], m[i * 3 + 1], m[i * 3 + 2]);
    let (c0, c1, c2) = (c(0), c(1), c(2));
    let det = c0.dot(c1.cross(c2));
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    let cols = [c1.cross(c2), c2.cross(c0), c0.cross(c1)];
    let mut out = [0.0f32; 9];
    for (i, v) in cols.iter().enumerate() {
        out[i * 3] = (v.x / det) as f32;
        out[i * 3 + 1] = (v.y / det) as f32;
        out[i * 3 + 2] = (v.z / det) as f32;
    }
    Some(out)
}

/// `m * (p, 1)` followed by the division by w; `None` when w is zero.
pub fn transform_point(m: &Mat4, p: Vec3) -> Option<Vec3> {
    let row = |r: usize| {
        m[r] as f64 * p.x + m[4 + r] as f64 * p.y + m[8 + r] as f64 * p.z + m[12 + r] as f64
    };
    let w = row(3);
    (w != 0.0).then(|| Vec3::new(row(0) / w, row(1) / w, row(2) / w))
}

#[cfg(test)]
mod tests;
