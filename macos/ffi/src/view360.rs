use lanterna_core as lc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ProjectionKind {
    Flat,
    Equirectangular,
    Cubemap,
    Mesh,
    DualFisheye,
}

impl From<lc::ProjectionKind> for ProjectionKind {
    fn from(k: lc::ProjectionKind) -> Self {
        match k {
            lc::ProjectionKind::Flat => ProjectionKind::Flat,
            lc::ProjectionKind::Equirectangular => ProjectionKind::Equirectangular,
            lc::ProjectionKind::Cubemap => ProjectionKind::Cubemap,
            lc::ProjectionKind::Mesh => ProjectionKind::Mesh,
            lc::ProjectionKind::DualFisheye => ProjectionKind::DualFisheye,
        }
    }
}

impl From<ProjectionKind> for lc::ProjectionKind {
    fn from(k: ProjectionKind) -> Self {
        match k {
            ProjectionKind::Flat => lc::ProjectionKind::Flat,
            ProjectionKind::Equirectangular => lc::ProjectionKind::Equirectangular,
            ProjectionKind::Cubemap => lc::ProjectionKind::Cubemap,
            ProjectionKind::Mesh => lc::ProjectionKind::Mesh,
            ProjectionKind::DualFisheye => lc::ProjectionKind::DualFisheye,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StereoLayout {
    Mono,
    TopBottom,
    LeftRight,
}

impl From<lc::StereoLayout> for StereoLayout {
    fn from(l: lc::StereoLayout) -> Self {
        match l {
            lc::StereoLayout::Mono => StereoLayout::Mono,
            lc::StereoLayout::TopBottom => StereoLayout::TopBottom,
            lc::StereoLayout::LeftRight => StereoLayout::LeftRight,
        }
    }
}

impl From<StereoLayout> for lc::StereoLayout {
    fn from(l: StereoLayout) -> Self {
        match l {
            StereoLayout::Mono => lc::StereoLayout::Mono,
            StereoLayout::TopBottom => lc::StereoLayout::TopBottom,
            StereoLayout::LeftRight => lc::StereoLayout::LeftRight,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ProjectionSource {
    None,
    Metadata,
    Override,
}

impl From<lc::ProjectionSource> for ProjectionSource {
    fn from(s: lc::ProjectionSource) -> Self {
        match s {
            lc::ProjectionSource::None => ProjectionSource::None,
            lc::ProjectionSource::Metadata => ProjectionSource::Metadata,
            lc::ProjectionSource::Override => ProjectionSource::Override,
        }
    }
}

impl From<ProjectionSource> for lc::ProjectionSource {
    fn from(s: ProjectionSource) -> Self {
        match s {
            ProjectionSource::None => lc::ProjectionSource::None,
            ProjectionSource::Metadata => lc::ProjectionSource::Metadata,
            ProjectionSource::Override => lc::ProjectionSource::Override,
        }
    }
}

/// Projection of the current video. Angles are degrees.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Projection {
    pub kind: ProjectionKind,
    pub stereo: StereoLayout,
    pub yaw: f64,
    pub pitch: f64,
    pub roll: f64,
    pub coverage_h: f64,
    pub coverage_v: f64,
    pub source: ProjectionSource,
    /// Lens geometry of a `DualFisheye` picture (an Insta360 or DJI two-lens file), `None` for every other kind.
    pub lenses: Option<DualFisheye>,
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
        FisheyeLens { u: l.u, v: l.v, radius: l.radius, yaw: l.yaw, pitch: l.pitch, roll: l.roll, half_fov: l.half_fov, k: l.k.to_vec() }
    }
}

impl From<FisheyeLens> for lc::FisheyeLens {
    fn from(l: FisheyeLens) -> Self {
        let mut k = [0.0; 5];
        for (slot, v) in k.iter_mut().zip(&l.k) {
            *slot = *v;
        }
        lc::FisheyeLens { u: l.u, v: l.v, radius: l.radius, yaw: l.yaw, pitch: l.pitch, roll: l.roll, half_fov: l.half_fov, k }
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
        let level = d.level.filter(|m| m.len() == 9).map(|m| [[m[0], m[1], m[2]], [m[3], m[4], m[5]], [m[6], m[7], m[8]]]);
        lc::DualFisheye { lenses: [d.first.into(), d.second.into()], level }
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
            coverage_h: p.coverage_h,
            coverage_v: p.coverage_v,
            source: p.source.into(),
            lenses: p.lenses.map(Into::into),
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
            coverage_h: p.coverage_h,
            coverage_v: p.coverage_v,
            source: p.source.into(),
            lenses: p.lenses.map(Into::into),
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
            ProjectionOverride::Equirectangular { stereo } => lc::ProjectionOverride::Equirectangular { stereo: stereo.into() },
            ProjectionOverride::Equirectangular180 { stereo } => {
                lc::ProjectionOverride::Equirectangular180 { stereo: stereo.into() }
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
        ViewState { yaw: v.yaw, pitch: v.pitch, roll: v.roll, fov: v.fov }
    }
}
