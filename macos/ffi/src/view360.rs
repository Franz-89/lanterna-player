use lanterna_core as lc;

use crate::mirror::mirror_enum;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ProjectionKind {
    Flat,
    Equirectangular,
    Cubemap,
    Mesh,
    DualFisheye,
    Eac,
}

mirror_enum!(lc::ProjectionKind, ProjectionKind; Flat, Equirectangular, Cubemap, Mesh, DualFisheye, Eac);

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StereoLayout {
    Mono,
    TopBottom,
    LeftRight,
}

mirror_enum!(lc::StereoLayout, StereoLayout; Mono, TopBottom, LeftRight);

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ProjectionSource {
    None,
    Metadata,
    Override,
}

mirror_enum!(lc::ProjectionSource, ProjectionSource; None, Metadata, Override);

/// Projection of the current video. Angles are degrees.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Projection {
    pub kind: ProjectionKind,
    pub stereo: StereoLayout,
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    /// Where the middle of the picture lies on the sphere, right (+) and up (+); 0 unless it is a crop.
    pub center_h: f64,
    pub center_v: f64,
    pub coverage_h: f64,
    pub coverage_v: f64,
    pub source: ProjectionSource,
    /// Lens geometry of a `DualFisheye` picture (an Insta360 or DJI two-lens file), `None` for every other kind.
    pub lenses: Option<DualFisheye>,
    /// Strip geometry of an `Eac` picture (GoPro MAX `.360`), `None` for every other kind.
    pub eac: Option<EacLayout>,
    /// The pose of an `Equirectangular` picture as a 3 x 3 rotation (row-major, 9 values, the
    /// meaning of `DualFisheye.level`), `None` without one.
    pub level: Option<Vec<f64>>,
}

/// Strip geometry of an equi-angular cubemap picture (`ProjectionKind::Eac`), in pixels of one track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct EacLayout {
    pub strip_width: u32,
    pub height: u32,
    pub core: u32,
    pub margin: u32,
    pub overlap: u32,
}

impl From<lc::EacLayout> for EacLayout {
    fn from(l: lc::EacLayout) -> Self {
        EacLayout {
            strip_width: l.width(),
            height: l.height,
            core: l.core,
            margin: l.margin,
            overlap: l.overlap,
        }
    }
}

impl From<EacLayout> for lc::EacLayout {
    fn from(l: EacLayout) -> Self {
        lc::EacLayout {
            core: l.core,
            height: l.height,
            margin: l.margin,
            overlap: l.overlap,
        }
    }
}

/// One fisheye lens of a dual-fisheye frame (see `core/src/video360/projection.rs`): positions are normalised
/// over the whole side-by-side frame, angles are degrees.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FisheyeLens {
    pub u: f64,
    pub v: f64,
    pub radius: f64,
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    pub half_fov: f64,
    /// Distortion polynomial `k1 ..= k5` (all zero is the plain equidistant lens).
    pub k: Vec<f64>,
}

/// Geometry of a dual-fisheye frame: `first` is the left half (looks forward), `second` the right half.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DualFisheye {
    pub first: FisheyeLens,
    pub second: FisheyeLens,
    /// The turn from the levelled world to the camera, row-major (9 numbers), when the file has usable
    /// motion data; `None` otherwise.
    pub level: Option<Vec<f64>>,
}

impl From<lc::FisheyeLens> for FisheyeLens {
    fn from(l: lc::FisheyeLens) -> Self {
        FisheyeLens {
            u: l.u,
            v: l.v,
            radius: l.radius,
            yaw: l.yaw,
            pitch: l.pitch,
            roll: l.roll,
            half_fov: l.half_fov,
            k: l.k.to_vec(),
        }
    }
}

impl From<FisheyeLens> for lc::FisheyeLens {
    fn from(l: FisheyeLens) -> Self {
        let mut k = [0.0; 5];
        for (slot, v) in k.iter_mut().zip(&l.k) {
            *slot = *v;
        }
        lc::FisheyeLens {
            u: l.u,
            v: l.v,
            radius: l.radius,
            yaw: l.yaw,
            pitch: l.pitch,
            roll: l.roll,
            half_fov: l.half_fov,
            k,
        }
    }
}

impl From<lc::DualFisheye> for DualFisheye {
    fn from(d: lc::DualFisheye) -> Self {
        DualFisheye {
            first: d.lenses[0].into(),
            second: d.lenses[1].into(),
            level: d.level.map(|m| m.iter().flatten().copied().collect()),
        }
    }
}

impl From<DualFisheye> for lc::DualFisheye {
    fn from(d: DualFisheye) -> Self {
        let level = d
            .level
            .filter(|m| m.len() == 9)
            .map(|m| [[m[0], m[1], m[2]], [m[3], m[4], m[5]], [m[6], m[7], m[8]]]);
        lc::DualFisheye {
            lenses: [d.first.into(), d.second.into()],
            level,
        }
    }
}

impl From<lc::Projection> for Projection {
    fn from(p: lc::Projection) -> Self {
        Projection {
            kind: p.kind.into(),
            stereo: p.stereo.into(),
            yaw: p.yaw,
            pitch: p.pitch,
            roll: p.roll,
            center_h: p.center_h,
            center_v: p.center_v,
            coverage_h: p.coverage_h,
            coverage_v: p.coverage_v,
            source: p.source.into(),
            lenses: p.lenses.map(Into::into),
            eac: p.eac.map(Into::into),
            level: p.level.map(|m| m.iter().flatten().copied().collect()),
        }
    }
}

impl From<Projection> for lc::Projection {
    fn from(p: Projection) -> Self {
        lc::Projection {
            kind: p.kind.into(),
            stereo: p.stereo.into(),
            yaw: p.yaw,
            pitch: p.pitch,
            roll: p.roll,
            center_h: p.center_h,
            center_v: p.center_v,
            coverage_h: p.coverage_h,
            coverage_v: p.coverage_v,
            source: p.source.into(),
            lenses: p.lenses.map(Into::into),
            eac: p.eac.map(Into::into),
            level: p
                .level
                .filter(|m| m.len() == 9)
                .map(|m| [[m[0], m[1], m[2]], [m[3], m[4], m[5]], [m[6], m[7], m[8]]]),
        }
    }
}

/// A manual 360 choice for the current file (`None` in `set_projection` follows the file).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ProjectionOverride {
    Flat,
    Equirectangular { stereo: StereoLayout },
    Equirectangular180 { stereo: StereoLayout },
}

impl From<ProjectionOverride> for lc::ProjectionOverride {
    fn from(o: ProjectionOverride) -> Self {
        match o {
            ProjectionOverride::Flat => lc::ProjectionOverride::Flat,
            ProjectionOverride::Equirectangular { stereo } => {
                lc::ProjectionOverride::Equirectangular {
                    stereo: stereo.into(),
                }
            }
            ProjectionOverride::Equirectangular180 { stereo } => {
                lc::ProjectionOverride::Equirectangular180 {
                    stereo: stereo.into(),
                }
            }
        }
    }
}

impl From<lc::ProjectionOverride> for ProjectionOverride {
    fn from(o: lc::ProjectionOverride) -> Self {
        match o {
            lc::ProjectionOverride::Flat => ProjectionOverride::Flat,
            lc::ProjectionOverride::Equirectangular { stereo } => {
                ProjectionOverride::Equirectangular {
                    stereo: stereo.into(),
                }
            }
            lc::ProjectionOverride::Equirectangular180 { stereo } => {
                ProjectionOverride::Equirectangular180 {
                    stereo: stereo.into(),
                }
            }
        }
    }
}

/// Where the 360 view is looking. Degrees; `fov` is the horizontal field of view (30 to 120).
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct ViewState {
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    pub fov: f64,
}

impl From<lc::ViewState> for ViewState {
    fn from(v: lc::ViewState) -> Self {
        ViewState {
            yaw: v.yaw,
            pitch: v.pitch,
            roll: v.roll,
            fov: v.fov,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lens(k: Vec<f64>) -> FisheyeLens {
        FisheyeLens {
            u: 0.25,
            v: 0.5,
            radius: 0.5,
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            half_fov: 100.0,
            k,
        }
    }

    #[test]
    fn a_lens_with_fewer_than_five_coefficients_is_padded_with_zeros() {
        let of = |k: Vec<f64>| lc::FisheyeLens::from(lens(k)).k;
        assert_eq!(of(vec![]), [0.0; 5]);
        assert_eq!(of(vec![0.1, 0.2]), [0.1, 0.2, 0.0, 0.0, 0.0]);
        assert_eq!(of(vec![1.0; 7]), [1.0; 5]);
    }
}
