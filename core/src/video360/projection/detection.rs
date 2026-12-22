//! Entry point: which projection a file carries, read from its container.

use super::*;

/// Largest XMP packet or `sv3d` box that is read, and the cap on `Tracks` content.
pub(super) const MAX_SMALL_BOX: u64 = 64 * 1024;
pub(super) const MAX_TRACKS: u64 = 1024 * 1024;
/// Header reads allowed per file: a damaged file cannot make detection loop.
pub(crate) const MAX_STEPS: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Container {
    Mp4,
    Matroska,
}

pub(super) fn container_for_extension(path: &Path) -> Option<Container> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "m4v" | "mov" | "qt" | "3gp" | "3g2" => Some(Container::Mp4),
        "mkv" | "webm" | "mk3d" => Some(Container::Matroska),
        _ => None,
    }
}

/// Whether [`detect`] looks at files like `path` (by extension).
pub(crate) fn applies_to(path: &Path) -> bool {
    container_for_extension(path).is_some()
        || insta360::is_insta360_name(path)
        || gopro::is_max_name(path)
        || picture::applies_to_picture(path)
}

/// Spherical metadata of the file at `path`, `None` for flat videos and pictures, unsupported
/// containers and anything unreadable. A few small reads for MP4/MOV/MKV/WebM and for the metadata
/// blocks of a picture; other extensions are skipped without touching the disk.
pub fn detect(path: &Path) -> Option<Projection> {
    if insta360::is_insta360_name(path) {
        return detect_insta360(path);
    }
    if gopro::is_max_name(path) {
        return gopro::inspect(path).map(|info| Projection::eac(info.layout));
    }
    if picture::applies_to_picture(path) {
        return picture::detect_picture(path);
    }
    container_for_extension(path)?;
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    detect_reader(&mut f, len)
}

/// [`detect`] for a picture (one [`applies_to`] says it looks at) whose metadata was read already.
pub fn detect_with_meta(path: &Path, meta: &crate::image::ImageMeta) -> Option<Projection> {
    if picture::applies_to_picture(path) {
        picture::detect_in(path, meta)
    } else {
        detect(path)
    }
}

/// [`detect`] on any seekable source of `len` bytes (the container is recognised by its magic).
pub fn detect_reader<R: Read + Seek>(r: &mut R, len: u64) -> Option<Projection> {
    let head = read_at(r, 0, 12, len)?;
    if head[..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        detect_matroska(r, len)
    } else if matches!(
        &head[4..8],
        b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip" | b"pnot"
    ) {
        detect_mp4(r, len)
    } else {
        None
    }
}

/// Longest wait for the motion data. The player waits a few seconds for the whole detection and
/// drops the projection when it is late: the level is optional and must never cost the 360 view.
const LEVEL_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(1000);

/// [`insta360::read_up`] on a helper thread, `None` when it takes longer than `limit` (the thread
/// finishes on its own) or fails.
fn read_up_within(path: &Path, limit: std::time::Duration) -> Option<[f64; 3]> {
    let (tx, rx) = std::sync::mpsc::channel();
    let path = path.to_path_buf();
    std::thread::Builder::new()
        .name("lanterna-level".into())
        .spawn(move || {
            let _ = tx.send(insta360::read_up(&path));
        })
        .ok()?;
    rx.recv_timeout(limit).ok().flatten()
}

/// An Insta360 file (any layout) is a dual fisheye; its geometry comes from the calibration in the
/// trailer, else the nominal 200-degree lenses. `None` when the file is not an Insta360 file at all.
///
/// With a calibration, the camera's motion data (read from the file that holds the trailer) also
/// levels the picture when the camera's sensor axes are known.
fn detect_insta360(path: &Path) -> Option<Projection> {
    let info = insta360::inspect(path)?;
    let trailer_file = match &info.layout {
        insta360::Layout::PairOfFiles { primary, .. } => primary.as_path(),
        _ => path,
    };
    let lenses = match info.trailer {
        Some(insta360::TrailerInfo {
            model,
            calibration: Some(c),
            ..
        }) => {
            let lenses = DualFisheye::from_calibration(model.as_deref(), &c);
            let eq_size = (c.eq_width, c.eq_height);
            match DualFisheye::can_level(model.as_deref(), eq_size)
                .then(|| read_up_within(trailer_file, LEVEL_TIMEOUT))
                .flatten()
            {
                Some(up) => lenses.with_level(model.as_deref(), eq_size, up),
                None => lenses,
            }
        }
        // A DJI 360 camera (`.osv`, no trailer) carries its calibration in the `djmd` data track.
        _ => dji::read_calibration(path).map_or_else(
            || DualFisheye::nominal(200.0),
            |c| DualFisheye::from_dji(&c),
        ),
    };
    Some(Projection::dual_fisheye(lenses))
}

/// Reads exactly `n` bytes at `pos`, `None` when they are not all inside the file.
pub(crate) fn read_at<R: Read + Seek>(r: &mut R, pos: u64, n: u64, len: u64) -> Option<Vec<u8>> {
    if pos.checked_add(n)? > len {
        return None;
    }
    r.seek(SeekFrom::Start(pos)).ok()?;
    let mut buf = vec![0u8; usize::try_from(n).ok()?];
    r.read_exact(&mut buf).ok()?;
    Some(buf)
}

pub(crate) fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

pub(super) fn be_i32(b: &[u8], at: usize) -> Option<i32> {
    be32(b, at).map(|v| v as i32)
}

/// Smallest coverage, degrees, the 360 shader accepts (its `eq_cov_h`/`eq_cov_v` minimum); a
/// smaller one in a file is nonsense and counts as the full sphere.
pub(super) const MIN_COVERAGE: f64 = 10.0;

/// Builds the result for a spherical video; flat results become `None`.
pub(super) fn finish(
    kind: ProjectionKind,
    stereo: StereoLayout,
    pose: (f64, f64, f64),
    coverage: (f64, f64),
) -> Option<Projection> {
    if kind == ProjectionKind::Flat {
        return None;
    }
    let sane = |v: f64, lim: f64| {
        if v.is_finite() {
            v.clamp(-lim, lim)
        } else {
            0.0
        }
    };
    let cov = |v: f64, full: f64| {
        if v.is_finite() && v >= MIN_COVERAGE && v <= full {
            v
        } else {
            full
        }
    };
    Some(Projection {
        kind,
        stereo,
        yaw: sane(pose.0, 360.0),
        pitch: sane(pose.1, 90.0),
        roll: sane(pose.2, 180.0),
        center_h: 0.0,
        center_v: 0.0,
        coverage_h: cov(coverage.0, 360.0),
        coverage_v: cov(coverage.1, 180.0),
        source: ProjectionSource::Metadata,
        lenses: None,
        eac: None,
        level: None,
    })
}
