//! Camera-specific lens calibration and motion axes.

use crate::video360::insta360::WindowCrop;

pub(super) struct Camera {
    model: &'static str,
    calibration_size: Option<(u32, u32)>,
    level_needs_size: bool,
    half_fov: f64,
    measured_on_video: bool,
    /// Source and cropped heights of the reference video, in pixels.
    video_heights: (u32, u32),
    pub(super) roll: f64,
    /// Rows give the view axes (right, up, forward from lens 1) in sensor components.
    pub(super) axes: [[f64; 3]; 3],
    pub(super) gyro: bool,
}

/// X4, X5 and ONE RS 1-inch: up is -x, lens 1 looks along +y.
const IMU_XYZ_RAW: [[f64; 3]; 3] = [[0.0, 0.0, 1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
/// X3: up is -x, but the primary file holds the lens on the other side, looking along -y.
const IMU_X3: [[f64; 3]; 3] = [[0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0]];
/// ONE X2: up is +x, lens 1 looks along -y.
const IMU_ONE_X2: [[f64; 3]; 3] = [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, -1.0, 0.0]];

/// The half fields of view align distant objects across the seam on real footage. The ONE X2's
/// 97° at full sensor size fits both photos and cropped video. A tripod shot and its accelerometer
/// show the ONE RS 1-inch needs +90° because it stores upright footage upside down.
///
/// The axes are the signed permutations that level real footage tilted around two different
/// axes. The ONE RS 360 lens module has unverified axes and is excluded by calibration size.
///
/// The gyro flag requires the accelerometer's axes and the file's scale to fit gravity on real
/// footage. The levelling filter scores the RMS angle to the smoothed accelerometer, weighted by
/// closeness to 1 g, over 48 signed permutations and several scales. The X3, X4 and ONE RS 1-inch
/// prefer their own axes and the metadata's 2000°/s full scale by a clear margin. Handheld ONE X2
/// clips prefer their own axes and a 1.0 scale (doubles in rad/s). The X5 motorbike clip follows
/// the lean on its accelerometer, so it cannot establish a gyroscope mapping.
const CAMERAS: [Camera; 5] = [
    Camera {
        model: "insta360onex2",
        calibration_size: Some((6080, 3040)),
        level_needs_size: false,
        half_fov: 97.0,
        measured_on_video: false,
        video_heights: (3040, 2880),
        roll: 0.0,
        axes: IMU_ONE_X2,
        gyro: true,
    },
    Camera {
        model: "insta360x3",
        calibration_size: None,
        level_needs_size: false,
        half_fov: 95.0,
        measured_on_video: true,
        video_heights: (5952, 5760),
        roll: 0.0,
        axes: IMU_X3,
        gyro: true,
    },
    Camera {
        model: "insta360x4",
        calibration_size: None,
        level_needs_size: false,
        half_fov: 95.0,
        measured_on_video: true,
        video_heights: (6000, 5632),
        roll: 0.0,
        axes: IMU_XYZ_RAW,
        gyro: true,
    },
    Camera {
        model: "insta360x5",
        calibration_size: None,
        level_needs_size: false,
        half_fov: 95.0,
        measured_on_video: true,
        video_heights: (5376, 5312),
        roll: 0.0,
        axes: IMU_XYZ_RAW,
        gyro: false,
    },
    Camera {
        model: "insta360oners",
        calibration_size: Some((6528, 3264)),
        level_needs_size: true,
        half_fov: 95.0,
        measured_on_video: true,
        video_heights: (3264, 3200),
        roll: 90.0,
        axes: IMU_XYZ_RAW,
        gyro: true,
    },
];

impl Camera {
    /// With fixed pixels per degree, the angle at the calibration radius scales with the
    /// cropped height. A missing or invalid crop uses the camera's reference video window.
    pub(super) fn half_fov(&self, crop: Option<WindowCrop>) -> f64 {
        let (source, cropped) = crop.and_then(crop_heights).unwrap_or(self.video_heights);
        let (reference_source, reference_cropped) = if self.measured_on_video {
            self.video_heights
        } else {
            (1, 1)
        };
        // Divide once to preserve the measured angle when the two crop ratios match.
        let numerator = f64::from(cropped) * f64::from(reference_source);
        let denominator = f64::from(source) * f64::from(reference_cropped);
        self.half_fov * numerator / denominator
    }
}

fn crop_heights(crop: WindowCrop) -> Option<(u32, u32)> {
    if crop.cropped_width == 0
        || crop.cropped_width > crop.source_width
        || crop.cropped_height == 0
        || crop.cropped_height > crop.source_height
    {
        return None;
    }
    (2 * u64::from(crop.cropped_height) >= u64::from(crop.source_height))
        .then_some((crop.source_height, crop.cropped_height))
}

fn normalized_model(model: &str) -> String {
    model
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// A nameless trailer can identify the ONE X2 or the ONE RS 1-inch by calibration size alone.
pub(super) fn camera_for_lenses(model: Option<&str>, size: (u32, u32)) -> Option<&'static Camera> {
    let wanted = model.map(normalized_model).filter(|name| !name.is_empty());
    CAMERAS.iter().find(|camera| match wanted.as_deref() {
        Some(name) => camera.model == name && camera.calibration_size.is_none_or(|s| s == size),
        None => camera.calibration_size == Some(size),
    })
}

/// Levelling needs a model name. The ONE RS also needs its 1-inch module's calibration size.
pub(super) fn camera_for_level(model: Option<&str>, size: (u32, u32)) -> Option<&'static Camera> {
    let wanted = normalized_model(model?);
    CAMERAS.iter().find(|camera| {
        camera.model == wanted
            && (!camera.level_needs_size || camera.calibration_size == Some(size))
    })
}
