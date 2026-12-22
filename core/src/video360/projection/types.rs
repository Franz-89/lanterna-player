//! The projection types: kinds, stereo layouts, the detected `Projection`, lens geometry and the user's override.

use crate::video360::gopro::EacLayout;

/// How the picture maps onto the world.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectionKind {
    /// An ordinary rectangular video.
    Flat,
    /// Equirectangular (360 x 180, or a part of the sphere such as VR180, see the coverage fields).
    Equirectangular,
    /// Cube map. Detected and reported, not rendered yet.
    Cubemap,
    /// Mesh projection. Detected and reported, not rendered.
    Mesh,
    /// Two fisheye circles side by side (Insta360 cameras): lens 1 in the left half of the frame,
    /// lens 2 in the right half, geometry in [`Projection::lenses`].
    DualFisheye,
    /// Two strips of three cube faces each, side by side (GoPro MAX): the left half of the frame
    /// holds the left, front and right faces, the right half the down, back and up faces, in an
    /// equi-angular mapping (see [`crate::video360::gopro`]).
    Eac,
}

/// Where the two eyes of a stereoscopic video are in the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StereoLayout {
    Mono,
    /// One eye above the other. Only the top one is shown.
    TopBottom,
    /// Eyes side by side. Only the left one is shown.
    LeftRight,
}

/// Why the player treats a video as it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectionSource {
    /// Nothing special found: a flat video.
    None,
    /// Read from the file's metadata.
    Metadata,
    /// Chosen by the user with `Player::set_projection`.
    Override,
}

/// Projection of the current video. Angles are degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Projection {
    pub kind: ProjectionKind,
    pub stereo: StereoLayout,
    /// Initial view direction from the metadata: to the right (+).
    pub yaw: f64,
    /// Initial view direction: up (+).
    pub pitch: f64,
    /// Initial horizon tilt.
    pub roll: f64,
    /// Where the middle of the picture lies on the sphere, to the right (+), degrees: 0 unless the
    /// picture is a crop of a larger panorama. The coverage is measured around it.
    pub center_h: f64,
    /// Where the middle of the picture lies on the sphere, up (+), degrees.
    pub center_v: f64,
    /// Horizontal extent of the picture on the sphere (360 for a full equirectangular picture).
    pub coverage_h: f64,
    /// Vertical extent of the picture on the sphere (180 for a full equirectangular picture).
    pub coverage_v: f64,
    pub source: ProjectionSource,
    /// Lens geometry of a [`ProjectionKind::DualFisheye`] picture, `None` for every other kind.
    pub lenses: Option<DualFisheye>,
    /// Strip geometry of a [`ProjectionKind::Eac`] picture, `None` for every other kind.
    pub eac: Option<EacLayout>,
    /// How the camera of an equirectangular picture was held: the turn from the levelled world to
    /// the camera (`camera = level * world`, same frame and meaning as [`DualFisheye::level`]).
    /// `None` for a picture without a pose and for every other kind. See [`level_rotation`].
    pub level: Option<Rotation>,
}

/// One fisheye lens of a dual-fisheye frame. Positions are normalised over the whole side-by-side
/// frame (`u` 0..1 across its width, `v` 0..1 down its height); angles are degrees.
///
/// The lens model is a polynomial in the angle `theta` of a ray from the lens axis: it lands at
/// `radius * theta_d / half_fov` from the centre (in the direction of the ray around the axis) with
/// `theta_d = theta * (1 + k1 theta^2 + ... + k5 theta^10)`, theta in radians. With `k` all zero this
/// is the equidistant model: `radius` is the image radius at `half_fov`. With a polynomial it is only
/// a scale (a focal length in disguise: `radius * H / half_fov` pixels per radian), not the radius of
/// the image circle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FisheyeLens {
    /// Centre of the circle.
    pub u: f64,
    pub v: f64,
    /// Image radius at `half_fov` from the axis, as a fraction of the frame HEIGHT.
    pub radius: f64,
    /// Where the lens looks, with the conventions of the 360 view: yaw to the right (+), pitch up (+).
    pub yaw: f64,
    pub pitch: f64,
    /// Rotation of the picture about the lens axis (same sense as the view's roll).
    pub roll: f64,
    /// Angle from the axis to the edge of the image circle (half the field of view).
    pub half_fov: f64,
    /// Distortion polynomial `k1 ..= k5` (see above); all zero is equidistant.
    pub k: [f64; 5],
}

/// Geometry of a dual-fisheye frame: lens 1 (left half) looks forward, lens 2 (right half) backward.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DualFisheye {
    pub lenses: [FisheyeLens; 2],
    /// How the camera was held, from its accelerometer: the turn from the levelled world to the
    /// camera (`camera = level * world`, row-major, the frame of the 360 view: x right, y up, z out
    /// of lens 1). `None` when the file has no usable motion data or the camera's sensor axes are
    /// not known. See [`level_rotation`].
    pub level: Option<Rotation>,
}

/// Least horizontal coverage, degrees, of a picture that opens as a 360 view by itself.
pub const PICTURE_SPHERE_COVERAGE: f64 = 359.0;

/// A 3 x 3 rotation matrix, row-major.
pub type Rotation = [[f64; 3]; 3];

/// The identity rotation.
pub const IDENTITY: Rotation = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

impl Projection {
    /// An ordinary video.
    pub const fn flat() -> Projection {
        Projection {
            kind: ProjectionKind::Flat,
            stereo: StereoLayout::Mono,
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            center_h: 0.0,
            center_v: 0.0,
            coverage_h: 360.0,
            coverage_v: 180.0,
            source: ProjectionSource::None,
            lenses: None,
            eac: None,
            level: None,
        }
    }

    /// A dual-fisheye picture with lens geometry `lenses`, read from the file's metadata, the initial
    /// view looking out of lens 1.
    pub fn dual_fisheye(lenses: DualFisheye) -> Projection {
        Projection {
            kind: ProjectionKind::DualFisheye,
            source: ProjectionSource::Metadata,
            lenses: Some(lenses),
            ..Projection::flat()
        }
    }

    /// An equi-angular cubemap picture (GoPro MAX) with strip layout `layout`, the initial view
    /// looking at the front face.
    pub fn eac(layout: EacLayout) -> Projection {
        Projection {
            kind: ProjectionKind::Eac,
            source: ProjectionSource::Metadata,
            eac: Some(layout),
            ..Projection::flat()
        }
    }

    /// True when the player renders this video as a sphere (equirectangular, dual fisheye or
    /// equi-angular cubemap).
    pub fn is_360(&self) -> bool {
        matches!(
            self.kind,
            ProjectionKind::Equirectangular | ProjectionKind::DualFisheye | ProjectionKind::Eac
        )
    }

    /// True when the picture covers (nearly) the whole sphere sideways: what a still picture needs
    /// to open as a 360 view by itself (a narrower panorama is a photo with zoom and pan).
    pub fn covers_sphere(&self) -> bool {
        self.coverage_h >= PICTURE_SPHERE_COVERAGE
    }

    /// True for a spherical projection the player cannot render yet (cube map, mesh).
    pub fn is_unsupported(&self) -> bool {
        matches!(self.kind, ProjectionKind::Cubemap | ProjectionKind::Mesh)
    }

    /// True when the picture carries a levelling the "level horizon" setting can apply: the
    /// camera's motion data of a dual-fisheye picture ([`DualFisheye::level`]) or the pose of an
    /// equirectangular one ([`Projection::level`]). The one rule every app's menu asks.
    pub fn can_level(&self) -> bool {
        match self.kind {
            ProjectionKind::DualFisheye => self.lenses.is_some_and(|l| l.level.is_some()),
            ProjectionKind::Equirectangular => self.level.is_some(),
            _ => false,
        }
    }
}

impl Default for Projection {
    fn default() -> Projection {
        Projection::flat()
    }
}

/// A manual choice for files whose metadata is missing or wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectionOverride {
    /// Play as an ordinary video even if the file says it is 360.
    Flat,
    /// A full equirectangular sphere (360 x 180).
    Equirectangular { stereo: StereoLayout },
    /// A half sphere (180 x 180, "VR180") in equirectangular form.
    Equirectangular180 { stereo: StereoLayout },
}

impl ProjectionOverride {
    /// The projection this choice stands for, with the initial view looking straight ahead.
    pub fn to_projection(self) -> Projection {
        let base = Projection {
            source: ProjectionSource::Override,
            ..Projection::flat()
        };
        match self {
            ProjectionOverride::Flat => Projection {
                source: ProjectionSource::Override,
                ..Projection::flat()
            },
            ProjectionOverride::Equirectangular { stereo } => Projection {
                kind: ProjectionKind::Equirectangular,
                stereo,
                ..base
            },
            ProjectionOverride::Equirectangular180 { stereo } => Projection {
                kind: ProjectionKind::Equirectangular,
                stereo,
                coverage_h: 180.0,
                ..base
            },
        }
    }
}
